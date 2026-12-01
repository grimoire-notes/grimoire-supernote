//! An ordinary big notebook imports in the memory of one page: 40 Manta pages on one ruled template (a full
//! page's picture is 4.9 MB) are written a page at a time, the template's picture made once. Held all at once,
//! the pictures alone came to 196 MB.

use grimoire::prelude::*;
use noteimport::path::PEN_INK;
use noteimport::testnote::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system allocator unchanged; only the byte counts are kept besides.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: as the caller asked.
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = NOW.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: as the caller asked.
        unsafe { System.dealloc(p, l) };
        NOW.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        // SAFETY: as the caller asked.
        let q = unsafe { System.realloc(p, l, size) };
        if !q.is_null() {
            if size >= l.size() {
                let now = NOW.fetch_add(size - l.size(), Ordering::Relaxed) + size - l.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                NOW.fetch_sub(l.size() - size, Ordering::Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn forty_pages_on_one_template_import_in_the_memory_of_a_page() {
    let mut n = TNote::new("N5");
    let (w, h) = n.size();
    n.template = Some(ruled(w, h, 95));
    for i in 0..40 {
        let y = 300.0 + i as f32;
        n.pages.push(TPage {
            style: "style_8mm_ruled_line_a5x2".into(),
            on_template: true,
            strokes: vec![TStroke::new(PEN_INK, 600, (0..50).map(|k| (200.0 + k as f32 * 10.0, y)).collect())],
            id: format!("P{i}"),
            ..Default::default()
        });
    }
    let bytes = n.bytes();
    drop(n);
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("noteimport-memory-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(store_init(&root.to_string_lossy()), 0);
    let before = NOW.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let (w, report) = noteimport::import_bytes(&bytes, "Forty", "", None, &mut |_, _| {}).unwrap();
    let peak = PEAK.load(Ordering::Relaxed) - before;
    eprintln!("the import held at most {:.1} MB at once", peak as f64 / 1048576.0);
    assert_eq!((report.pages, report.picture_papers), (40, 40));
    assert!(peak < 48 << 20, "the import held {} MB at once", peak >> 20);
    let pngs = std::fs::read_dir(std::path::Path::new(&w.dir).join("bg")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".png")).count();
    assert_eq!(pngs, 1, "one template, one picture");
    let _ = std::fs::remove_dir_all(&root);
}
