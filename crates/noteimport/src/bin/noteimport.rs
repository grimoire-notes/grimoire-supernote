//! noteimport: Supernote `.note` files into a Grimoire data root, on a computer.
//!
//! ```text
//! noteimport [--page WxH] [--folder NAME] [--name NAME] [--layers DIR] IN.note... ROOT
//! noteimport --scan ROOT
//! ```
//!
//! Each file becomes a new notebook in ROOT (Grimoire's data root, made if missing: `GRIMOIRE_ROOT=ROOT` opens
//! it), named after the file (or NAME), in Library folder NAME, its pages at the file's own size or WxH. It
//! prints what was made and what was left out, and how the strokes made compare with the file's own main layer.
//! `--layers DIR` also writes each page's own picture (its background and layers as the tablet drew them) to
//! DIR/<name>-p<n>.png. `--scan` makes the `.note` files waiting in ROOT/import/ notebooks, as the tablet does
//! at its start.

use grimoire::prelude::*;
use noteimport::convert::{check_page, page_picture};
use noteimport::{model_of, note, Target};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: noteimport [--page WxH] [--folder NAME] [--name NAME] [--layers DIR] IN.note... ROOT\n       noteimport --scan ROOT";

fn main() -> ExitCode {
    // The core's picture worker (a custom template's PNG): this program run again by the core's safe loader.
    let all: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    if all.get(1).is_some_and(|a| a == "--work") {
        std::process::exit(grimoire::sandbox::work_main(&all));
    }
    let mut args = std::env::args().skip(1);
    let (mut page, mut folder, mut name, mut layers, mut scan) = (None, String::new(), None::<String>, None::<PathBuf>, false);
    let mut paths: Vec<PathBuf> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--page" => {
                let v = args.next().unwrap_or_default();
                let wh: Option<(i32, i32)> = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                match wh {
                    Some((w, h)) if (100..=6000).contains(&w) && (100..=6000).contains(&h) => page = Some((w, h)),
                    _ => {
                        eprintln!("noteimport: --page takes WxH, each 100 to 6000");
                        return ExitCode::from(2);
                    }
                }
            }
            "--folder" => folder = args.next().unwrap_or_default(),
            "--name" => name = args.next(),
            "--layers" => layers = args.next().map(PathBuf::from),
            "--scan" => scan = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => paths.push(PathBuf::from(a)),
        }
    }
    let Some(root) = paths.pop() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if paths.is_empty() != scan {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let root = std::path::absolute(&root).unwrap_or(root).to_string_lossy().into_owned();
    if store_init(&root) != 0 {
        eprintln!("noteimport: {root} cannot be made");
        return ExitCode::from(1);
    }
    if scan {
        let target = page.map(|(w, h)| Target { w, h, dpi: 300.0 });
        if let Some(t) = target {
            store_set_device(t.dpi, t.w, t.h);
        }
        let l = noteimport::scan::look(&root, target, std::time::SystemTime::now());
        for (p, w) in &l.imported {
            println!("{}: notebook {} \"{}\"", p.display(), w.id, w.name);
        }
        for (p, why) in &l.failed {
            println!("{}: {why}", p.display());
        }
        match l.busy {
            Some(e) if e == libc::EWOULDBLOCK => println!("another import holds the import lock: nothing was looked at"),
            Some(e) => println!("the import lock cannot be taken ({}): nothing was looked at", strerror(e)),
            None => {}
        }
        if l.stuck > 0 {
            println!("{} files made notebooks before still cannot be moved to import/done/: they stay, and are not made again", l.stuck);
        }
        if l.waiting > 0 {
            println!("{} files may still be being copied: they wait", l.waiting);
        }
        return if l.failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) };
    }
    let mut failed = false;
    for path in &paths {
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                failed = true;
                continue;
            }
        };
        let file = match note::parse(&data) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                failed = true;
                continue;
            }
        };
        let model = model_of(&file);
        let t = page.map(|(w, h)| Target { w, h, dpi: 300.0 }).unwrap_or_else(|| Target::of(&model));
        store_set_device(t.dpi, t.w, t.h);
        let given = name.clone().unwrap_or_else(|| noteimport::name_of(path));
        match noteimport::write_notebook(&file, t, &given, &folder, &mut |_, _| {}) {
            Ok((w, report)) => {
                println!("{}: notebook {} \"{}\" in {}", path.display(), w.id, w.name, w.dir);
                print!("{report}");
            }
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                failed = true;
                continue;
            }
        }
        for (i, pb) in file.pages.iter().enumerate() {
            if let Some(c) = check_page(&file, pb) {
                let pct = |a: usize, b: usize| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
                println!(
                    "page {}: {:.1}% of the points made lie on the page's own ink, {:.1}% of the points left out do; {:.1}% of its ink lies by a stroke made ({} points made, {} left out, {} ink pixels)",
                    i + 1,
                    pct(c.made_on_ink, c.made_points),
                    pct(c.left_on_ink, c.left_points),
                    pct(c.ink_near_made, c.ink_pixels),
                    c.made_points,
                    c.left_points,
                    c.ink_pixels
                );
            }
            if let (Some(dir), Some(pic)) = (&layers, page_picture(&file, pb)) {
                let _ = std::fs::create_dir_all(dir);
                let out = dir.join(format!("{}-p{}.png", noteimport::name_of(path), i + 1));
                if bgimage_write_png(&out.to_string_lossy(), &pic) != 0 {
                    eprintln!("{}: could not be written", out.display());
                }
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
