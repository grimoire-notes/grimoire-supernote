//! The container: the file's signature, its footer and header, its pages and their layers, its titles,
//! keywords and links. Every block is a u32 length (little-endian) and that many bytes, named by its
//! offset from the file's start; the metadata blocks are runs of `<KEY:VALUE>` (README.md, The file).
//!
//! The file is untrusted: every offset is checked against it, each metadata block is read once however many
//! entries name it, and the work and memory of a file are bounded by the limits below, whatever it holds.
//! Metadata parses in time linear in its length; the metadata read from one file is at most META_BYTES_MAX
//! bytes in META_PAIRS_MAX pairs (a block is never parsed past the pairs left); two pages never share or
//! overlap their strokes' block, so the strokes read are at most the file's own bytes.
//!
//! What refuses a file: no signature, a footer or a header that does not read, more than NOTE_MAX_PAGES pages,
//! the limits above, and pages whose blocks of strokes overlap. Anything else that does not read is left out and
//! counted: a page whose block does not read comes in blank, a layer that does not read is left out, and a title,
//! keyword or link whose block does not read is not read (NoteFile's counts, then the Report's).

use std::collections::HashMap;
use std::fmt;

/// A file bigger than this is not read (it is held in memory whole; the tablet's own notebooks are far
/// smaller).
pub const NOTE_MAX_BYTES: usize = 256 << 20;
/// A notebook has at most this many pages here, as a Grimoire notebook does (store.rs, STORE_MAX_PAGES).
pub const NOTE_MAX_PAGES: usize = 2000;

/// A metadata block longer than this is not read (the tablet's own are a few KiB; a footer naming 2000 pages
/// and thousands of titles and links stays under 1 MiB).
pub const META_BLOCK_MAX: usize = 4 << 20;
/// The metadata one file may make: bytes read, counted each time a block is used, and pairs kept. A notebook of
/// 2000 pages uses about a fifth of each.
pub const META_BYTES_MAX: usize = 32 << 20;
pub const META_PAIRS_MAX: usize = 400_000;
/// Titles, keywords and links read from one file, each (the rest are left out and counted).
pub const NOTE_MAX_MARKS: usize = 10_000;
/// The longest keyword text read (a section's name holds 95 bytes).
const KEYWORD_TEXT_MAX: usize = 1024;

/// The layers of a page, in the page block's own names, top to bottom in the tablet's default order.
pub const LAYER_KEYS: [&str; 5] = ["MAINLAYER", "LAYER1", "LAYER2", "LAYER3", "BGLAYER"];

/// Why a file is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteError(pub String);

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(why: impl Into<String>) -> Result<T, NoteError> {
    Err(NoteError(why.into()))
}

/// A metadata block's `<KEY:VALUE>` pairs, in the file's order (a key may come more than once).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta(pub Vec<(String, String)>);

impl Meta {
    /// The pairs of `text`: a `<`, a key of one or more characters other than `:`, `<` and `>`, a `:`, then the
    /// value up to the first `>`, all on one line. Anything else between pairs is passed over.
    pub fn parse(text: &[u8]) -> Meta {
        Meta::parse_capped(text, usize::MAX).unwrap_or_default()
    }

    /// `parse`, stopping as soon as the block holds more than `cap` pairs (None then).
    pub fn parse_capped(text: &[u8], cap: usize) -> Option<Meta> {
        let mut out = Vec::new();
        let mut i = 0;
        // Linear: a scan that fails moves `i` to where it stopped. No pair can start between the two: neither a key
        // nor a value crosses a line, a key ends at ':', '<' or '>' and a value at '>', so a pair starting at a
        // later '<' meets the same end that the failed scan met.
        while i < text.len() {
            if text[i] != b'<' {
                i += 1;
                continue;
            }
            let k0 = i + 1;
            let mut j = k0;
            while j < text.len() && !matches!(text[j], b':' | b'<' | b'>' | b'\n') {
                j += 1;
            }
            if j == k0 || j >= text.len() || text[j] != b':' {
                i = j.max(k0);
                continue;
            }
            let v0 = j + 1;
            let mut e = v0;
            while e < text.len() && text[e] != b'>' && text[e] != b'\n' {
                e += 1;
            }
            if e >= text.len() || text[e] != b'>' {
                i = e;
                continue;
            }
            if out.len() >= cap {
                return None;
            }
            out.push((String::from_utf8_lossy(&text[k0..j]).into_owned(), String::from_utf8_lossy(&text[v0..e]).into_owned()));
            i = e + 1;
        }
        Some(Meta(out))
    }
    /// The first value of `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    /// The first value of `key` as a number.
    pub fn num(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(|v| v.trim().parse().ok())
    }
}

/// One page: its block, and the blocks of the layers it names.
#[derive(Clone, Debug, Default)]
pub struct PageBlock {
    /// the number in its footer key (`PAGE<n>`), from 1
    pub number: u32,
    pub meta: Meta,
    /// (one of LAYER_KEYS, the layer's block) for each layer the page names at a non-zero offset
    pub layers: Vec<(&'static str, Meta)>,
    /// its own block does not read: it comes in blank (counted in NoteFile::pages_unreadable)
    pub unreadable: bool,
}

impl PageBlock {
    pub fn layer(&self, key: &str) -> Option<&Meta> {
        self.layers.iter().find(|(k, _)| *k == key).map(|(_, m)| m)
    }
}

/// A title the page holds: a part of its handwriting the tablet keeps as a heading (a picture of it, no text).
#[derive(Clone, Debug, Default)]
pub struct TitleBlock {
    /// from 1
    pub page: u32,
    pub meta: Meta,
}

/// A keyword: text the tablet keeps for a part of a page.
#[derive(Clone, Debug, Default)]
pub struct KeywordBlock {
    /// from 1
    pub page: u32,
    pub text: String,
    pub meta: Meta,
}

/// A link drawn on a page.
#[derive(Clone, Debug, Default)]
pub struct LinkBlock {
    /// from 1
    pub page: u32,
    pub meta: Meta,
}

/// A `.note` file, read as far as the container goes: the strokes, bitmaps and texts are read from the blocks
/// these name (path.rs, rle.rs).
#[derive(Clone, Debug)]
pub struct NoteFile<'a> {
    pub data: &'a [u8],
    /// `SN_FILE_VER_` and eight digits
    pub signature: String,
    /// the signature's eight digits as a number (20230015 and later keep gray levels: rle.rs)
    pub version: u32,
    pub header: Meta,
    pub footer: Meta,
    /// in the order of their numbers
    pub pages: Vec<PageBlock>,
    pub titles: Vec<TitleBlock>,
    pub keywords: Vec<KeywordBlock>,
    pub links: Vec<LinkBlock>,
    /// titles, keywords and links past NOTE_MAX_MARKS each: not read
    pub marks_left_out: usize,
    /// titles, keywords and links whose entry does not read (a value that is no offset, a key that names no page,
    /// a block that does not read): left out
    pub marks_unreadable: usize,
    /// pages whose block does not read: brought in blank
    pub pages_unreadable: usize,
    /// layers whose block does not read: left out
    pub layers_unreadable: usize,
}

/// The block at `addr`: its length (u32) and that many bytes, all inside `data`.
pub fn block(data: &[u8], addr: u64) -> Result<&[u8], NoteError> {
    let a = usize::try_from(addr).map_err(|_| NoteError("a block past the end of the file".into()))?;
    if a < 4 || a.checked_add(4).is_none_or(|e| e > data.len()) {
        return err("a block past the end of the file");
    }
    let n = u32::from_le_bytes([data[a], data[a + 1], data[a + 2], data[a + 3]]) as usize;
    let end = a + 4 + n;
    if end > data.len() {
        return err("a block that runs past the end of the file");
    }
    Ok(&data[a + 4..end])
}

/// The metadata blocks of one file: each read once, and all of them within the file's budget.
struct Metas<'a> {
    data: &'a [u8],
    seen: HashMap<u64, Meta>,
    bytes: usize,
    pairs: usize,
}

impl<'a> Metas<'a> {
    fn new(data: &'a [u8]) -> Self {
        Metas { data, seen: HashMap::new(), bytes: 0, pairs: 0 }
    }
    /// The block at `addr` as metadata: parsed the first time, the same pairs again after; either way counted.
    /// Ok(None) for a block that does not read (an offset past the file, or 0): the entry that names it is left
    /// out. Err only past the limits, which refuse the file: a block over META_BLOCK_MAX, or the file's metadata
    /// past META_BYTES_MAX or META_PAIRS_MAX (a block is never parsed past the pairs left).
    fn at(&mut self, addr: u64) -> Result<Option<Meta>, NoteError> {
        let Ok(b) = block(self.data, addr) else { return Ok(None) };
        if b.len() > META_BLOCK_MAX {
            return err("a metadata block bigger than 4 MB");
        }
        self.bytes += b.len();
        if self.bytes > META_BYTES_MAX {
            return err(BUDGET);
        }
        let left = META_PAIRS_MAX.saturating_sub(self.pairs);
        let m = match self.seen.get(&addr) {
            Some(m) if m.0.len() <= left => m.clone(),
            Some(_) => return err(BUDGET),
            None => {
                let m = Meta::parse_capped(b, left).ok_or_else(|| NoteError(BUDGET.into()))?;
                self.seen.insert(addr, m.clone());
                m
            }
        };
        self.pairs += m.0.len();
        Ok(Some(m))
    }
}

const BUDGET: &str = "more metadata than a notebook holds (its blocks named again and again?)";

/// The page number in a footer key such as `TITLE_00030123...` or `LINKO_0002...`: the four digits after the
/// key's first six characters, from 1.
fn key_page(key: &str) -> Option<u32> {
    let d = key.get(6..10)?;
    d.bytes().all(|b| b.is_ascii_digit()).then(|| d.parse().ok()).flatten().filter(|&n| n >= 1)
}

/// Reads the container of `data`.
pub fn parse(data: &[u8]) -> Result<NoteFile<'_>, NoteError> {
    if data.len() > NOTE_MAX_BYTES {
        return err("the file is bigger than 256 MB");
    }
    if data.len() < 32 {
        return err("the file is too short to be a notebook");
    }
    if data.starts_with(b"SN_FILE_ASA_") {
        return err("a notebook of the first Supernote models' format, which this import does not read");
    }
    match &data[0..4] {
        b"note" => {}
        b"mark" => return err("a document's annotations (a .mark file), not a notebook"),
        _ => return err("not a Supernote notebook (no signature)"),
    }
    if &data[4..16] != b"SN_FILE_VER_" || !data[16..24].iter().all(u8::is_ascii_digit) {
        return err("not a Supernote notebook (no signature)");
    }
    let signature = String::from_utf8_lossy(&data[4..24]).into_owned();
    let version: u32 = signature[12..].parse().unwrap_or(0);
    let n = data.len();
    let faddr = u32::from_le_bytes([data[n - 4], data[n - 3], data[n - 2], data[n - 1]]) as u64;
    let mut metas = Metas::new(data);
    let Some(footer) = metas.at(faddr)? else {
        return err("its index (the footer) is not there: a file cut short?");
    };
    let Some(haddr) = footer.num("FILE_FEATURE") else {
        return err("its index names no header");
    };
    let Some(header) = metas.at(haddr)? else {
        return err("its header does not read");
    };
    if header.get("FILE_TYPE").is_some_and(|t| t != "NOTE") {
        return err("not a notebook (its header says another kind of file)");
    }
    let mut numbered: Vec<(u32, u64)> = Vec::new();
    for (k, v) in &footer.0 {
        let Some(rest) = k.strip_prefix("PAGE") else { continue };
        let Ok(num) = rest.parse::<u32>() else { continue };
        // (a value that is no offset reads as none: the page comes in blank, counted, and the pages after it keep
        // their places, which titles, keywords and links name)
        numbered.push((num, v.trim().parse::<u64>().unwrap_or(0)));
    }
    numbered.sort_by_key(|&(num, _)| num);
    numbered.dedup_by_key(|p| p.0);
    if numbered.is_empty() {
        return err("it holds no pages");
    }
    if numbered.len() > NOTE_MAX_PAGES {
        return err("it holds more than 2000 pages");
    }
    let mut pages = Vec::with_capacity(numbered.len());
    let (mut pages_unreadable, mut layers_unreadable) = (0, 0);
    for (num, addr) in numbered {
        // (a page whose block does not read comes in blank, counted; a layer that does not read is left out)
        let Some(meta) = metas.at(addr)? else {
            pages_unreadable += 1;
            pages.push(PageBlock { number: num, unreadable: true, ..Default::default() });
            continue;
        };
        let mut layers = Vec::new();
        for key in LAYER_KEYS {
            // (0 names no layer; a value that is no number names one that does not read)
            let Some(v) = meta.get(key).map(str::trim).filter(|v| *v != "0") else { continue };
            match metas.at(v.parse::<u64>().unwrap_or(0))? {
                Some(l) => layers.push((key, l)),
                None => layers_unreadable += 1,
            }
        }
        pages.push(PageBlock { number: num, meta, layers, unreadable: false });
    }
    // Each page's strokes are its own: two pages naming one block, or blocks that overlap, are no notebook the
    // tablet wrote, and would make the strokes read more than the file holds.
    let mut paths: Vec<(usize, usize)> = Vec::new();
    for p in &pages {
        // (a block that does not read is none: that page comes in without strokes, counted where it is converted)
        if let Some(b) = p.meta.num("TOTALPATH").filter(|&a| a != 0).and_then(|a| block(data, a).ok()) {
            let start = b.as_ptr() as usize - data.as_ptr() as usize;
            paths.push((start - 4, start + b.len()));
        }
    }
    paths.sort_unstable();
    if paths.windows(2).any(|w| w[1].0 < w[0].1) {
        return err("two pages name one block of strokes");
    }
    let mut titles = Vec::new();
    let mut keywords = Vec::new();
    let mut links = Vec::new();
    let (mut marks_left_out, mut marks_unreadable) = (0, 0);
    for (k, v) in &footer.0 {
        let kind = if k.starts_with("TITLE_") {
            0
        } else if k.starts_with("KEYWORD_") {
            1
        } else if k.starts_with("LINK") {
            2
        } else {
            continue;
        };
        let Ok(addr) = v.trim().parse::<u64>() else {
            marks_unreadable += 1;
            continue;
        };
        if [titles.len(), keywords.len(), links.len()][kind] >= NOTE_MAX_MARKS {
            marks_left_out += 1;
            continue;
        }
        // (a mark whose key names no page, or whose block does not read, is left out and counted; a key that
        // names no page is not read further)
        let page = key_page(k);
        if kind != 1 && page.is_none() {
            marks_unreadable += 1;
            continue;
        }
        match kind {
            0 => match metas.at(addr)? {
                Some(meta) => titles.push(TitleBlock { page: page.unwrap_or(0), meta }),
                None => marks_unreadable += 1,
            },
            1 => {
                let Some(meta) = metas.at(addr)? else {
                    marks_unreadable += 1;
                    continue;
                };
                // (the text is the block at KEYWORDSITE: the block's own KEYWORD value may be cut at a '>')
                let text = meta
                    .num("KEYWORDSITE")
                    .and_then(|a| block(data, a).ok())
                    .map(|b| String::from_utf8_lossy(&b[..b.len().min(KEYWORD_TEXT_MAX)]).into_owned())
                    .or_else(|| meta.get("KEYWORD").map(|t| t.chars().take(KEYWORD_TEXT_MAX).collect()))
                    .unwrap_or_default();
                let page = meta.num("KEYWORDPAGE").and_then(|p| u32::try_from(p).ok()).filter(|&p| p >= 1).unwrap_or(0);
                keywords.push(KeywordBlock { page, text, meta });
            }
            _ => match metas.at(addr)? {
                Some(meta) => links.push(LinkBlock { page: page.unwrap_or(0), meta }),
                None => marks_unreadable += 1,
            },
        }
    }
    Ok(NoteFile { data, signature, version, header, footer, pages, titles, keywords, links, marks_left_out, marks_unreadable, pages_unreadable, layers_unreadable })
}

impl<'a> NoteFile<'a> {
    /// The block a metadata value names, if any.
    pub fn block_named(&self, meta: &Meta, key: &str) -> Option<&'a [u8]> {
        meta.num(key).filter(|&a| a != 0).and_then(|a| block(self.data, a).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_pairs_are_read_as_the_file_has_them() {
        let m = Meta::parse(b"<A:1><B:x:y><C:><junk<D:2>\n<E:3\n><F:{\"k\"#1}>");
        assert_eq!(m.get("A"), Some("1"));
        assert_eq!(m.get("B"), Some("x:y"));
        assert_eq!(m.get("C"), Some(""));
        assert_eq!(m.get("D"), Some("2"));
        assert_eq!(m.get("E"), None, "a value never crosses a line");
        assert_eq!(m.get("F"), Some("{\"k\"#1}"));
        assert_eq!(m.num("A"), Some(1));
    }

    #[test]
    fn a_block_never_reads_past_the_file() {
        let mut d = vec![0u8; 16];
        d[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(block(&d, 4).unwrap().len(), 4);
        d[4..8].copy_from_slice(&100u32.to_le_bytes());
        assert!(block(&d, 4).is_err());
        assert!(block(&d, 14).is_err());
        assert!(block(&d, u64::MAX).is_err());
    }

    #[test]
    fn page_numbers_in_footer_keys() {
        assert_eq!(key_page("TITLE_00030123"), Some(3));
        assert_eq!(key_page("LINKO_0012abcd"), Some(12));
        assert_eq!(key_page("TITLE_0000"), None);
        assert_eq!(key_page("TITLE_"), None);
    }

    #[test]
    fn other_files_are_told_apart() {
        assert!(parse(b"SN_FILE_ASA_20190529 and more bytes than that").unwrap_err().0.contains("first Supernote"));
        assert!(parse(b"markSN_FILE_VER_20230015 and more bytes").unwrap_err().0.contains(".mark"));
        assert!(parse(&[0u8; 64]).unwrap_err().0.contains("no signature"));
        assert!(parse(b"noteSN_FILE_VER_20230015\0\0\0\0\0\0\0\0\0\0\0\0").unwrap_err().0.contains("footer"));
    }
}
