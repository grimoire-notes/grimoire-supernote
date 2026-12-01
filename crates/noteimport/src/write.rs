//! The notebook folder, written as the core's own imports write one: built in `notebooks/.import-<id>/` (which
//! the Library never lists), a page at a time by the core's page writer, each template's picture once into its
//! `bg/` with their index and `pages.ini`, then `nav.ini`, `links.ini` and `weblinks.ini`, and `notebook.ini`
//! last; then renamed into place. At most one page and one picture are held at a time. A work folder that holds `notebook.ini` is whole: the core's next import scan puts one
//! that was cut off into place, and removes any other (bgwork_template.rs, import_leftovers).
//!
//! The data root is the core's store root (`store_init`), set by the caller.

use crate::convert::{Conversion, PaperRef, Report, Target, LINK_SEED};
use crate::note::NoteFile;
use grimoire::pdfimport::unique_import_name;
use grimoire::prelude::*;
use std::collections::HashMap;
use std::path::Path;

/// A notebook written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub id: String,
    pub name: String,
    /// its folder under the data root
    pub dir: String,
}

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

/// Where a notebook being written stands, for the caller to record (scan.rs, its marks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// its work folder is whole (notebook.ini written), not yet in place
    Built,
    /// renamed into place
    Placed,
}

/// Writes `file` as a new notebook named `name` (numbered when a notebook has the name) in Library folder
/// `folder` ("" for the top level), at the notebook page `t`. A page at a time: its strokes are made, its
/// template's picture made once for every page on that template, and both written and let go before the next
/// page. `on` is told when the work folder is whole and when the notebook is in place.
pub fn write_notebook(file: &NoteFile, t: Target, name: &str, folder: &str, on: &mut dyn FnMut(Stage, &str)) -> Result<(Written, Report), String> {
    let root = store_root();
    let id = fresh_id()?;
    let work = format!("{root}/notebooks/.import-{id}");
    let mut final_ = String::new();
    if store_notebook_dir(&id, &mut final_, 600) != 0 {
        return Err("no notebook folder for its id".into());
    }
    let mut conv = Conversion::new(file, t);
    let built = build(&mut conv, &id, &work, name, folder);
    let written = built.and_then(|(w, first)| {
        on(Stage::Built, &id);
        std::fs::rename(&work, &final_).map_err(|e| format!("the notebook could not be moved into place ({e})"))?;
        sync_dir(&format!("{root}/notebooks"));
        on(Stage::Placed, &id);
        Ok((w, first))
    });
    match written {
        Ok((mut w, first)) => {
            w.dir = final_;
            if let Some(page) = first {
                thumb(&page, &id, t);
            }
            Ok((w, conv.report))
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            Err(e)
        }
    }
}

fn build(conv: &mut Conversion, id: &str, work: &str, name: &str, folder: &str) -> Result<(Written, Option<Box<Page>>), String> {
    let _ = std::fs::remove_dir_all(work);
    let t = conv.target;
    let bgdir = format!("{work}/bg");
    if mkdir_p(work) != 0 {
        return Err(format!("notebooks/ cannot be written ({})", strerror(errno())));
    }
    let n = conv.pages();
    let pids: Vec<u32> = (1..=n as u32).collect();
    let mut papers: Vec<PaperKind> = Vec::new();
    if papers.try_reserve_exact(n).is_err() {
        return Err("out of memory".into());
    }
    let mut ix = BgIndex::default();
    // each template block's paper, made once: Ok(the picture's id), or Err(why it was left out; None for white)
    let mut made: HashMap<usize, Result<u32, Option<String>>> = HashMap::new();
    let mut first = None;
    for (i, &pid) in pids.iter().enumerate() {
        let (mut page, paper) = conv.page(i);
        let mut kind = PAPER_BLANK;
        if let PaperRef::Template { block } = paper {
            let got = match made.get(&block) {
                Some(Err(Some(why))) => {
                    *conv.report.templates_left_out.entry(why.clone()).or_default() += 1;
                    Err(None)
                }
                Some(other) => other.clone(),
                None => {
                    let got = match conv.picture(i) {
                        Ok(pic) => {
                            if !Path::new(&bgdir).is_dir() && mkdir_p(&bgdir) != 0 {
                                return Err(format!("notebooks/ cannot be written ({})", strerror(errno())));
                            }
                            let (mut pic_id, mut added) = (0u32, false);
                            if bgindex_claim(&mut ix, &bgdir, bgimage_key(&pic), &mut pic_id, &mut added) != 0 {
                                return Err("out of memory".into());
                            }
                            if added {
                                let mut file = String::new();
                                bgimage_file(&bgdir, pic_id, &mut file, 900);
                                if bgimage_write_png(&file, &pic) != 0 {
                                    return Err("a template's picture could not be written".into());
                                }
                            }
                            Ok(pic_id)
                        }
                        Err(why) => Err(why),
                    };
                    made.insert(block, got.clone());
                    got
                }
            };
            if let Ok(pic_id) = got {
                // a template: a page added after it is on it too
                kind = paper_image(PAPER_ROLE_TEMPLATE, pic_id);
            }
        }
        if kind == PAPER_BLANK {
            conv.report.blank_papers += 1;
        } else {
            conv.report.picture_papers += 1;
        }
        page.paper = kind;
        page.nb.set_bytes(id.as_bytes());
        papers.push(kind);
        if store_write_page_in(work, pid, &page) != 0 {
            return Err(format!("page {} could not be written", i + 1));
        }
        if i == 0 {
            first = Some(page);
        }
    }
    let any_picture = papers.iter().any(|&p| p != PAPER_BLANK);
    if any_picture && (bgindex_save(&bgdir, &ix) != 0 || store_write_pages_list_in(&bgdir, &pids, &papers) != 0) {
        return Err("the template pictures' index could not be written".into());
    }
    bgindex_free(&mut ix);
    // named sections (nav.ini) and the links to its own pages (links.ini), in the core's forms (nav.rs)
    let sections = conv.sections();
    if !sections.is_empty() {
        let mut text = String::from("# Grimoire: page names\n");
        for (i, name) in &sections {
            text.push_str(&format!("name.{}={}\n", pids[*i], name));
        }
        write(&format!("{work}/nav.ini"), text.as_bytes())?;
    }
    let (page_links, weblinks) = conv.links();
    if !page_links.is_empty() {
        let mut links: Vec<(u32, u32, u32, Rect)> = Vec::new();
        let mut per_page = vec![0u32; n];
        for l in &page_links {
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
    if !weblinks.is_empty() {
        let mut wl = WebLinks::default();
        let mut per_page = vec![0u32; n];
        for w in &weblinks {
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
    Ok((Written { id: id.to_string(), name: nb.name.as_str().to_string(), dir: String::new() }, first))
}

/// The Library's card: page 1 drawn as the core draws it (on its picture, now that the notebook is in place).
fn thumb(page: &Page, id: &str, t: Target) {
    let mut c = Canvas::default();
    if canvas_init(&mut c, t.w / 3, t.h / 3) == 0 {
        page_render_thumb(&mut c, page, t.dpi);
        store_save_thumb(id, &c);
    }
    canvas_free(&mut c);
}
