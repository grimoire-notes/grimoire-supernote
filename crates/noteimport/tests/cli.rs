//! The CLI's round trip: a synthetic `.note` written by testnote.rs, made a notebook by the `noteimport`
//! program, then opened with the core's own readers (notebook.ini, the pages, bg/, nav.ini, links.ini,
//! weblinks.ini). The drop folder's look (scan.rs) too, as the tablet's child runs it.

use grimoire::prelude::*;
use noteimport::path::*;
use noteimport::rle::CODE_TRANSPARENT;
use noteimport::testnote::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The core's store root is one per process: the tests that read through it take turns.
static STORE: Mutex<()> = Mutex::new(());

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("noteimport-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn line(x0: f32, y0: f32, x1: f32, y1: f32, n: usize) -> Vec<(f32, f32)> {
    (0..n).map(|i| {
        let t = i as f32 / (n - 1) as f32;
        (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
    }).collect()
}

fn sample() -> TNote {
    let mut n = TNote::new("N5");
    let (w, h) = n.size();
    let mut ink = TStroke::new(PEN_INK, 600, line(200.0, 300.0, 1000.0, 340.0, 40));
    ink.pressures = (0..40).map(|i| 300 + i * 40).collect();
    let mut gone = TStroke::new(PEN_INK, 600, line(200.0, 600.0, 1000.0, 640.0, 10));
    gone.state = -99;
    n.pages.push(TPage { style: "style_8mm_ruled_line_a5x2".into(), background: Some(ruled(w, h, 95)), strokes: vec![ink, gone, TStroke::new(PEN_NEEDLE, 400, line(200.0, 800.0, 900.0, 800.0, 20))], id: "PA".into(), ..Default::default() });
    n.pages.push(TPage { style: "style_white_a5x2".into(), background: Some(vec![CODE_TRANSPARENT; (w * h) as usize]), strokes: vec![TStroke::new(PEN_MARKER, 3800, line(100.0, 100.0, 800.0, 100.0, 8))], id: "PB".into(), ..Default::default() });
    n.titles = vec![2];
    n.keywords = vec![(1, "Plans".into())];
    let own = n.file_id.clone();
    n.links = vec![
        TLink { page: 1, kind: 0, inout: 0, rect: (100, 1200, 400, 90), page_id: "PB".into(), file_id: own, url: String::new() },
        TLink { page: 2, kind: 4, inout: 0, rect: (100, 1400, 400, 90), page_id: String::new(), file_id: "none".into(), url: "https://example.com/notes".into() },
    ];
    n
}

fn run(args: &[&std::ffi::OsStr]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_noteimport")).args(args).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// The id the CLI's first line names: "<file>: notebook <id> ...".
fn id_in(stdout: &str) -> String {
    stdout.lines().next().unwrap().split("notebook ").nth(1).unwrap().split(' ').next().unwrap().to_string()
}

#[test]
fn the_cli_writes_a_notebook_the_core_opens() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("cli");
    let note = dir.join("Field notes.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    let root = dir.join("root");
    let (ok, out, err) = run(&[note.as_os_str(), root.as_os_str()]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("strokes: 3"), "{out}");
    assert!(out.contains("1 erased or deleted"), "{out}");
    let id = id_in(&out);
    assert_eq!(store_init(&root.to_string_lossy()), 0);
    let mut nb = NotebookInfo::default();
    assert_eq!(store_load_info(&id, &mut nb), 0);
    assert_eq!(nb.name.as_str(), "Field notes");
    assert_eq!((nb.page_w, nb.page_h, nb.npages()), (1920, 2560, 2));
    assert!(paper_is_image(nb.paper), "new pages get the first page's template");
    let mut page = None;
    assert_eq!(store_read_page(&nb, 0, &mut page), 0);
    let p = page.unwrap();
    assert!(!p.readonly);
    assert!(paper_is_image(p.paper));
    assert_eq!(p.strokes.iter().map(|s| s.tool).collect::<Vec<_>>(), vec![TOOL_INK_PEN, TOOL_FINELINER]);
    let s = &p.strokes[0];
    assert_eq!(s.pts.len(), 40);
    assert!((s.pts[0].x - 200.0).abs() < 0.2 && (s.pts[0].y - 300.0).abs() < 0.2);
    // the page file keeps pressure in 16 bits
    assert!((s.pts[10].pressure - grimoire_platform::pressure_fit(700.0 / 4095.0)).abs() < 1.0 / 65535.0 + 1e-6);
    let mut page2 = None;
    assert_eq!(store_read_page(&nb, 1, &mut page2), 0);
    let p2 = page2.unwrap();
    assert_eq!(p2.paper, PAPER_BLANK);
    assert_eq!(p2.strokes[0].tool, TOOL_HIGHLIGHTER);
    // its picture, its index and its page list
    let nbdir = root.join("notebooks").join(&id);
    let pages_ini = std::fs::read_to_string(nbdir.join("bg/pages.ini")).unwrap();
    assert!(pages_ini.contains(&format!("p1={}", p.paper.0)), "{pages_ini}");
    assert_eq!(std::fs::read_dir(nbdir.join("bg")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".png")).count(), 1);
    assert!(nbdir.join("thumb.pgm").is_file());
    // the named sections and the links, through the core's readers
    let mut nav = Nav::default();
    assert_eq!(nav_load(&id, &mut nav), 0);
    assert_eq!(nav_name(&nav, 1), "Plans");
    assert_eq!(nav_name(&nav, 2), "Title 1");
    assert_eq!(nav.links.len(), 1);
    assert_eq!((nav.links[0].pid, nav.links[0].target.as_str(), nav.links[0].has_area), (1, "p2", true));
    assert_eq!(nav.links[0].area, Rect { x: 100, y: 1200, w: 400, h: 90 });
    let wl = weblinks_load(&id);
    assert!(wl.writable);
    assert_eq!(wl.links.len(), 1);
    assert_eq!((wl.links[0].pid, wl.links[0].address.as_str()), (2, "https://example.com/notes"));
    // no work folder left behind
    assert!(std::fs::read_dir(root.join("notebooks")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.')));
    // the same file again: a second notebook, numbered
    let (ok, out2, err2) = run(&[note.as_os_str(), root.as_os_str()]);
    assert!(ok, "{out2}{err2}");
    let mut nb2 = NotebookInfo::default();
    assert_eq!(store_load_info(&id_in(&out2), &mut nb2), 0);
    assert_eq!(nb2.name.as_str(), "Field notes 2");
}

#[test]
fn the_cli_puts_a_manta_file_on_a_nomad_page_and_writes_the_pages_own_picture() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("page");
    let note = dir.join("m.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    let root = dir.join("root");
    let layers = dir.join("layers");
    let (ok, out, err) = run(&["--page".as_ref(), "1404x1872".as_ref(), "--layers".as_ref(), layers.as_os_str(), note.as_os_str(), root.as_os_str()]);
    assert!(ok, "{out}{err}");
    assert!(layers.join("m-p1.png").is_file() && layers.join("m-p2.png").is_file());
    assert!(out.contains("page 1: 100.0% of the points made") || out.contains("page 1:"), "{out}");
    assert_eq!(store_init(&root.to_string_lossy()), 0);
    let mut nb = NotebookInfo::default();
    assert_eq!(store_load_info(&id_in(&out), &mut nb), 0);
    assert_eq!((nb.page_w, nb.page_h), (1404, 1872));
    let mut page = None;
    assert_eq!(store_read_page(&nb, 0, &mut page), 0);
    let s = &page.unwrap().strokes[0];
    assert!((s.pts[0].x - 200.0 * 1404.0 / 1920.0).abs() < 0.3);
}

fn age(path: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
}

#[test]
fn files_dropped_into_import_become_notebooks_and_move_to_done() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("scan");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(import.join("Work")).unwrap();
    std::fs::create_dir_all(import.join("done")).unwrap();
    let bytes = sample().bytes();
    for (p, old) in [(import.join("Ideas.note"), true), (import.join("Work/Minutes.NOTE"), true), (import.join("fresh.note"), false), (import.join("done/old.note"), true)] {
        std::fs::write(&p, &bytes).unwrap();
        if old {
            age(&p, 60);
        }
    }
    std::fs::write(import.join("broken.note"), b"noteSN_FILE_VER_20260016 and nothing else of a notebook").unwrap();
    age(&import.join("broken.note"), 600);
    std::fs::write(import.join("a.pdf"), b"%PDF-").unwrap();
    let r = root.to_string_lossy().into_owned();
    let names: Vec<(String, String)> = noteimport::scan::dropped(&r).into_iter().map(|d| (d.name, d.folder)).collect();
    assert_eq!(names, vec![("broken".into(), "".into()), ("fresh".into(), "".into()), ("Ideas".into(), "".into()), ("Minutes".into(), "Work".into())]);
    assert_eq!(store_init(&r), 0);
    // the import lock held elsewhere: nothing is looked at
    {
        let lock = std::fs::File::create(import.join(".lock")).unwrap();
        // SAFETY: flock on a descriptor this test owns, let go when the file closes.
        assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        let l = noteimport::scan::look(&r, None, SystemTime::now());
        assert!(l.busy && l.imported.is_empty());
    }
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert!(!l.busy);
    assert_eq!(l.imported.len(), 2, "{l:?}");
    assert_eq!(l.waiting, 1, "the file changed a moment ago waits");
    assert_eq!(l.failed.len(), 1);
    assert!(import.join("broken.note").is_file() && import.join("fresh.note").is_file(), "what was not imported stays");
    assert!(!import.join("Ideas.note").exists() && !import.join("Work/Minutes.NOTE").exists());
    let done: Vec<String> = std::fs::read_dir(import.join("done")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(done.len(), 3, "{done:?}");
    assert!(done.iter().any(|n| n.starts_with("Ideas-") && n.ends_with(".note")) && done.iter().any(|n| n.starts_with("Minutes-")));
    let mut all = Vec::new();
    store_list(&mut all);
    let mut made: Vec<(String, String)> = all.iter().map(|nb| (nb.name.as_str().to_string(), nb.folder.as_str().to_string())).collect();
    made.sort();
    assert_eq!(made, vec![("Ideas".to_string(), String::new()), ("Minutes".to_string(), "Work".to_string())]);
    // a later look, the fresh file settled: it is made too, and the broken one stays
    age(&import.join("fresh.note"), 60);
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!((l.imported.len(), l.failed.len(), l.waiting), (1, 1, 0));
}
