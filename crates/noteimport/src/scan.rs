//! The way in on the tablet: `.note` files dropped into Grimoire's `import/` folder, where PDFs are dropped
//! (`Document/Grimoire/import` on the tablet's storage). A file in `import/` becomes a notebook at the top of
//! the Library, one in `import/<Folder>/` a notebook in Library folder `<Folder>`; once made, the file moves
//! to `import/done/<name>-<YYYYMMDD-HHMMSS>.note`, as an imported PDF does.
//!
//! The core is not changed for this: the tablet's program starts a child of its own (`--note-import`) at its
//! start, before the core's main loop, when a `.note` waits there (`start_child`). The child takes the core's
//! import lock with the core's own `pdfimport::lock_take` (so where `GRIMOIRE_LOCKS` names a folder, as the
//! tablet's shell does because the shared storage has no file locks, the lock is the core's file there), and
//! makes the notebooks while the core comes up; neither ever sees the other's half-made work. The Library lists
//! each notebook the next time it reads its list (as it comes in front, or opens a folder). A lock it cannot
//! take is said in the log.
//!
//! A file still being copied (changed in the last 5 seconds, or cut short) waits for a later look of the same
//! child (every 5 seconds, for 2 minutes) or for the next start. A file that does not read stays where it is,
//! and the log says why. The log names no file and no notebook: ids, counts and reasons only, as the core's.
//!
//! Each import is recorded in `import/.note-marks/<hash of the file's path>`, in the core's mark form
//! (pdfimport.rs): `making` with the notebook's id once its work folder is whole, `done` once it is in place,
//! removed once the file is in `done/`; a `done` mark with `page=1` says a move to `done/` failed. A mark is for
//! one path and the file's size and time there (whole seconds): a copy at that path with the same size and time
//! counts as the same file, and only a file of another size or time, or one at another path, is a new one. A file
//! with a `done` mark is not made a notebook again, also when its move fails (a name too long for `done/`) and when
//! the owner deletes the notebook made of it; to import it again, rename it. A file with a `making` mark has its
//! work folder put in place if it was not; when its notebook is found neither in place nor whole in its work
//! folder, none was finished (or the owner deleted it before the next look), and the file is imported afresh.
//! Either way the file is moved when it can be. A later start starts a child for a marked file until a move fails
//! once; after that, only a child started for another file, or `noteimport --scan`, tries the move again. One
//! window is left: a child stopped in the milliseconds between its work folder becoming whole and its `making`
//! mark being written leaves a whole work folder with no mark, which the core puts in place, and the next start
//! makes the file a notebook once more. The marks are kept apart from the core's own (`import/.marks`), which the
//! core lists and acts on.

use crate::convert::Target;
use crate::note::NOTE_MAX_BYTES;
use crate::write::{Stage, Written};
use grimoire::pdfimport::{lock_release_if_idle, lock_take, mark_parse, mark_text, Lock, Mark, MarkState};
use grimoire::prelude::*;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The argument the tablet's program starts its child with.
pub const CHILD_ARG: &str = "--note-import";
/// What a move says of a file that changed while it was read.
const CHANGED: &str = "changed while it was read";
/// A file whose time is this recent may still be being copied: it waits.
pub const SETTLE: Duration = Duration::from_secs(5);
/// The marks' folder, under the data root.
pub const MARKS: &str = "import/.note-marks";

/// A `.note` waiting in `import/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub path: PathBuf,
    /// its path under the data root ("import/<Folder>/<name>.note"), which its mark holds
    pub src: String,
    /// its notebook's name: the file's, without `.note`
    pub name: String,
    /// its Library folder ("" for the top level)
    pub folder: String,
}

fn is_note(name: &str) -> bool {
    !name.starts_with('.') && name.len() > 5 && name.is_char_boundary(name.len() - 5) && name[name.len() - 5..].eq_ignore_ascii_case(".note") && !name.contains(['\n', '\r'])
}

fn plain_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

/// The `.note` files in `root/import/` and in its folders one level down (but `done/` in any letter case, as the
/// core skips it, and dot-folders): plain files only (a link is left as it is), with names in UTF-8, in name order.
pub fn dropped(root: &str) -> Vec<Dropped> {
    let dir = Path::new(root).join("import");
    let mut out = Vec::new();
    let mut look = |d: &Path, folder: &str| {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_note(n)).collect();
        names.sort_by(|a, b| name_cmp(a, b));
        for n in names {
            let path = d.join(&n);
            if plain_file(&path) && path.as_os_str().len() < 600 {
                let src = if folder.is_empty() { format!("import/{n}") } else { format!("import/{folder}/{n}") };
                out.push(Dropped { name: crate::name_of(&path), path, src, folder: folder.to_string() });
            }
        }
    };
    look(&dir, "");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut folders: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && !n.eq_ignore_ascii_case("done") && store_folder_valid(n))
            .collect();
        folders.sort_by(|a, b| name_cmp(a, b));
        for f in folders {
            look(&dir.join(&f), &f);
        }
    }
    out
}

/// The dropped files a child has work for: every one but those whose `done` mark says a move to `done/` failed
/// (made notebooks already, they wait for a child started for another file).
pub fn waiting(root: &str) -> Vec<Dropped> {
    dropped(root).into_iter().filter(|d| !matches!(mark_of(root, d), Some(m) if m.state == MarkState::Done && m.page != 0)).collect()
}

// ---- marks ----

fn fnv(s: &str) -> u64 {
    s.bytes().fold(14695981039346656037u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
}

/// The mark file of a dropped file's path.
pub fn mark_path(root: &str, src: &str) -> PathBuf {
    Path::new(root).join(MARKS).join(format!("{:016x}", fnv(src)))
}

fn size_time(path: &Path) -> Option<(u64, i64)> {
    std::fs::symlink_metadata(path).ok().map(|m| (m.len(), m.mtime()))
}

/// The mark of `d` when it is for the file there now (its path, size and time); another is removed.
fn mark_of(root: &str, d: &Dropped) -> Option<Mark> {
    let p = mark_path(root, &d.src);
    let t = std::fs::read(&p).ok()?;
    let m = mark_parse(&t).filter(|m| m.src == d.src)?;
    if Some((m.size, m.mtime)) == size_time(&d.path) {
        Some(m)
    } else {
        let _ = std::fs::remove_file(&p);
        None
    }
}

/// Writes the mark of `d`; `stuck`: a move to done/ failed (`page=1`).
fn mark_put(root: &str, d: &Dropped, state: MarkState, id: &str, size: u64, mtime: i64, stuck: bool) -> bool {
    let dir = Path::new(root).join(MARKS);
    let m = Mark { state, id: id.to_string(), src: d.src.clone(), size, mtime, at: wall_time(), page: stuck as u32, ..Default::default() };
    mkdir_p(&dir.to_string_lossy()) == 0 && write_file_atomic(&mark_path(root, &d.src).to_string_lossy(), mark_text(&m).as_bytes()) == 0
}

fn mark_drop(root: &str, d: &Dropped) {
    let _ = std::fs::remove_file(mark_path(root, &d.src));
}

/// Marks whose file is no longer at its path go (at most 1024 a look).
fn marks_prune(root: &str) {
    let Ok(rd) = std::fs::read_dir(Path::new(root).join(MARKS)) else { return };
    for e in rd.flatten().take(1024) {
        let keep = std::fs::read(e.path()).ok().and_then(|t| mark_parse(&t)).is_some_and(|m| plain_file(&Path::new(root).join(&m.src)));
        if !keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---- a look ----

/// What one look did.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// (the file, the notebook made of it)
    pub imported: Vec<(PathBuf, Written)>,
    /// (the file, why it was not made a notebook): left where it is
    pub failed: Vec<(PathBuf, String)>,
    /// files that may still be being copied
    pub waiting: usize,
    /// files made notebooks before (a `done` mark) that still could not be moved to done/: left where they are
    pub stuck: usize,
    /// the import lock was not taken: nothing was looked at. Some(EWOULDBLOCK) while another import holds it;
    /// any other errno, a lock that cannot be taken at all
    pub busy: Option<i32>,
}

fn stamp() -> String {
    let tm = local_tm(wall_time());
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Moves an imported file to import/done/, only when the name still holds the file that was read (the same
/// device, inode, size and time): a file put there meanwhile is left for the next look.
fn file_away(root: &str, d: &Dropped, was: Option<&std::fs::Metadata>) -> Result<PathBuf, String> {
    let now = std::fs::symlink_metadata(&d.path).map_err(|e| e.to_string())?;
    if let Some(was) = was {
        if now.dev() != was.dev() || now.ino() != was.ino() || now.len() != was.len() || now.mtime() != was.mtime() || now.mtime_nsec() != was.mtime_nsec() {
            return Err(CHANGED.into());
        }
    }
    let done = Path::new(root).join("import/done");
    std::fs::create_dir_all(&done).map_err(|e| e.to_string())?;
    let base = format!("{}-{}", d.name, stamp());
    for k in 1..100 {
        let n = if k == 1 { format!("{base}.note") } else { format!("{base}-{k}.note") };
        let to = done.join(n);
        if std::fs::symlink_metadata(&to).is_err() {
            std::fs::rename(&d.path, &to).map_err(|e| e.to_string())?;
            return Ok(to);
        }
    }
    Err("import/done/ has no free name for it".into())
}

/// A file with a mark for it as it is: its notebook was made (`done`), or its work folder was whole (`making`).
/// A whole work folder not yet in place goes into place; the mark becomes `done`; the file moves to done/ when it
/// can, and a move that fails is recorded (`page=1`) and counted. A `done` file is never made again, even when
/// its notebook was deleted since. A `making` mark whose notebook is found neither in place nor whole in its work
/// folder may be of an import that never finished (its rename failed, the child was stopped before the mark
/// went): false, and the file is imported afresh.
fn finish_marked(root: &str, d: &Dropped, m: &Mark, out: &mut Look) -> bool {
    let mut dir = String::new();
    let placed = store_notebook_dir(&m.id, &mut dir, 600) == 0 && Path::new(&dir).join("notebook.ini").is_file();
    if m.state == MarkState::Making && !placed {
        let work = format!("{root}/notebooks/.import-{}", m.id);
        let whole = !dir.is_empty() && Path::new(&work).join("notebook.ini").is_file() && !Path::new(&dir).exists();
        if !(whole && std::fs::rename(&work, &dir).is_ok()) {
            mark_drop(root, d);
            return false;
        }
        eprintln!("noteimport: put in place notebook {} a cut-off import had finished", m.id);
    }
    match file_away(root, d, None) {
        Ok(_) => mark_drop(root, d),
        Err(_) => {
            out.stuck += 1;
            if (m.state != MarkState::Done || m.page == 0) && !mark_put(root, d, MarkState::Done, &m.id, m.size, m.mtime, true) {
                eprintln!("noteimport: notebook {}: its mark could not be written", m.id);
            }
        }
    }
    true
}

/// One look at `root/import/`, under the core's import lock: every dropped file that has held still made into a
/// notebook, at pages of `target` (None: each file's own). The store root must be `root` (`store_init`).
pub fn look(root: &str, target: Option<Target>, now: SystemTime) -> Look {
    let mut out = Look::default();
    let files = dropped(root);
    if files.is_empty() {
        marks_prune(root);
        return out;
    }
    match lock_take() {
        Lock::Fresh | Lock::Held => {}
        // (said by the caller: the child once a run, the CLI on its output)
        Lock::Busy(e) => {
            out.busy = Some(e);
            return out;
        }
    }
    let n = files.len();
    for (k, d) in files.iter().enumerate() {
        let k = k + 1;
        let Ok(meta) = std::fs::symlink_metadata(&d.path) else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        if let Some(m) = mark_of(root, d) {
            if matches!(m.state, MarkState::Done | MarkState::Making) && finish_marked(root, d, &m, &mut out) {
                continue;
            }
        }
        // (a time ahead of the clock counts as old, as the core's PDF scan takes it)
        if meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age < SETTLE) {
            out.waiting += 1;
            continue;
        }
        if meta.len() > NOTE_MAX_BYTES as u64 {
            out.failed.push((d.path.clone(), "the file is bigger than 256 MB".into()));
            eprintln!("noteimport: import file {k} of {n}: bigger than 256 MB; left in import/");
            continue;
        }
        let mut data = Vec::new();
        let read = std::fs::File::open(&d.path).and_then(|mut f| f.by_ref().take(NOTE_MAX_BYTES as u64 + 1).read_to_end(&mut data));
        if let Err(e) = read {
            out.failed.push((d.path.clone(), format!("the file does not read ({e})")));
            eprintln!("noteimport: import file {k} of {n}: it does not read ({e}); left in import/");
            continue;
        }
        let (size, mtime) = (meta.len(), meta.mtime());
        let mut marked = true;
        let mut made_id = String::new();
        let made = crate::import_bytes(&data, &d.name, &d.folder, target, &mut |stage, id| {
            let state = if stage == Stage::Built { MarkState::Making } else { MarkState::Done };
            marked &= mark_put(root, d, state, id, size, mtime, false);
            made_id = id.to_string();
        });
        drop(data);
        match made {
            Ok((w, report)) => {
                eprintln!("noteimport: import file {k} of {n} made notebook {}: {}", w.id, report.to_string().trim_end().replace('\n', "; "));
                match file_away(root, d, Some(&meta)) {
                    Ok(_) => {
                        mark_drop(root, d);
                        eprintln!("noteimport: import file {k} of {n} moved to import/done/");
                    }
                    // (its mark is of the file as it was read: the file as it is now is a new file)
                    Err(e) if e == CHANGED => {
                        eprintln!("noteimport: import file {k} of {n} {e}: its notebook is of the file as it was read, and the file as it is now is a new one for a later look")
                    }
                    Err(e) => {
                        if marked && mark_put(root, d, MarkState::Done, &made_id, size, mtime, true) {
                            eprintln!("noteimport: import file {k} of {n} stays in import/ ({e}), marked as imported: it is not made a notebook again");
                        } else {
                            eprintln!("noteimport: import file {k} of {n} stays in import/ ({e}) and its mark could not be written: a later look may make it again");
                        }
                    }
                }
                out.imported.push((d.path.clone(), w));
            }
            Err(why) => {
                mark_drop(root, d);
                // (a file cut short reads as one with no index: it may still be coming)
                if why.contains("cut short") && meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age < Duration::from_secs(60)) {
                    out.waiting += 1;
                } else {
                    eprintln!("noteimport: import file {k} of {n}: {why}; left in import/");
                    out.failed.push((d.path.clone(), why));
                }
            }
        }
    }
    marks_prune(root);
    lock_release_if_idle();
    out
}

/// The notebook page of the device the child runs on: GRIMOIRE_PANEL's rectangle, upright, at GRIMOIRE_DPI.
fn device_target() -> Option<Target> {
    let panel = std::env::var("GRIMOIRE_PANEL").ok()?;
    let v: Vec<i32> = panel.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let (w, h) = (*v.get(2)?, *v.get(3)?);
    if !(100..=6000).contains(&w) || !(100..=6000).contains(&h) {
        return None;
    }
    let dpi = std::env::var("GRIMOIRE_DPI").ok().and_then(|d| d.parse::<f32>().ok()).filter(|d| *d > 50.0).unwrap_or(300.0);
    Some(Target { w: w.min(h), h: w.max(h), dpi })
}

/// The child's run (`--note-import`): with the caps of the core's own background children (oom_score_adj 500 and
/// an address-space limit, childcaps.rs), looks at GRIMOIRE_ROOT's `import/` until nothing waits there (every 5
/// seconds, for at most 2 minutes), the notebooks made at the device's page. A lock that cannot be taken at all
/// ends it at once. 0, or 2 without a data root.
pub fn run_child() -> i32 {
    let Some(root) = std::env::var("GRIMOIRE_ROOT").ok().filter(|r| r.starts_with('/')) else {
        eprintln!("noteimport: no data root (GRIMOIRE_ROOT)");
        return 2;
    };
    child_caps_apply(child_margin(BgKind::ImportFolder));
    if store_init(&root) != 0 {
        return 2;
    }
    let target = device_target();
    if let Some(t) = target {
        store_set_device(t.dpi, t.w, t.h);
    }
    looks(&root, target, 24, Duration::from_secs(5), &mut std::io::stderr());
    0
}

/// The child's looks: at most `tries`, `pause` apart, until nothing waits; a lock held by another import is said
/// once, and one that cannot be taken at all is said and ends them. The lines go to `log` (the child's: grimoire.log).
pub fn looks(root: &str, target: Option<Target>, tries: u32, pause: Duration, log: &mut dyn std::io::Write) {
    let mut said = false;
    for _ in 0..tries {
        let l = look(root, target, SystemTime::now());
        match l.busy {
            Some(e) if e != libc::EWOULDBLOCK => {
                let _ = writeln!(log, "noteimport: the import lock cannot be taken ({}): the .note files wait for a later start", strerror(e));
                break;
            }
            Some(_) if !said => {
                said = true;
                let _ = writeln!(log, "noteimport: another import holds the import lock: the .note files wait (looking again for 2 minutes)");
            }
            Some(_) => {}
            None if l.waiting == 0 => break,
            None => {}
        }
        std::thread::sleep(pause);
    }
}

/// At the program's start: when a `.note` waits in GRIMOIRE_ROOT's `import/`, starts `exe --note-import` beside
/// it (its input from /dev/null, its output into the log) and a thread that only waits for it to end. Whether
/// it started one.
pub fn start_child(exe: &Path) -> bool {
    let Some(root) = std::env::var("GRIMOIRE_ROOT").ok().filter(|r| r.starts_with('/')) else { return false };
    if waiting(&root).is_empty() {
        return false;
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(CHILD_ARG).stdin(std::process::Stdio::null());
    // (its words go to the log, as a stray write to this program's stdout does)
    if let Ok(log) = std::os::fd::AsFd::as_fd(&std::io::stderr()).try_clone_to_owned() {
        cmd.stdout(log);
    }
    match cmd.spawn() {
        Ok(mut child) => {
            eprintln!("noteimport: a .note waits in import/: making it a notebook (child {})", child.id());
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(e) => {
            eprintln!("noteimport: the import could not start ({e}); the next start tries again");
            false
        }
    }
}
