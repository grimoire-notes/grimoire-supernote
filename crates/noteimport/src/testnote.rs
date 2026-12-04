//! A writer of small `.note` files, as this crate reads the format (README.md), for the tests: the crate's own
//! and the CLI's round trip. It writes what the reader reads and fills the rest with the values one real file
//! holds; nothing else uses it.

use crate::path::{MANTA_DIGITIZER, NOMAD_DIGITIZER};

/// A stroke, its points in the file's page pixels.
#[derive(Clone, Debug)]
pub struct TStroke {
    pub pen: u32,
    pub colour: u32,
    pub size: u32,
    pub kind: String,
    pub points: Vec<(f32, f32)>,
    /// one a point (raw, 0 to 4095); empty: 1000 everywhere
    pub pressures: Vec<u16>,
    /// one a point; empty: (2300, 3000) everywhere
    pub tilts: Vec<(u16, u16)>,
    /// 0 on the page; -99 erased
    pub state: i32,
    /// an eraser's: the numbers of the strokes it took (a stroke's number is its place on the page, from 1)
    pub erased: Vec<u32>,
    /// the digitizer's range the record names, None for the model's
    pub range: Option<(u32, u32)>,
}

impl TStroke {
    pub fn new(pen: u32, size: u32, points: Vec<(f32, f32)>) -> TStroke {
        TStroke { pen, colour: 0, size, kind: "others".into(), points, pressures: Vec::new(), tilts: Vec::new(), state: 0, erased: Vec::new(), range: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TPage {
    pub style: String,
    /// the background layer's codes (w x h), None for no background layer
    pub background: Option<Vec<u8>>,
    /// a background that is a PNG (a template of the owner's own)
    pub background_png: Option<Vec<u8>>,
    /// the main layer's codes (w x h), None for a transparent layer
    pub main: Option<Vec<u8>>,
    pub strokes: Vec<TStroke>,
    pub id: String,
    pub orientation: String,
    /// on the note's shared template (TNote::template): its background layer names that one bitmap block, as a
    /// real file's pages on one template name its STYLE_ block
    pub on_template: bool,
    /// the strokes' block of an earlier page (by index) in place of its own: no file the tablet writes does this
    pub path_of: Option<usize>,
    /// a strokes' offset past the end of the file, as a damaged file has
    pub bad_path: bool,
    /// the strokes' value as written, in place of its offset (a damaged file's: `12x`)
    pub path_text: Option<String>,
    /// a LAYER1 offset past the end of the file
    pub bad_layer: bool,
    /// the page's LAYERINFO (the tablet's JSON with '#' for ':')
    pub layerinfo: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TLink {
    /// from 1
    pub page: u32,
    /// 0 a page, 1 a file, 4 a web address
    pub kind: u32,
    /// 0 going out, 1 coming in
    pub inout: u32,
    /// left, top, width, height in page pixels
    pub rect: (i32, i32, i32, i32),
    /// the page it goes to (PAGEID)
    pub page_id: String,
    /// the file it goes to (FILE_ID): the notebook's own for a link inside it
    pub file_id: String,
    pub url: String,
    /// LINKRECT as written, in place of `rect`'s
    pub rect_text: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TNote {
    /// "N5" the Manta; anything else a 1404 x 1872 model ("N6")
    pub equipment: String,
    pub version: u32,
    pub file_id: String,
    pub pages: Vec<TPage>,
    /// the page (from 1) of each title
    pub titles: Vec<u32>,
    /// (page from 1, text)
    pub keywords: Vec<(u32, String)>,
    pub links: Vec<TLink>,
    /// the template's codes (w x h) the pages `on_template` share, written once
    pub template: Option<Vec<u8>>,
    /// more footer entries, as written (a damaged file's: `<TITLE_00010000:999999999>`)
    pub extra_footer: String,
    /// the header's offset in the footer, None for the header written
    pub header_at: Option<u32>,
}

impl TNote {
    pub fn new(equipment: &str) -> TNote {
        TNote {
            equipment: equipment.into(),
            version: 20260016,
            file_id: "F20261201000000000000testfile0001".into(),
            pages: Vec::new(),
            titles: Vec::new(),
            keywords: Vec::new(),
            links: Vec::new(),
            template: None,
            extra_footer: String::new(),
            header_at: None,
        }
    }
    pub fn size(&self) -> (u32, u32) {
        if self.equipment == "N5" {
            (1920, 2560)
        } else {
            (1404, 1872)
        }
    }
    pub fn range(&self) -> (u32, u32) {
        if self.equipment == "N5" {
            MANTA_DIGITIZER
        } else {
            NOMAD_DIGITIZER
        }
    }
}

/// A page of transparent pixels with black rules `every` pixels apart, 2 thick, from y = `every`.
pub fn ruled(w: u32, h: u32, every: u32) -> Vec<u8> {
    let mut px = vec![crate::rle::CODE_TRANSPARENT; (w * h) as usize];
    let mut y = every;
    while y + 2 <= h {
        for yy in y..y + 2 {
            px[(yy * w) as usize..((yy + 1) * w) as usize].fill(0x61);
        }
        y += every;
    }
    px
}

/// The runs of `codes` (RATTA_RLE, as rle.rs reads it).
pub fn rle_encode(codes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < codes.len() {
        let c = codes[i];
        let mut n = 1;
        while i + n < codes.len() && codes[i + n] == c {
            n += 1;
        }
        i += n;
        let mut left = n;
        while left > 0 {
            let chunk = left.min(16384);
            if chunk <= 128 {
                out.extend_from_slice(&[c, (chunk - 1) as u8]);
            } else {
                // 1 + lo + (hi + 1) * 128, hi at most 126 (0xff is the special length)
                let lo = (chunk - 1) % 128;
                let hi = (chunk - 1) / 128 - 1;
                out.extend_from_slice(&[c, 0x80 | hi as u8, c, lo as u8]);
            }
            left -= chunk;
        }
    }
    out
}

struct Buf(Vec<u8>);

impl Buf {
    fn block(&mut self, b: &[u8]) -> u32 {
        let at = self.0.len() as u32;
        self.0.extend_from_slice(&(b.len() as u32).to_le_bytes());
        self.0.extend_from_slice(b);
        at
    }
}

fn u32s(out: &mut Vec<u8>, v: &[u32]) {
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

fn fixed(out: &mut Vec<u8>, s: &str, n: usize) {
    let mut b = s.as_bytes().to_vec();
    b.resize(n, 0);
    out.extend_from_slice(&b);
}

fn b64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// One stroke's record.
pub fn record(note: &TNote, s: &TStroke, number: u32) -> Vec<u8> {
    let (w, h) = note.size();
    let (ra, rb) = s.range.unwrap_or(note.range());
    let pts: Vec<(u32, u32)> =
        s.points.iter().map(|&(x, y)| (((y as f64) * ra as f64 / h as f64).round().max(0.0) as u32, (((w as f64) - x as f64) * rb as f64 / w as f64).round().max(0.0) as u32)).collect();
    let k = pts.len() as u32;
    let mut r = Vec::new();
    u32s(&mut r, &[s.pen, s.colour, s.size]);
    u32s(&mut r, &[10, 0, 32, 0xffff_ffff, 1, 0, 0, if s.pen == 3 { (-2i32) as u32 } else { 5000 }, 0]);
    fixed(&mut r, &s.kind, 52);
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(x, y) in &s.points {
        x0 = x0.min(x as i32);
        y0 = y0.min(y as i32);
        x1 = x1.max(x as i32);
        y1 = y1.max(y as i32);
    }
    for v in [x0, y0, ((x0 as i64 + x1 as i64) / 2) as i32, ((y0 as i64 + y1 as i64) / 2) as i32, x1, y1] {
        r.extend_from_slice(&v.to_le_bytes());
    }
    u32s(&mut r, &[26, ra, rb]);
    fixed(&mut r, "superNoteNote", 52);
    u32s(&mut r, &[1, 0, 0, 0, 0, 0]);
    u32s(&mut r, &[k]);
    for &(a, b) in &pts {
        u32s(&mut r, &[a, b]);
    }
    u32s(&mut r, &[k]);
    for j in 0..pts.len() {
        r.extend_from_slice(&s.pressures.get(j).copied().unwrap_or(1000).to_le_bytes());
    }
    u32s(&mut r, &[k]);
    for j in 0..pts.len() {
        let (a, b) = s.tilts.get(j).copied().unwrap_or((2300, 3000));
        r.extend_from_slice(&a.to_le_bytes());
        r.extend_from_slice(&b.to_le_bytes());
    }
    u32s(&mut r, &[k]);
    r.extend(std::iter::repeat_n(1u8, pts.len()));
    u32s(&mut r, &[0, 0, s.state as u32, if s.pen == 3 { 601 } else { 0 }, number]);
    u32s(&mut r, &[0, 0, 0, 0, 1, 1, 0, 0, 1, 1]);
    u32s(&mut r, &[s.erased.len() as u32]);
    u32s(&mut r, &s.erased);
    // no outline: two u32, a u16, no contours, no hierarchy, then the constants one file ends a record with
    u32s(&mut r, &[0, 0]);
    r.extend_from_slice(&[0, 0]);
    u32s(&mut r, &[0, 0]);
    r.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0xf0, 0x3f]);
    r.extend_from_slice(&[0u8; 8]);
    u32s(&mut r, &[w, 10, 0]);
    r.extend_from_slice(b"\x04\0\0\0none\x04\0\0\0none");
    u32s(&mut r, &[0, 3, 2, 0, 0, 0, 0, 0]);
    r
}

impl TNote {
    /// The file's bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let (w, h) = self.size();
        let mut b = Buf(Vec::new());
        b.0.extend_from_slice(b"note");
        b.0.extend_from_slice(format!("SN_FILE_VER_{:08}", self.version).as_bytes());
        let header = format!(
            "<MODULE_LABEL:none><FILE_TYPE:NOTE><APPLY_EQUIPMENT:{}><FINALOPERATION_PAGE:1><FINALOPERATION_LAYER:1><FILE_ID:{}><FILE_RECOGN_TYPE:0><PDFSTYLE:none><ANTIALIASING_CONVERT:2>",
            self.equipment, self.file_id
        );
        let haddr = b.block(header.as_bytes());
        let mut footer = String::new();
        let mut page_addrs = Vec::new();
        let mut path_addrs: Vec<u32> = Vec::new();
        let shared = self.template.as_ref().map(|codes| b.block(&rle_encode(codes)));
        if let Some(a) = shared {
            footer.push_str(&format!("<STYLE_style_test:{a}>"));
        }
        for p in &self.pages {
            let layer = |b: &mut Buf, name: &str, bitmap: u32| {
                b.block(
                    format!("<LAYERTYPE:NOTE><LAYERPROTOCOL:RATTA_RLE><LAYERNAME:{name}><LAYERPATH:0><LAYERBITMAP:{bitmap}><LAYERVECTORGRAPH:0><LAYERRECOGN:0>").as_bytes(),
                )
            };
            let bg = match (&p.background_png, &p.background) {
                _ if p.on_template && shared.is_some() => layer(&mut b, "BGLAYER", shared.unwrap_or(0)),
                (Some(png), _) => {
                    let bm = b.block(png);
                    layer(&mut b, "BGLAYER", bm)
                }
                (None, Some(codes)) => {
                    let bm = b.block(&rle_encode(codes));
                    layer(&mut b, "BGLAYER", bm)
                }
                (None, None) => 0,
            };
            let main_codes = p.main.clone().unwrap_or_else(|| vec![crate::rle::CODE_TRANSPARENT; (w * h) as usize]);
            let bm = b.block(&rle_encode(&main_codes));
            let main = layer(&mut b, "MAINLAYER", bm);
            let mut tp = Vec::new();
            u32s(&mut tp, &[p.strokes.len() as u32]);
            for (i, s) in p.strokes.iter().enumerate() {
                let r = record(self, s, i as u32 + 1);
                u32s(&mut tp, &[r.len() as u32]);
                tp.extend_from_slice(&r);
            }
            let tpa = match p.path_of {
                Some(k) => path_addrs[k],
                None => b.block(&tp),
            };
            path_addrs.push(tpa);
            let tpa = if p.bad_path { "999999999".to_string() } else { p.path_text.clone().unwrap_or_else(|| tpa.to_string()) };
            let layer1 = if p.bad_layer { 999_999_999 } else { 0 };
            let info = p.layerinfo.as_ref().map(|i| format!("<LAYERINFO:{i}>")).unwrap_or_default();
            let orientation = if p.orientation.is_empty() { "1000" } else { &p.orientation };
            let style = if p.style.is_empty() { "style_white" } else { &p.style };
            let pa = b.block(
                format!(
                    "<PAGESTYLE:{style}><PAGESTYLEMD5:0>{info}<LAYERSEQ:MAINLAYER,BGLAYER><MAINLAYER:{main}><LAYER1:{layer1}><LAYER2:0><LAYER3:0><BGLAYER:{bg}><TOTALPATH:{tpa}><THUMBNAILTYPE:0><RECOGNSTATUS:0><PAGEID:{}><ORIENTATION:{orientation}>",
                    p.id
                )
                .as_bytes(),
            );
            page_addrs.push(pa);
        }
        for (i, a) in page_addrs.iter().enumerate() {
            footer.push_str(&format!("<PAGE{}:{a}>", i + 1));
        }
        footer.push_str(&format!("<COVER_0:0><DIRTY:0><FILE_FEATURE:{}>", self.header_at.unwrap_or(haddr)));
        for (n, &page) in self.titles.iter().enumerate() {
            let a = b.block(format!("<TITLESEQNO:{n}><TITLELEVEL:1><TITLERECT:100,100,300,80><TITLERECTORI:100,100,300,80><TITLEBITMAP:0><TITLEPROTOCOL:RATTA_RLE>").as_bytes());
            footer.push_str(&format!("<TITLE_{page:04}{:08}:{a}>", n));
        }
        for (n, (page, text)) in self.keywords.iter().enumerate() {
            let site = b.block(text.as_bytes());
            let a = b.block(format!("<KEYWORDSEQNO:{n}><KEYWORDPAGE:{page}><KEYWORDRECT:100,100,200,50><KEYWORDRECTORI:100,100,200,50><KEYWORDSITE:{site}><KEYWORD:{text}>").as_bytes());
            footer.push_str(&format!("<KEYWORD_{page:04}{:08}:{a}>", n));
        }
        for (n, l) in self.links.iter().enumerate() {
            let (x, y, lw, lh) = l.rect;
            let rect = l.rect_text.clone().unwrap_or_else(|| format!("{x},{y},{lw},{lh}"));
            let file = if l.kind == 4 { b64(l.url.as_bytes()) } else { b64(b"/storage/emulated/0/Note/Other.note") };
            let a = b.block(
                format!(
                    "<LINKTYPE:{}><LINKINOUT:{}><LINKBITMAP:0><LINKSTYLE:0><LINKTIMESTAMP:20261201000000><LINKRECT:{rect}><LINKRECTORI:{x},{y},{lw},{lh}><LINKPROTOCAL:RATTA_RLE><LINKFILE:{file}><LINKFILEID:{}><PAGEID:{}>",
                    l.kind, l.inout, l.file_id, l.page_id
                )
                .as_bytes(),
            );
            let dir = if l.inout == 1 { 'I' } else { 'O' };
            footer.push_str(&format!("<LINK{dir}_{:04}{:08}:{a}>", l.page, n));
        }
        footer.push_str(&self.extra_footer);
        let faddr = b.block(footer.as_bytes());
        b.0.extend_from_slice(b"tail");
        b.0.extend_from_slice(&faddr.to_le_bytes());
        b.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_written_here_read_back() {
        let mut codes = ruled(300, 200, 37);
        codes[5] = 0x9d;
        let back = crate::rle::decode(&rle_encode(&codes), 300, 200, false).unwrap();
        assert_eq!(back, codes);
        let long = vec![0x62u8; 40_000];
        assert_eq!(crate::rle::decode(&rle_encode(&long), 200, 200, false).unwrap(), long);
        assert_eq!(b64(b"https://example.com/"), "aHR0cHM6Ly9leGFtcGxlLmNvbS8=");
    }
}
