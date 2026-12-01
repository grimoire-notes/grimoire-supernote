//! The way in on the tablet: `.note` files dropped into Grimoire's `import/` folder, where PDFs are dropped
//! (`Document/Grimoire/import` on the tablet's storage). A file in `import/` becomes a notebook at the top of
//! the Library, one in `import/<Folder>/` a notebook in Library folder `<Folder>`; once made, the file moves
//! to `import/done/<name>-<YYYYMMDD-HHMMSS>.note`, as an imported PDF does.
//!
//! The core is not changed for this: the tablet's program starts a child of its own (`--note-import`) at its
//! start, before the core's main loop, when a `.note` waits there (`start_child`). The child makes the
//! notebooks while the core comes up, holding the core's import lock (`import/.lock`) as the core's own imports
//! do, so neither ever sees the other's half-made work; the Library lists each notebook the next time it reads
//! its list (as it comes in front, or opens a folder). A file still being copied (changed in the last 5
//! seconds, or cut short) waits for a later look of the same child (every 5 seconds, for 2 minutes) or for the
//! next start. A file that does not read stays where it is, and the log says why.

use crate::convert::Target;
use crate::note::NOTE_MAX_BYTES;
use crate::write::Written;
use grimoire::prelude::*;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The argument the tablet's program starts its child with.
pub const CHILD_ARG: &str = "--note-import";
/// A file whose time is this recent may still be being copied: it waits.
pub const SETTLE: Duration = Duration::from_secs(5);

/// A `.note` waiting in `import/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub path: PathBuf,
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

/// The `.note` files in `root/import/` and in its folders one level down (but `done/` and dot-folders): plain
/// files only (a link is left as it is), with names in UTF-8, in name order.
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
                out.push(Dropped { name: crate::name_of(&path), path, folder: folder.to_string() });
            }
        }
    };
    look(&dir, "");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut folders: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && n != "done" && store_folder_valid(n))
            .collect();
        folders.sort_by(|a, b| name_cmp(a, b));
        for f in folders {
            look(&dir.join(&f), &f);
        }
    }
    out
}

/// What one look did.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// (the file, the notebook made of it)
    pub imported: Vec<(PathBuf, Written)>,
    /// (the file, why it was not made a notebook): left where it is
    pub failed: Vec<(PathBuf, String)>,
    /// files that may still be being copied
    pub waiting: usize,
    /// the import lock was held elsewhere: nothing was looked at
    pub busy: bool,
}

/// The core's import lock, held while this lives.
struct Lock(i32);

impl Lock {
    fn take(root: &str) -> Option<Lock> {
        let path = std::ffi::CString::new(format!("{root}/import/.lock")).ok()?;
        // SAFETY: open and flock on a NUL-terminated path and the descriptor it returns, closed in Drop.
        unsafe {
            let fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | libc::O_NOFOLLOW, 0o644);
            if fd < 0 {
                return None;
            }
            if libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) != 0 {
                libc::close(fd);
                return None;
            }
            Some(Lock(fd))
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: the descriptor Lock::take opened; closing it lets the lock go.
        unsafe { libc::close(self.0) };
    }
}

fn stamp() -> String {
    let tm = local_tm(wall_time());
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// Moves an imported file to import/done/, only when the name still holds the file that was read (the same
/// device, inode, size and time): a file put there meanwhile is left for the next look.
fn file_away(root: &str, d: &Dropped, was: &std::fs::Metadata) -> Result<PathBuf, String> {
    let now = std::fs::symlink_metadata(&d.path).map_err(|e| e.to_string())?;
    if now.dev() != was.dev() || now.ino() != was.ino() || now.len() != was.len() || now.mtime() != was.mtime() || now.mtime_nsec() != was.mtime_nsec() {
        return Err("the file changed while it was read".into());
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

/// One look at `root/import/`, under the import lock: every dropped file that has held still made into a
/// notebook, at pages of `target` (None: each file's own). The store root must be `root` (`store_init`).
pub fn look(root: &str, target: Option<Target>, now: SystemTime) -> Look {
    let mut out = Look::default();
    let files = dropped(root);
    if files.is_empty() {
        return out;
    }
    let Some(_lock) = Lock::take(root) else {
        out.busy = true;
        return out;
    };
    for d in files {
        let Ok(meta) = std::fs::symlink_metadata(&d.path) else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        // (a time ahead of the clock counts as old, as the core's PDF scan takes it)
        if meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age < SETTLE) {
            out.waiting += 1;
            continue;
        }
        if meta.len() > NOTE_MAX_BYTES as u64 {
            out.failed.push((d.path.clone(), "the file is bigger than 256 MB".into()));
            continue;
        }
        let mut data = Vec::new();
        let read = std::fs::File::open(&d.path).and_then(|mut f| f.by_ref().take(NOTE_MAX_BYTES as u64 + 1).read_to_end(&mut data));
        if let Err(e) = read {
            out.failed.push((d.path.clone(), format!("the file does not read ({e})")));
            continue;
        }
        match crate::import_bytes(&data, &d.name, &d.folder, target) {
            Ok((w, report)) => {
                eprintln!("noteimport: {} made notebook {} \"{}\": {}", d.path.display(), w.id, w.name, report.to_string().trim_end().replace('\n', "; "));
                match file_away(root, &d, &meta) {
                    Ok(to) => eprintln!("noteimport: {} moved to {}", d.path.display(), to.display()),
                    Err(e) => eprintln!("noteimport: {} stays in import/ ({e}); its notebook is made", d.path.display()),
                }
                out.imported.push((d.path.clone(), w));
            }
            Err(why) => {
                // (a file cut short reads as one with no index: it may still be coming)
                if why.contains("cut short") && meta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age < Duration::from_secs(60)) {
                    out.waiting += 1;
                } else {
                    eprintln!("noteimport: {}: {why}; left in import/", d.path.display());
                    out.failed.push((d.path.clone(), why));
                }
            }
        }
    }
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

/// The child's run (`--note-import`): looks at GRIMOIRE_ROOT's `import/` until nothing waits there (every 5
/// seconds, for at most 2 minutes), the notebooks made at the device's page. 0, or 2 without a data root.
pub fn run_child() -> i32 {
    let Some(root) = std::env::var("GRIMOIRE_ROOT").ok().filter(|r| r.starts_with('/')) else {
        eprintln!("noteimport: no data root (GRIMOIRE_ROOT)");
        return 2;
    };
    if store_init(&root) != 0 {
        return 2;
    }
    let target = device_target();
    if let Some(t) = target {
        store_set_device(t.dpi, t.w, t.h);
    }
    for _ in 0..24 {
        let l = look(&root, target, SystemTime::now());
        if !l.busy && l.waiting == 0 {
            break;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    0
}

/// At the program's start: when a `.note` waits in GRIMOIRE_ROOT's `import/`, starts `exe --note-import` beside
/// it (its input from /dev/null, its output into the log) and a thread that only waits for it to end. Whether
/// it started one.
pub fn start_child(exe: &Path) -> bool {
    let Some(root) = std::env::var("GRIMOIRE_ROOT").ok().filter(|r| r.starts_with('/')) else { return false };
    if dropped(&root).is_empty() {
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
