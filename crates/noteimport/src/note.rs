//! The container: the file's signature, its footer and header, its pages and their layers, its titles,
//! keywords and links. Every block is a u32 length (little-endian) and that many bytes, named by its
//! offset from the file's start; the metadata blocks are runs of `<KEY:VALUE>` (README.md, The file).
//!
//! Nothing here allocates more than the file's own size, and every offset is checked against it.

use std::fmt;

/// A file bigger than this is not read (it is held in memory whole; the tablet's own notebooks are far
/// smaller).
pub const NOTE_MAX_BYTES: usize = 256 << 20;
/// A notebook has at most this many pages here, as a Grimoire notebook does (store.rs, STORE_MAX_PAGES).
pub const NOTE_MAX_PAGES: usize = 2000;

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
    /// value up to the first `>`, on one line. Anything else between pairs is passed over.
    pub fn parse(text: &[u8]) -> Meta {
        let mut out = Vec::new();
        let mut i = 0;
        while i < text.len() {
            if text[i] != b'<' {
                i += 1;
                continue;
            }
            let k0 = i + 1;
            let mut j = k0;
            while j < text.len() && !matches!(text[j], b':' | b'<' | b'>') {
                j += 1;
            }
            if j == k0 || j >= text.len() || text[j] != b':' {
                i += 1;
                continue;
            }
            let v0 = j + 1;
            let mut e = v0;
            while e < text.len() && text[e] != b'>' && text[e] != b'\n' {
                e += 1;
            }
            if e >= text.len() || text[e] != b'>' {
                i += 1;
                continue;
            }
            out.push((String::from_utf8_lossy(&text[k0..j]).into_owned(), String::from_utf8_lossy(&text[v0..e]).into_owned()));
            i = e + 1;
        }
        Meta(out)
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

fn meta_at(data: &[u8], addr: u64) -> Result<Meta, NoteError> {
    Ok(Meta::parse(block(data, addr)?))
}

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
    let footer = meta_at(data, faddr).map_err(|_| NoteError("its index (the footer) is not there: a file cut short?".into()))?;
    let Some(haddr) = footer.num("FILE_FEATURE") else {
        return err("its index names no header");
    };
    let header = meta_at(data, haddr)?;
    if header.get("FILE_TYPE").is_some_and(|t| t != "NOTE") {
        return err("not a notebook (its header says another kind of file)");
    }
    let mut numbered: Vec<(u32, u64)> = Vec::new();
    for (k, v) in &footer.0 {
        let Some(rest) = k.strip_prefix("PAGE") else { continue };
        let (Ok(num), Ok(addr)) = (rest.parse::<u32>(), v.trim().parse::<u64>()) else { continue };
        numbered.push((num, addr));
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
    for (num, addr) in numbered {
        let meta = meta_at(data, addr)?;
        let mut layers = Vec::new();
        for key in LAYER_KEYS {
            if let Some(a) = meta.num(key).filter(|&a| a != 0) {
                layers.push((key, meta_at(data, a)?));
            }
        }
        pages.push(PageBlock { number: num, meta, layers });
    }
    let mut titles = Vec::new();
    let mut keywords = Vec::new();
    let mut links = Vec::new();
    for (k, v) in &footer.0 {
        let Ok(addr) = v.trim().parse::<u64>() else { continue };
        if k.starts_with("TITLE_") {
            if let (Some(page), Ok(meta)) = (key_page(k), meta_at(data, addr)) {
                titles.push(TitleBlock { page, meta });
            }
        } else if k.starts_with("KEYWORD_") {
            if let Ok(meta) = meta_at(data, addr) {
                // (the text is the block at KEYWORDSITE: the block's own KEYWORD value may be cut at a '>')
                let text = meta
                    .num("KEYWORDSITE")
                    .and_then(|a| block(data, a).ok())
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .or_else(|| meta.get("KEYWORD").map(str::to_string))
                    .unwrap_or_default();
                let page = meta.num("KEYWORDPAGE").and_then(|p| u32::try_from(p).ok()).filter(|&p| p >= 1).unwrap_or(0);
                keywords.push(KeywordBlock { page, text, meta });
            }
        } else if k.starts_with("LINK") {
            if let (Some(page), Ok(meta)) = (key_page(k), meta_at(data, addr)) {
                links.push(LinkBlock { page, meta });
            }
        }
    }
    Ok(NoteFile { data, signature, version, header, footer, pages, titles, keywords, links })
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
