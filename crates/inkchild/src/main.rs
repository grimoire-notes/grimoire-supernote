//! The probe's child process. Reads pen samples from stdin, draws them into its own canvas and
//! shows them through the e-ink driver: fast binary while the pen moves, a gray settle when it
//! lifts. One line per stroke goes to stdout, with how old each sample was when it was sent.
//!
//! usage: inkchild <x> <y> <width> <height> <firmware build>
//!
//! A record is 24 bytes, little-endian: u32 kind, f32 x, f32 y, f32 pressure, i64 time (ns, the
//! clock the system stamps input with). Kinds: 1 down, 2 move, 3 up, 4 clear, 5 quit, 6 keep
//! warm (the pen hovers: send two unchanged pixels so the panel stays awake); bit 0x100 marks the
//! last record of a batch (one input event's samples), where the child may present.

use fasteink_sys::{Mode, Presented, Session};
use std::io::{Read, Write};

const KIND_DOWN: u32 = 1;
const KIND_MOVE: u32 = 2;
const KIND_UP: u32 = 3;
const KIND_CLEAR: u32 = 4;
const KIND_QUIT: u32 = 5;
const KIND_WARM: u32 = 6;
const LAST_OF_BATCH: u32 = 0x100;

/// At most one request per 8 ms, the reference app's pace.
const MIN_GAP_NS: i64 = 8_000_000;
const INK_RADIUS: i32 = 2;

fn now_ns() -> i64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the timespec we own.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64
}

#[derive(Clone, Copy)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    const EMPTY: Area = Area { left: 0, top: 0, right: 0, bottom: 0 };
    fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
    fn add(&mut self, o: Area) {
        if o.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = o;
            return;
        }
        self.left = self.left.min(o.left);
        self.top = self.top.min(o.top);
        self.right = self.right.max(o.right);
        self.bottom = self.bottom.max(o.bottom);
    }
    fn clip(&mut self, w: i32, h: i32) {
        self.left = self.left.max(0);
        self.top = self.top.max(0);
        self.right = self.right.min(w);
        self.bottom = self.bottom.min(h);
    }
}

struct Canvas {
    w: i32,
    h: i32,
    rgba: Vec<u8>,
}

impl Canvas {
    fn dot(&mut self, cx: i32, cy: i32) {
        for dy in -INK_RADIUS..=INK_RADIUS {
            for dx in -INK_RADIUS..=INK_RADIUS {
                if dx * dx + dy * dy > INK_RADIUS * INK_RADIUS + 1 {
                    continue;
                }
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x >= self.w || y >= self.h {
                    continue;
                }
                let i = (y as usize * self.w as usize + x as usize) * 4;
                // opaque black: the only ink the fast mode takes
                self.rgba[i] = 0;
                self.rgba[i + 1] = 0;
                self.rgba[i + 2] = 0;
                self.rgba[i + 3] = 255;
            }
        }
    }

    /// A line of dots from (x0, y0) to (x1, y1); what it touched.
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) -> Area {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).ceil().max(1.0) as i32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            self.dot((x0 + (x1 - x0) * t).round() as i32, (y0 + (y1 - y0) * t).round() as i32);
        }
        let m = INK_RADIUS + 2;
        let mut a = Area {
            left: x0.min(x1).floor() as i32 - m,
            top: y0.min(y1).floor() as i32 - m,
            right: x0.max(x1).ceil() as i32 + m,
            bottom: y0.max(y1).ceil() as i32 + m,
        };
        a.clip(self.w, self.h);
        a
    }
}

#[derive(Default)]
struct Stroke {
    samples: u32,
    presents: u32,
    busy: u32,
    refused: u32,
    first_present_ns: i64,
    present_sum_ns: i64,
    present_max_ns: i64,
    slowest_at: u32,
    /// For each request: how old its newest sample was when the request returned.
    ages_us: Vec<i64>,
    /// How long each sample waited between the system's stamp and this process reading it.
    read_ages_us: Vec<i64>,
}

fn spread(v: &mut [i64]) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.sort_unstable();
    let at = |q: usize| v[(v.len() * q / 100).min(v.len() - 1)];
    format!("{}/{}/{}/{}", v[0], at(50), at(95), v[v.len() - 1])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 6 {
        println!("child: usage: inkchild <x> <y> <width> <height> <firmware build>");
        std::process::exit(2);
    }
    let num = |i: usize| args[i].parse::<i32>().unwrap_or(-1);
    let (x, y, w, h) = (num(1), num(2), num(3), num(4));
    let firmware = &args[5];
    if w <= 0 || h <= 0 || x < 0 || y < 0 {
        println!("child: bad rectangle {x},{y} {w}x{h}");
        std::process::exit(2);
    }
    let mut canvas = Canvas { w, h, rgba: vec![255u8; w as usize * h as usize * 4] };
    let mut gray = match Session::open(Mode::Gray, firmware, x, y, &canvas.rgba, w, h) {
        Ok(s) => s,
        Err(e) => {
            println!("child: gray session: {e}");
            std::process::exit(1);
        }
    };
    let mut fast = match Session::open(Mode::FastBinary, firmware, x, y, &canvas.rgba, w, h) {
        Ok(s) => s,
        Err(e) => {
            println!("child: fast session: {e}");
            std::process::exit(1);
        }
    };
    // SAFETY: getpid has no preconditions.
    println!("child: pid {} ready, {w}x{h} at ({x},{y}), both sessions open", unsafe { libc::getpid() });
    let _ = std::io::stdout().flush();

    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut record = [0u8; 24];
    let mut last = (0f32, 0f32);
    let mut dirty = Area::EMPTY;
    let mut bounds = Area::EMPTY;
    let mut last_present_ns = 0i64;
    let mut stroke = Stroke::default();
    let mut strokes = 0u32;

    loop {
        if input.read_exact(&mut record).is_err() {
            break; // the app closed the pipe
        }
        let read_at = now_ns();
        let kind_bits = u32::from_le_bytes(record[0..4].try_into().unwrap());
        let px = f32::from_le_bytes(record[4..8].try_into().unwrap());
        let py = f32::from_le_bytes(record[8..12].try_into().unwrap());
        let t_ns = i64::from_le_bytes(record[16..24].try_into().unwrap());
        let kind = kind_bits & 0xff;
        let last_of_batch = kind_bits & LAST_OF_BATCH != 0;

        match kind {
            KIND_QUIT => break,
            KIND_CLEAR => {
                canvas.rgba.fill(255);
                let a = fast.present(&canvas.rgba, 0, 0, w, h, true);
                let b = gray.present(&canvas.rgba, 0, 0, w, h, true);
                println!("child: clear fast={a:?} gray={b:?}");
                let _ = std::io::stdout().flush();
                dirty = Area::EMPTY;
                bounds = Area::EMPTY;
                continue;
            }
            KIND_WARM => {
                let _ = fast.present(&canvas.rgba, w - 2, h - 2, w, h, true);
                continue;
            }
            KIND_DOWN => {
                stroke = Stroke::default();
                stroke.first_present_ns = -1;
                last = (px, py);
                dirty = Area::EMPTY;
                bounds = Area::EMPTY;
            }
            KIND_MOVE | KIND_UP => {}
            _ => continue,
        }
        stroke.samples += 1;
        stroke.read_ages_us.push((read_at - t_ns) / 1000);
        dirty.add(canvas.line(last.0, last.1, px, py));
        last = (px, py);
        let newest_ns = t_ns;

        let up = kind == KIND_UP;
        if !up && (!last_of_batch || dirty.is_empty()) {
            continue;
        }
        // Present what is drawn. At pen-up, keep trying past a busy queue for a moment: nothing
        // else waits on this process then.
        let mut tries = 0;
        while !dirty.is_empty() {
            let t0 = now_ns();
            if !up && t0 - last_present_ns < MIN_GAP_NS {
                break;
            }
            let result = fast.present(&canvas.rgba, dirty.left, dirty.top, dirty.right, dirty.bottom, false);
            let t1 = now_ns();
            let took = t1 - t0;
            if stroke.presents == 0 {
                stroke.first_present_ns = took;
            }
            stroke.presents += 1;
            stroke.present_sum_ns += took;
            if took > stroke.present_max_ns {
                stroke.present_max_ns = took;
                stroke.slowest_at = stroke.presents;
            }
            match result {
                Ok(Presented::Sent) | Ok(Presented::Unchanged) => {
                    stroke.ages_us.push((t1 - newest_ns) / 1000);
                    bounds.add(dirty);
                    dirty = Area::EMPTY;
                    last_present_ns = t1;
                }
                Ok(Presented::Busy) => {
                    stroke.busy += 1;
                    if !up || tries >= 60 {
                        break;
                    }
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                Err(e) => {
                    if stroke.refused == 0 {
                        println!("child: fast present refused: {e}");
                    }
                    stroke.refused += 1;
                    let _ = gray.present(&canvas.rgba, dirty.left, dirty.top, dirty.right, dirty.bottom, false);
                    bounds.add(dirty);
                    dirty = Area::EMPTY;
                    last_present_ns = t1;
                }
            }
        }
        if up {
            strokes += 1;
            let settle = if bounds.is_empty() {
                "none".to_string()
            } else {
                format!("{:?}", gray.present(&canvas.rgba, bounds.left, bounds.top, bounds.right, bounds.bottom, true))
            };
            let avg = if stroke.presents > 0 { stroke.present_sum_ns / stroke.presents as i64 / 1000 } else { 0 };
            println!(
                "child stroke {strokes}: samples={} presents={} busy={} refused={} leftover={} present_us[first/avg/max]={}/{}/{} slowest=#{} \
                 age_at_present_us[min/med/p95/max]={} age_at_read_us[min/med/p95/max]={} settle={settle}",
                stroke.samples,
                stroke.presents,
                stroke.busy,
                stroke.refused,
                !dirty.is_empty(),
                stroke.first_present_ns / 1000,
                avg,
                stroke.present_max_ns / 1000,
                stroke.slowest_at,
                spread(&mut stroke.ages_us),
                spread(&mut stroke.read_ages_us),
            );
            let _ = std::io::stdout().flush();
        }
    }
    println!("child: leaving after {strokes} strokes");
    let _ = std::io::stdout().flush();
}
