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
        TLink { page: 1, kind: 0, inout: 0, rect: (100, 1200, 400, 90), page_id: "PB".into(), file_id: own, url: String::new(), rect_text: None },
        TLink { page: 2, kind: 4, inout: 0, rect: (100, 1400, 400, 90), page_id: String::new(), file_id: "none".into(), url: "https://example.com/notes".into(), rect_text: None },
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
    // the import lock held elsewhere: nothing is looked at (the lock's file is where the core's lock_file_path
    // puts it, as look() takes it, whatever GRIMOIRE_LOCKS says in the environment of this run)
    {
        let lock = std::fs::File::create(grimoire::util::lock_file_path(&format!("{r}/import/.lock"))).unwrap();
        // SAFETY: flock on a descriptor this test owns, let go when the file closes.
        assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        let l = noteimport::scan::look(&r, None, SystemTime::now());
        assert!(l.busy == Some(libc::EWOULDBLOCK) && l.imported.is_empty());
    }
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert!(l.busy.is_none());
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

/// Runs `noteimport --scan root` with GRIMOIRE_LOCKS set, as the tablet's shell sets it.
fn scan_with_locks(root: &Path, locks: &Path) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_noteimport")).arg("--scan").arg(root).env("GRIMOIRE_LOCKS", locks).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn the_import_waits_for_the_cores_lock_where_grimoire_locks_puts_it() {
    let dir = tmp("locks");
    let root = dir.join("root");
    let locks = dir.join("locks");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    let bytes = sample().bytes();
    let first = import.join("Private diary.note");
    std::fs::write(&first, &bytes).unwrap();
    age(&first, 60);
    // nothing holds the lock: imported, the lock taken in GRIMOIRE_LOCKS (never import/.lock on the storage)
    let (ok, out, err) = scan_with_locks(&root, &locks);
    assert!(ok && out.contains("notebook"), "{out}{err}");
    assert!(!import.join(".lock").exists(), "the lock is GRIMOIRE_LOCKS', never one beside the data");
    let lock_files: Vec<PathBuf> = std::fs::read_dir(&locks).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(lock_files.len(), 1, "{lock_files:?}");
    // the log names no file and no notebook
    assert!(!err.contains("Private") && !err.contains("diary"), "{err}");
    // the core holds its import lock (its file in GRIMOIRE_LOCKS): a file dropped now waits, and the CLI says why
    let second = import.join("Second.note");
    std::fs::write(&second, &bytes).unwrap();
    age(&second, 60);
    let held = std::fs::File::options().read(true).write(true).open(&lock_files[0]).unwrap();
    // SAFETY: flock on a descriptor this test owns; the lock goes when the file closes.
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    let (_, out, _) = scan_with_locks(&root, &locks);
    assert!(out.contains("another import holds the import lock"), "{out}");
    assert!(second.is_file());
    drop(held);
    let (ok, out, err) = scan_with_locks(&root, &locks);
    assert!(ok && out.contains("notebook"), "{out}{err}");
    assert!(!second.exists());
}

#[test]
fn a_file_made_a_notebook_that_cannot_move_to_done_is_never_made_again() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("stuck");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    // a plain file where done/ goes: no move can succeed
    std::fs::write(import.join("done"), b"").unwrap();
    let note = import.join("Stuck.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    age(&note, 60);
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let count = || {
        let mut all = Vec::new();
        store_list(&mut all);
        all.len()
    };
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!((l.imported.len(), count()), (1, 1));
    assert!(note.is_file(), "it could not move");
    assert!(noteimport::scan::waiting(&r).is_empty(), "nothing waits: the next start starts no child for it");
    for _ in 0..3 {
        let l = noteimport::scan::look(&r, None, SystemTime::now());
        assert_eq!((l.imported.len(), l.failed.len(), l.stuck), (0, 0, 1));
    }
    assert_eq!(count(), 1, "made once");
    // once done/ can be made, the next look moves it, and its mark goes
    std::fs::remove_file(import.join("done")).unwrap();
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!((l.imported.len(), l.stuck, count()), (0, 0, 1));
    assert!(!note.exists());
    assert!(std::fs::read_dir(root.join(noteimport::scan::MARKS)).unwrap().next().is_none());
}

#[test]
fn an_import_cut_off_after_its_notebook_was_made_is_finished_not_made_twice() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("cutoff");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let count = || {
        let mut all = Vec::new();
        store_list(&mut all);
        all.len()
    };
    for in_place in [true, false] {
        let note = import.join("Cut.note");
        std::fs::write(&note, sample().bytes()).unwrap();
        age(&note, 60);
        // the notebook a cut-off child made: in place, or still whole in its work folder
        let (w, _) = noteimport::import_bytes(&std::fs::read(&note).unwrap(), "Cut", "", None, &mut |_, _| {}).unwrap();
        let before = count();
        if !in_place {
            std::fs::rename(&w.dir, root.join("notebooks").join(format!(".import-{}", w.id))).unwrap();
        }
        let d = noteimport::scan::dropped(&r).into_iter().next().unwrap();
        let md = std::fs::metadata(&note).unwrap();
        let mark = grimoire::pdfimport::Mark {
            state: grimoire::pdfimport::MarkState::Making,
            id: w.id.clone(),
            src: d.src.clone(),
            size: md.len(),
            mtime: std::os::unix::fs::MetadataExt::mtime(&md),
            ..Default::default()
        };
        let mp = noteimport::scan::mark_path(&r, &d.src);
        std::fs::create_dir_all(mp.parent().unwrap()).unwrap();
        std::fs::write(&mp, grimoire::pdfimport::mark_text(&mark)).unwrap();
        let l = noteimport::scan::look(&r, None, SystemTime::now());
        assert_eq!(l.imported.len(), 0, "in place: {in_place}");
        assert_eq!(count(), before, "made once (in place: {in_place})");
        assert!(root.join("notebooks").join(&w.id).join("notebook.ini").is_file());
        assert!(!note.exists() && !mp.exists());
    }
}

#[test]
fn done_in_any_letter_case_is_never_looked_in() {
    let dir = tmp("donecase");
    let root = dir.join("root");
    for d in ["Done", "DONE", "Work"] {
        std::fs::create_dir_all(root.join("import").join(d)).unwrap();
        std::fs::write(root.join("import").join(d).join("x.note"), b"").unwrap();
    }
    let found: Vec<String> = noteimport::scan::dropped(&root.to_string_lossy()).into_iter().map(|d| d.folder).collect();
    assert_eq!(found, vec!["Work".to_string()]);
}

fn count_notebooks() -> usize {
    let mut all = Vec::new();
    store_list(&mut all);
    all.len()
}

#[test]
fn a_stuck_file_whose_notebook_was_deleted_is_not_made_again() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("stuckdel");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    std::fs::write(import.join("done"), b"").unwrap();
    let note = import.join("Stuck.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    age(&note, 60);
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!(l.imported.len(), 1);
    let id = l.imported[0].1.id.clone();
    // the owner deletes the notebook (it goes to the trash), and another file arrives, which starts a child
    assert_eq!(store_delete(&id), 0);
    assert_eq!(count_notebooks(), 0);
    let other = import.join("Other.note");
    std::fs::write(&other, sample().bytes()).unwrap();
    age(&other, 60);
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!(l.imported.len(), 1, "the other file only");
    assert_eq!(l.imported[0].0, other);
    assert_eq!(count_notebooks(), 1);
    assert!(note.is_file(), "the stuck file stays, as imported");
}

/// Writes the mark a child leaves for `note` (as dropped() lists it).
fn write_mark(r: &str, note: &Path, state: grimoire::pdfimport::MarkState, id: &str, stuck: bool) -> PathBuf {
    let d = noteimport::scan::dropped(r).into_iter().find(|d| d.path == note).unwrap();
    let md = std::fs::metadata(note).unwrap();
    let mark = grimoire::pdfimport::Mark {
        state,
        id: id.to_string(),
        src: d.src.clone(),
        size: md.len(),
        mtime: std::os::unix::fs::MetadataExt::mtime(&md),
        page: stuck as u32,
        ..Default::default()
    };
    let mp = noteimport::scan::mark_path(r, &d.src);
    std::fs::create_dir_all(mp.parent().unwrap()).unwrap();
    std::fs::write(&mp, grimoire::pdfimport::mark_text(&mark)).unwrap();
    mp
}

#[test]
fn a_done_mark_left_before_the_move_starts_a_child_that_moves_it() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("donewin");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let note = import.join("Window.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    age(&note, 60);
    // a child stopped after its notebook was in place and its done mark written, before the move
    let (w, _) = noteimport::import_bytes(&std::fs::read(&note).unwrap(), "Window", "", None, &mut |_, _| {}).unwrap();
    let mp = write_mark(&r, &note, grimoire::pdfimport::MarkState::Done, &w.id, false);
    assert_eq!(noteimport::scan::waiting(&r).len(), 1, "the next start starts a child for it");
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!((l.imported.len(), l.stuck, count_notebooks()), (0, 0, 1));
    assert!(!note.exists() && !mp.exists(), "moved to done/, its mark gone");
    // a done mark whose move failed starts no child by itself
    let stuck = import.join("Stuck.note");
    std::fs::write(&stuck, sample().bytes()).unwrap();
    write_mark(&r, &stuck, grimoire::pdfimport::MarkState::Done, &w.id, true);
    assert!(noteimport::scan::waiting(&r).is_empty());
}

#[test]
fn a_making_mark_whose_notebook_is_gone_is_imported_afresh() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("makinggone");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let note = import.join("Gone.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    age(&note, 60);
    // a making mark naming a notebook found neither in place nor in its work folder: its rename into place may
    // have failed (the work folder then goes) before the mark could go, so nothing may have been made
    let (w, _) = noteimport::import_bytes(&std::fs::read(&note).unwrap(), "Gone", "", None, &mut |_, _| {}).unwrap();
    assert_eq!(store_delete(&w.id), 0);
    write_mark(&r, &note, grimoire::pdfimport::MarkState::Making, &w.id, false);
    let l = noteimport::scan::look(&r, None, SystemTime::now());
    assert_eq!((l.imported.len(), count_notebooks()), (1, 1), "imported afresh, never filed away unmade");
    assert!(!note.exists());
}

#[test]
fn the_child_says_a_held_lock_once_in_its_log() {
    let _g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tmp("saylock");
    let root = dir.join("root");
    let import = root.join("import");
    std::fs::create_dir_all(&import).unwrap();
    let note = import.join("Waits.note");
    std::fs::write(&note, sample().bytes()).unwrap();
    age(&note, 60);
    let r = root.to_string_lossy().into_owned();
    assert_eq!(store_init(&r), 0);
    let held = std::fs::File::create(grimoire::util::lock_file_path(&format!("{r}/import/.lock"))).unwrap();
    // SAFETY: flock on a descriptor this test owns; the lock goes when the file closes.
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    let mut log = Vec::new();
    noteimport::scan::looks(&r, None, 3, std::time::Duration::from_millis(1), &mut log);
    let log = String::from_utf8(log).unwrap();
    assert_eq!(log.matches("another import holds the import lock").count(), 1, "{log}");
    assert!(note.is_file());
    drop(held);
    let mut log = Vec::new();
    noteimport::scan::looks(&r, None, 3, std::time::Duration::from_millis(1), &mut log);
    assert!(log.is_empty() && !note.exists());
}
