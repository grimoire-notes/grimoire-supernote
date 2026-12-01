//! The notebook folder, written as the core's own imports write one: built in `notebooks/.import-<id>/` (which
//! the Library never lists), each page by the core's page writer, the template pictures into its `bg/` with
//! their index and `pages.ini`, then `nav.ini`, `links.ini` and `weblinks.ini`, and `notebook.ini` last; then
//! renamed into place. A work folder that holds `notebook.ini` is whole: the core's next import scan puts one
//! that was cut off into place, and removes any other (bgwork_template.rs, import_leftovers).
//!
//! The data root is the core's store root (`store_init`), set by the caller.

use crate::convert::{Converted, LINK_SEED};
use grimoire::pdfimport::unique_import_name;
use grimoire::prelude::*;
use std::path::Path;

/// A notebook written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub id: String,
    pub name: String,
    /// its folder under the data root
    pub dir: String,
}

/// links.ini's limits as the core reads it (nav.rs): at most 4000 links in a notebook.
const LINKS_MAX: usize = 4000;

fn fresh_id() -> Result<String, String> {
    let root = store_root();
    for _ in 0..16 {
        let mut id = String::new();
        store_make_id(&mut id);
        let mut dir = String::new();
        let work = format!("{root}/notebooks/.import-{id}");
        if store_notebook_dir(&id, &mut dir, 600) == 0 && !Path::new(&dir).exists() && !Path::new(&work).exists() {
            return Ok(id);
        }
    }
    Err("no fresh notebook id".into())
}

fn sync_dir(dir: &str) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

fn write(path: &str, text: &[u8]) -> Result<(), String> {
    if write_file_atomic(path, text) != 0 {
        return Err(format!("{} could not be written", Path::new(path).file_name().map_or("a file".into(), |n| n.to_string_lossy())));
    }
    Ok(())
}

/// Writes `conv` as a new notebook named `name` (numbered when a notebook has the name) in Library folder
/// `folder` ("" for the top level).
pub fn write_notebook(conv: &mut Converted, name: &str, folder: &str) -> Result<Written, String> {
    let root = store_root();
    let id = fresh_id()?;
    let work = format!("{root}/notebooks/.import-{id}");
    let mut final_ = String::new();
    if store_notebook_dir(&id, &mut final_, 600) != 0 {
        return Err("no notebook folder for its id".into());
    }
    let built = build(conv, &id, &work, name, folder);
    let written = built.and_then(|w| {
        std::fs::rename(&work, &final_).map_err(|e| format!("the notebook could not be moved into place ({e})"))?;
        sync_dir(&format!("{root}/notebooks"));
        Ok(w)
    });
    match written {
        Ok(mut w) => {
            w.dir = final_;
            thumb(conv, &id);
            Ok(w)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            Err(e)
        }
    }
}

fn build(conv: &mut Converted, id: &str, work: &str, name: &str, folder: &str) -> Result<Written, String> {
    let _ = std::fs::remove_dir_all(work);
    let t = conv.target;
    let bgdir = format!("{work}/bg");
    let any_picture = conv.pages.iter().any(|p| p.picture.is_some());
    if mkdir_p(if any_picture { &bgdir } else { work }) != 0 {
        return Err(format!("notebooks/ cannot be written ({})", strerror(errno())));
    }
    let n = conv.pages.len();
    let pids: Vec<u32> = (1..=n as u32).collect();
    let mut papers: Vec<PaperKind> = Vec::with_capacity(n);
    let mut ix = BgIndex::default();
    for (i, cp) in conv.pages.iter_mut().enumerate() {
        let mut paper = PAPER_BLANK;
        if let Some(pic) = cp.picture.as_ref() {
            let (mut pic_id, mut added) = (0u32, false);
            if bgindex_claim(&mut ix, &bgdir, bgimage_key(pic), &mut pic_id, &mut added) != 0 {
                return Err("out of memory".into());
            }
            if added {
                let mut file = String::new();
                bgimage_file(&bgdir, pic_id, &mut file, 900);
                if bgimage_write_png(&file, pic) != 0 {
                    return Err("a template's picture could not be written".into());
                }
            }
            // a template: a page added after it is on it too
            paper = paper_image(PAPER_ROLE_TEMPLATE, pic_id);
        }
        cp.page.paper = paper;
        cp.page.nb.set_bytes(id.as_bytes());
        papers.push(paper);
        if store_write_page_in(work, pids[i], &cp.page) != 0 {
            return Err(format!("page {} could not be written", i + 1));
        }
    }
    if any_picture && (bgindex_save(&bgdir, &ix) != 0 || store_write_pages_list_in(&bgdir, &pids, &papers) != 0) {
        return Err("the template pictures' index could not be written".into());
    }
    bgindex_free(&mut ix);
    // named sections (nav.ini) and the links to its own pages (links.ini), in the core's forms (nav.rs)
    if !conv.sections.is_empty() {
        let mut text = String::from("# Grimoire: page names\n");
        for (i, name) in &conv.sections {
            text.push_str(&format!("name.{}={}\n", pids[*i], name));
        }
        write(&format!("{work}/nav.ini"), text.as_bytes())?;
    }
    if !conv.links.is_empty() {
        let mut links: Vec<(u32, u32, u32, Rect)> = Vec::new();
        let mut per_page = vec![0u32; n];
        for l in conv.links.iter().take(LINKS_MAX) {
            let seed = LINK_SEED + per_page[l.from];
            per_page[l.from] += 1;
            links.push((pids[l.from], seed, pids[l.to], l.area));
        }
        links.sort_by_key(|&(p, s, _, _)| (p, s));
        let mut text = String::from("# Grimoire: links drawn on pages\n");
        for (p, s, to, a) in links {
            text.push_str(&format!("link.{p}={s:08x},p{to}\narea.{p}={s:08x},{},{},{},{}\n", a.x, a.y, a.w, a.h));
        }
        write(&format!("{work}/links.ini"), text.as_bytes())?;
    }
    let mut nb = NotebookInfo::default();
    nb.id.set(id);
    let mut all = Vec::new();
    store_list(&mut all);
    let mut cut = FixedStr::<STORE_NAME_LEN>::new();
    cut.set_cut(name.trim());
    let given = unique_import_name(cut.as_str(), &all);
    nb.name.set_cut(&given);
    if !folder.is_empty() && store_folder_valid(folder) {
        nb.folder.set_cut(folder);
    }
    nb.paper = papers.first().copied().unwrap_or(PAPER_BLANK);
    nb.created = wall_time();
    nb.modified = nb.created;
    nb.page_ids = pids.clone();
    nb.next_page_id = n as u32 + 1;
    nb.page_w = t.w;
    nb.page_h = t.h;
    if !conv.weblinks.is_empty() {
        let mut wl = WebLinks::default();
        let mut per_page = vec![0u32; n];
        for w in &conv.weblinks {
            per_page[w.page] += 1;
            wl.push(WebLink { pid: pids[w.page], seed: per_page[w.page], area: w.area, address: w.address.clone() });
        }
        if weblinks_save_in(work, &mut wl, &nb) != 0 {
            return Err("its web links could not be written".into());
        }
    }
    // notebook.ini last: a work folder holding it is whole
    if store_write_info_in(work, &nb) != 0 {
        return Err("notebook.ini could not be written".into());
    }
    sync_dir(work);
    Ok(Written { id: id.to_string(), name: nb.name.as_str().to_string(), dir: String::new() })
}

/// The Library's card: page 1 drawn as the core draws it (on its picture, now that the notebook is in place).
fn thumb(conv: &Converted, id: &str) {
    let Some(first) = conv.pages.first() else { return };
    let mut c = Canvas::default();
    if canvas_init(&mut c, conv.target.w / 3, conv.target.h / 3) == 0 {
        page_render_thumb(&mut c, &first.page, conv.target.dpi);
        store_save_thumb(id, &c);
    }
    canvas_free(&mut c);
}
