//! Supernote `.note` notebooks as Grimoire notebooks.
//!
//! - `note`: the container (signature, footer, header, pages, layers, titles, keywords, links).
//! - `path`: a page's strokes (its TOTALPATH block).
//! - `rle`: the layers' bitmaps (RATTA_RLE), for a page's template and for checking the strokes made.
//! - `convert`: a read file into Grimoire pages, named sections and links, and the report of what was left out.
//! - `write`: the notebook folder, written with the core's own writers.
//! - `scan`: the way in on the tablet: `.note` files dropped into Grimoire's `import/` folder.
//! - `testnote`: a writer of small `.note` files, as this crate reads the format, for the tests.
//!
//! README.md has the format as read here and what is left out.

pub mod convert;
pub mod note;
pub mod path;
pub mod rle;
pub mod scan;
pub mod testnote;
pub mod write;

pub use convert::{convert, model_of, Converted, Report, Target};
pub use write::{write_notebook, Written};

use std::path::Path;

/// The name a notebook made of `path` gets: the file's name without `.note`.
pub fn name_of(path: &Path) -> String {
    let n = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match n.len().checked_sub(5) {
        Some(cut) if n.is_char_boundary(cut) && n[cut..].eq_ignore_ascii_case(".note") => n[..cut].to_string(),
        _ => n,
    }
}

/// Reads `data` (a `.note` file's bytes) and writes it into the data root as a new notebook named `name`, in
/// Library folder `folder`, with pages of `target`'s size (None: the file's own). The data root is the core's
/// store root, which the caller set (`grimoire::store::store_init`).
pub fn import_bytes(data: &[u8], name: &str, folder: &str, target: Option<Target>) -> Result<(Written, Report), String> {
    let file = note::parse(data).map_err(|e| e.0)?;
    let t = target.unwrap_or_else(|| Target::of(&model_of(&file)));
    let mut conv = convert(&file, t);
    let w = write_notebook(&mut conv, name, folder)?;
    Ok((w, conv.report))
}
