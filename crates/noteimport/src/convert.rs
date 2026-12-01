//! A read `.note` into Grimoire pages: every stroke on the page as a Grimoire stroke (its points in the
//! notebook's page pixels, its pressure through the tablet's pressure fit, its lean, the closest tool and
//! width), erased strokes left out, the page's template as a picture paper (or Blank), titles and keywords
//! as named sections, links to its own pages and web links. Everything left out is counted in the Report.

use crate::note::{NoteFile, PageBlock};
use crate::path::*;
use crate::rle;
use grimoire::picwork::{PicOut, PicPool};
use grimoire::prelude::*;
use grimoire_platform::pressure_fit;
use std::collections::{BTreeMap, HashSet};
use std::fmt;

/// The tablet a file was written on: its page in pixels and its digitizer's range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub range: (u32, u32),
}

/// The Manta (A5 X2, `APPLY_EQUIPMENT` N5): 1920 x 2560. Every other X-series model's page is 1404 x 1872
/// (the Nomad's, A6 X2).
pub fn model_of(file: &NoteFile) -> Model {
    let eq = file.header.get("APPLY_EQUIPMENT").unwrap_or("").to_string();
    if eq == "N5" {
        Model { name: "Manta (N5)".into(), w: 1920, h: 2560, range: MANTA_DIGITIZER }
    } else {
        let code = if eq.is_empty() { "no model named".to_string() } else { eq };
        Model { name: format!("a 1404 x 1872 model such as the Nomad ({code})"), w: 1404, h: 1872, range: NOMAD_DIGITIZER }
    }
}

/// The notebook made: its page size and the dpi its widths are in (the core's: 300 on every device it runs on).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub w: i32,
    pub h: i32,
    pub dpi: f32,
}

impl Target {
    /// The file's own page size.
    pub fn of(model: &Model) -> Target {
        Target { w: model.w as i32, h: model.h as i32, dpi: 300.0 }
    }
}

/// The file's page placed on the notebook's: scaled by `s` (its aspect kept) and centred.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub fw: f64,
    pub fh: f64,
    pub s: f64,
    pub ox: f64,
    pub oy: f64,
}

impl Fit {
    pub fn new(model: &Model, t: &Target) -> Fit {
        let (fw, fh) = (model.w as f64, model.h as f64);
        let s = (t.w as f64 / fw).min(t.h as f64 / fh);
        Fit { fw, fh, s, ox: (t.w as f64 - fw * s) / 2.0, oy: (t.h as f64 - fh * s) / 2.0 }
    }
    /// A point in the digitizer's units (along the height, along the width from the right edge) on the
    /// notebook's page. `range` is the record's; one that is no range takes the model's.
    pub fn point(&self, range: (u32, u32), fallback: (u32, u32), a: u32, b: u32) -> (f32, f32) {
        let (ra, rb) = if range.0 >= 1000 && range.1 >= 1000 { range } else { fallback };
        let y = a as f64 * self.fh / ra as f64;
        let x = self.fw - b as f64 * self.fw / rb as f64;
        ((self.ox + x * self.s) as f32, (self.oy + y * self.s) as f32)
    }
    /// A rectangle in the file's page pixels on the notebook's page.
    pub fn rect(&self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        let x0 = (self.ox + x * self.s).round() as i32;
        let y0 = (self.oy + y * self.s).round() as i32;
        let x1 = (self.ox + (x + w) * self.s).round() as i32;
        let y1 = (self.oy + (y + h) * self.s).round() as i32;
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
}

/// A stroke's ink: the file's colour codes (README.md, Colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Black,
    DarkGray,
    LightGray,
    White,
}

pub fn ink_of(colour: u32) -> Option<Ink> {
    match colour {
        0 => Some(Ink::Black),
        1 | 0x9d => Some(Ink::DarkGray),
        2 | 0xc9 => Some(Ink::LightGray),
        3 | 0xfe => Some(Ink::White),
        _ => None,
    }
}

impl Ink {
    /// How dark the ink is, 0 to 1: the share of black in the tablet's gray.
    pub fn darkness(self) -> f32 {
        match self {
            Ink::Black => 1.0,
            Ink::DarkGray => 1.0 - 0x9d as f32 / 255.0,
            Ink::LightGray => 1.0 - 0xc9 as f32 / 255.0,
            Ink::White => 0.0,
        }
    }
}

/// The Ink pen's widths for the ink pen at size 600, as a share of the Ink pen's own (0.15 to 0.55 mm): with
/// 1.175 the core draws the sample's strokes as wide as its own main layer has them, at every pressure (the
/// median width across a stroke the same to the pixel at sizes 600 and 900, every pressure tenth within 0.5 px).
/// Other sizes in proportion.
pub const INK_PEN_WIDTH: f32 = 1.175;

/// How much wider than its size (in pixels) a pen of one width is drawn: the tablet's lines are about this much
/// wider than the outlines it stores for them, the difference the Ink pen's strokes show between the two
/// (README.md, Pens). Estimated from the stored outlines of needle point strokes; no bitmap has shown one yet.
pub const LINE_EDGE: f64 = 0.7;

/// The Grimoire tool and settings for a pen of the file, its size and colour: `scale` is the file's page on
/// the notebook's, `dpi` the notebook's.
pub fn tool_for(pen: u32, size: u32, ink: Ink, scale: f64, dpi: f32) -> (ToolKind, ToolParams) {
    // the pen's size in the file is hundredths of a pixel of its page (README.md, Pens); a line of one width is
    // drawn LINE_EDGE wider, as the tablet's own are
    let mm = |px: f64| ((px * scale) as f32 * 25.4 / dpi).clamp(0.10, 12.0);
    let width = size as f64 / 100.0 + LINE_EDGE;
    let (t, mut p) = match pen {
        // pressure-led ink: Grimoire's Ink pen, its widths by INK_PEN_WIDTH
        PEN_INK | PEN_PRESSURE_OLD => {
            let mut p = ToolParams::default();
            tool_params_default(TOOL_INK_PEN, &mut p);
            let f = size as f32 / 600.0 * INK_PEN_WIDTH * scale as f32;
            p.size_min_mm = (p.size_min_mm * f).clamp(0.10, 12.0);
            p.size_max_mm = (p.size_max_mm * f).clamp(0.10, 12.0);
            (TOOL_INK_PEN, p)
        }
        // a broad, directional marker under the writing: the highlighter
        PEN_MARKER => {
            let mut p = ToolParams::default();
            tool_params_default(TOOL_HIGHLIGHTER, &mut p);
            p.size_min_mm = mm(width);
            p.size_max_mm = p.size_min_mm;
            (TOOL_HIGHLIGHTER, p)
        }
        // thick and thin by the stroke's direction: the fountain pen's italic nib
        PEN_CALLIGRAPHY | PEN_CALLIGRAPHY_OLD => {
            let mut p = ToolParams::default();
            tool_params_default(TOOL_FOUNTAIN, &mut p);
            p.size_max_mm = mm(width);
            p.size_min_mm = (p.size_max_mm * 0.25).clamp(0.10, 12.0);
            (TOOL_FOUNTAIN, p)
        }
        // the needle point pen, and any pen this import does not know: one width, the fineliner
        _ => {
            let mut p = ToolParams::default();
            tool_params_default(TOOL_FINELINER, &mut p);
            p.size_min_mm = mm(width);
            p.size_max_mm = p.size_min_mm;
            (TOOL_FINELINER, p)
        }
    };
    if ink != Ink::White && ink != Ink::Black {
        p.opacity_min = ink.darkness();
        p.opacity_max = ink.darkness();
    } else if t == TOOL_HIGHLIGHTER && ink == Ink::Black {
        p.opacity_min = 1.0;
        p.opacity_max = 1.0;
    }
    (t, p)
}

/// The width of a Supernote eraser of `size` (README.md, Erasing: not measured yet), as a precise eraser's.
pub fn eraser_params(size: u32, scale: f64, dpi: f32) -> ToolParams {
    let mut p = ToolParams::default();
    tool_params_default(TOOL_ERASER, &mut p);
    let mm = ((size as f64 / 100.0 * scale) as f32 * 25.4 / dpi).clamp(0.10, 12.0);
    p.size_min_mm = mm;
    p.size_max_mm = mm;
    p
}

/// A page of the notebook to be.
pub struct ConvertedPage {
    pub page: Box<Page>,
    /// the paper picture the page is to be on (made into the notebook's bg/ by the writer), or None for the
    /// page's own paper
    pub picture: Option<BgPicture>,
    /// the file's id of the page (`PAGEID`), which its links name
    pub file_id: String,
}

/// A link to a page of the same notebook: on page `from` (an index), to page `to`, tapped in `area`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLink {
    pub from: usize,
    pub to: usize,
    pub area: Rect,
}

/// A web link: on page `page`, tapped in `area`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebLinkOut {
    pub page: usize,
    pub area: Rect,
    pub address: String,
}

/// What the import made, and what it left out.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub model: String,
    pub signature: String,
    pub pages: usize,
    pub page_size: (i32, i32),
    /// strokes made, by Grimoire's tool name
    pub strokes: BTreeMap<&'static str, usize>,
    pub points: usize,
    /// strokes made, by the file's pen type and colour code
    pub pens: BTreeMap<(u32, u32), usize>,
    /// strokes the file keeps erased or deleted (state not 0): left out
    pub erased: usize,
    pub lasso_records: usize,
    pub eraser_records: usize,
    /// erasers over strokes still on the page: made erase strokes
    pub erase_strokes: usize,
    pub white_ink: usize,
    pub unreadable_records: usize,
    pub unreadable_pages: usize,
    /// pens drawn as the fineliner because this import does not know them: pen type, strokes
    pub unknown_pens: BTreeMap<u32, usize>,
    /// colour codes drawn as black because this import does not know them
    pub unknown_colours: BTreeMap<u32, usize>,
    /// points whose flag is not 1 (kept: every stroke seen has 1 everywhere)
    pub odd_flags: usize,
    pub blank_papers: usize,
    pub picture_papers: usize,
    /// why a page's template was not made into its paper, and how often
    pub templates_left_out: BTreeMap<String, usize>,
    pub horizontal_pages: usize,
    pub sections: usize,
    /// titles on a page that is named already (one name a page)
    pub titles_unnamed: usize,
    pub keywords: usize,
    pub links: usize,
    pub weblinks: usize,
    pub links_left_out: BTreeMap<&'static str, usize>,
    /// layers other than the main one and the background that hold a bitmap (their strokes are drawn as the
    /// main layer's: README.md, Layers)
    pub other_layers: usize,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "file: {}, {}", self.model, self.signature)?;
        writeln!(f, "pages: {} at {}x{}", self.pages, self.page_size.0, self.page_size.1)?;
        let tools: Vec<String> = self.strokes.iter().map(|(t, n)| format!("{n} {t}")).collect();
        writeln!(f, "strokes: {} ({}), {} points", self.strokes.values().sum::<usize>(), if tools.is_empty() { "none".into() } else { tools.join(", ") }, self.points)?;
        let pens: Vec<String> = self.pens.iter().map(|((p, c), n)| format!("pen {p} colour {c}: {n}")).collect();
        if !pens.is_empty() {
            writeln!(f, "pens: {}", pens.join(", "))?;
        }
        writeln!(f, "left out: {} erased or deleted strokes, {} lasso records, {} eraser records ({} made erase strokes over strokes still on the page)", self.erased, self.lasso_records, self.eraser_records, self.erase_strokes)?;
        if self.white_ink > 0 {
            writeln!(f, "white ink: {} strokes, as erase strokes in their pen's texture", self.white_ink)?;
        }
        if self.unreadable_records + self.unreadable_pages > 0 {
            writeln!(f, "unreadable: {} stroke records, {} pages' strokes", self.unreadable_records, self.unreadable_pages)?;
        }
        for (p, n) in &self.unknown_pens {
            writeln!(f, "pen type {p} is not known here: {n} strokes drawn as the fineliner")?;
        }
        for (c, n) in &self.unknown_colours {
            writeln!(f, "colour {c} is not known here: {n} strokes drawn black")?;
        }
        if self.odd_flags > 0 {
            writeln!(f, "points flagged other than 1: {} (kept)", self.odd_flags)?;
        }
        writeln!(f, "papers: {} pictures of the page's template, {} Blank", self.picture_papers, self.blank_papers)?;
        for (why, n) in &self.templates_left_out {
            writeln!(f, "template left out ({n} pages): {why}")?;
        }
        if self.horizontal_pages > 0 {
            writeln!(f, "horizontal pages: {} (strokes as written, the template left out)", self.horizontal_pages)?;
        }
        if self.other_layers > 0 {
            writeln!(f, "pages with layers past the main one: {} (their strokes are drawn with the main layer's)", self.other_layers)?;
        }
        writeln!(f, "named sections: {} (from titles and {} keywords; {} more titles on pages named already)", self.sections, self.keywords, self.titles_unnamed)?;
        writeln!(f, "links: {} to its own pages, {} web links", self.links, self.weblinks)?;
        for (why, n) in &self.links_left_out {
            writeln!(f, "links left out: {n} {why}")?;
        }
        Ok(())
    }
}

/// The notebook to be: its pages, names and links.
pub struct Converted {
    pub target: Target,
    pub pages: Vec<ConvertedPage>,
    /// (page index, name)
    pub sections: Vec<(usize, String)>,
    pub links: Vec<PageLink>,
    pub weblinks: Vec<WebLinkOut>,
    pub report: Report,
}

/// The seeds: ink strokes get 0x534E0000 ^ their record's index on the page; links 0x4C4E0001 and up, which no
/// ink stroke has.
pub const INK_SEED: u32 = 0x534E_0000;
pub const LINK_SEED: u32 = 0x4C4E_0001;

/// Whether the page is turned sideways (ORIENTATION 1090 or 1270).
pub fn horizontal(pb: &PageBlock) -> bool {
    matches!(pb.meta.get("ORIENTATION"), Some("1090") | Some("1270"))
}

/// Whether LAYERINFO says the background layer is hidden.
fn background_hidden(pb: &PageBlock) -> bool {
    let Some(info) = pb.meta.get("LAYERINFO") else { return false };
    info.split('}').any(|o| o.contains("\"isBackgroundLayer\"#true") && o.contains("\"isVisible\"#false"))
}

/// The page's template as a paper: Blank, or a picture of the notebook's page size.
fn paper_of(file: &NoteFile, pb: &PageBlock, model: &Model, t: &Target, pool: &mut PicPool, r: &mut Report) -> Option<BgPicture> {
    let style = pb.meta.get("PAGESTYLE").unwrap_or("");
    let mut left_out = |why: &str| {
        *r.templates_left_out.entry(why.to_string()).or_default() += 1;
        None
    };
    if horizontal(pb) {
        return None;
    }
    if style.starts_with("style_white") {
        return None;
    }
    let Some(bg) = pb.layer("BGLAYER") else {
        return left_out("the page has no background layer");
    };
    if background_hidden(pb) {
        return None;
    }
    let Some(bitmap) = file.block_named(bg, "LAYERBITMAP") else {
        return left_out("its background layer holds no picture");
    };
    if style.starts_with("user_") || bitmap.starts_with(b"\x89PNG\r\n\x1a\n") {
        // a template of the owner's own: a PNG, read by the core's picture reader (its sandboxed worker where
        // the device has one) and fitted to the page as a template is
        return match pool.decode(bitmap, false, t.w, t.h) {
            PicOut::Pic { fit, .. } => Some(fit),
            PicOut::Bad(why) | PicOut::Retry(why) | PicOut::Dead(why) | PicOut::NoWorker(why) => left_out(why),
            PicOut::Info { .. } => left_out("its picture did not read"),
        };
    }
    if bg.get("LAYERPROTOCOL").is_some_and(|p| p != "RATTA_RLE") {
        return left_out("its background is in a form this import does not read");
    }
    let (fw, fh) = (model.w as usize, model.h as usize);
    let Some(codes) = rle::decode(bitmap, fw, fh, false) else {
        return left_out("its background's bitmap does not read");
    };
    let gray = rle::to_gray(&codes, file.version >= 20230015);
    if gray.iter().all(|&g| g >= 250) {
        return None;
    }
    let src = BgPicture { px: gray, w: fw as i32, h: fh as i32, ch: 1 };
    if src.w == t.w && src.h == t.h {
        return Some(src);
    }
    let mut out = BgPicture::default();
    if bgimage_normalize(&src, t.w, t.h, &mut out) != 0 {
        return left_out("its picture could not be fitted to the page (no memory)");
    }
    Some(out)
}

fn clean_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for c in t.chars() {
        if out.len() + c.len_utf8() > 95 {
            break;
        }
        out.push(c);
    }
    out
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn rect_of(text: &str) -> Option<(f64, f64, f64, f64)> {
    let v: Vec<f64> = text.split(',').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().ok()?;
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| (v[0], v[1], v[2], v[3]))
}

/// The area clamped to the page, as links.ini and weblinks.ini take one; None when nothing is left.
fn area_on(r: Rect, t: &Target) -> Option<Rect> {
    let (x0, y0) = (r.x.clamp(0, t.w), r.y.clamp(0, t.h));
    let (x1, y1) = ((r.x + r.w).clamp(0, t.w), (r.y + r.h).clamp(0, t.h));
    (x1 > x0 && y1 > y0 && x1 <= 6000 && y1 <= 6000).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

/// The notebook made of `file` at the notebook page `t`.
pub fn convert(file: &NoteFile, t: Target) -> Converted {
    let model = model_of(file);
    let fit = Fit::new(&model, &t);
    let mut r = Report { model: model.name.clone(), signature: file.signature.clone(), pages: file.pages.len(), page_size: (t.w, t.h), ..Default::default() };
    let mut pool = PicPool::new();
    let mut pages = Vec::with_capacity(file.pages.len());
    for pb in &file.pages {
        let mut page = page_new(t.w, t.h, PAPER_BLANK);
        if horizontal(pb) {
            r.horizontal_pages += 1;
        }
        if ["LAYER1", "LAYER2", "LAYER3"].iter().any(|k| pb.layer(k).is_some_and(|l| l.num("LAYERBITMAP").unwrap_or(0) != 0)) {
            r.other_layers += 1;
        }
        let records = match file.block_named(&pb.meta, "TOTALPATH").map(parse_totalpath) {
            Some(Ok((recs, bad))) => {
                r.unreadable_records += bad;
                recs
            }
            Some(Err(_)) => {
                r.unreadable_pages += 1;
                Vec::new()
            }
            None => Vec::new(),
        };
        add_strokes(&mut page, &records, &fit, &model, &t, &mut r);
        let picture = paper_of(file, pb, &model, &t, &mut pool, &mut r);
        if picture.is_some() {
            r.picture_papers += 1;
        } else {
            r.blank_papers += 1;
        }
        pages.push(ConvertedPage { page, picture, file_id: pb.meta.get("PAGEID").unwrap_or("").to_string() });
    }
    let sections = sections_of(file, &mut r);
    let (links, weblinks) = links_of(file, &pages, &fit, &t, &mut r);
    Converted { target: t, pages, sections, links, weblinks, report: r }
}

/// The page's records as strokes, in their order.
fn add_strokes(page: &mut Page, records: &[PathRecord], fit: &Fit, model: &Model, t: &Target, r: &mut Report) {
    let drawing = |rec: &PathRecord| rec.pen != PEN_ERASER && rec.pen != PEN_LASSO;
    let on_page: HashSet<u32> = records.iter().filter(|rec| drawing(rec) && rec.live() && rec.number != 0).map(|rec| rec.number).collect();
    for (k, rec) in records.iter().enumerate() {
        if rec.pen == PEN_LASSO {
            r.lasso_records += 1;
            continue;
        }
        if rec.pen == PEN_ERASER {
            r.eraser_records += 1;
            // An eraser that took part of a stroke still on the page: its path restores the paper over the strokes
            // before it, as Grimoire's precise eraser does.
            if rec.live() && rec.erased.iter().any(|n| on_page.contains(n)) && !rec.points.is_empty() {
                let p = eraser_params(rec.size, fit.s, t.dpi);
                let s = stroke_of(TOOL_ERASER, &p, erase_seed(TOOL_ERASER, k as u32), rec, fit, model, t);
                r.erase_strokes += 1;
                r.points += s.pts.len();
                page_add(page, s);
            }
            continue;
        }
        if !rec.live() {
            r.erased += 1;
            continue;
        }
        if rec.points.is_empty() {
            continue;
        }
        let ink = ink_of(rec.colour).unwrap_or_else(|| {
            *r.unknown_colours.entry(rec.colour).or_default() += 1;
            Ink::Black
        });
        if !matches!(rec.pen, PEN_INK | PEN_PRESSURE_OLD | PEN_NEEDLE | PEN_MARKER | PEN_CALLIGRAPHY | PEN_CALLIGRAPHY_OLD) {
            *r.unknown_pens.entry(rec.pen).or_default() += 1;
        }
        let (tool, params) = tool_for(rec.pen, rec.size, ink, fit.s, t.dpi);
        let s = if ink == Ink::White {
            r.white_ink += 1;
            stroke_of(TOOL_ERASER, &params, erase_seed(tool, k as u32), rec, fit, model, t)
        } else {
            stroke_of(tool, &params, INK_SEED ^ k as u32, rec, fit, model, t)
        };
        r.odd_flags += rec.flags.iter().filter(|&&f| f != 1).count();
        *r.strokes.entry(tool_name(tool)).or_default() += 1;
        *r.pens.entry((rec.pen, rec.colour)).or_default() += 1;
        r.points += s.pts.len();
        page_add(page, s);
    }
}

fn stroke_of(tool: ToolKind, params: &ToolParams, seed: u32, rec: &PathRecord, fit: &Fit, model: &Model, t: &Target) -> Box<Stroke> {
    let mut s = stroke_new(tool, params, seed);
    stroke_mark_tip(&mut s);
    for (j, &(a, b)) in rec.points.iter().enumerate() {
        let (x, y) = fit.point(rec.range, model.range, a, b);
        let raw = rec.pressures.get(j).copied().unwrap_or(0) as f32 / 4095.0;
        let (tx, ty) = rec.tilts.get(j).copied().unwrap_or((0, 0));
        let pt = PenSample {
            x,
            y,
            pressure: pressure_fit(raw.min(1.0)),
            // (two components in hundredths of a degree, as the file keeps them: README.md, Strokes)
            tilt_x: (tx as f32 / 100.0).min(90.0),
            tilt_y: (ty as f32 / 100.0).min(90.0),
            t_ms: j as u32 * 4,
        };
        stroke_append(&mut s, &pt, t.dpi);
    }
    s
}

/// Titles and keywords as named sections: a page with keywords is named by them, a page with a title and no
/// keyword "Title N" in the order of the titled pages.
fn sections_of(file: &NoteFile, r: &mut Report) -> Vec<(usize, String)> {
    let n = file.pages.len();
    let mut words: Vec<Vec<String>> = vec![Vec::new(); n];
    let mut titles = vec![0usize; n];
    for k in &file.keywords {
        let text = clean_name(&k.text);
        if k.page >= 1 && (k.page as usize) <= n && !text.is_empty() {
            let w = &mut words[k.page as usize - 1];
            if !w.contains(&text) {
                w.push(text);
                r.keywords += 1;
            }
        }
    }
    for tb in &file.titles {
        if tb.page >= 1 && (tb.page as usize) <= n {
            titles[tb.page as usize - 1] += 1;
        }
    }
    let mut out = Vec::new();
    let mut nth = 0;
    for i in 0..n {
        if !words[i].is_empty() {
            out.push((i, clean_name(&words[i].join(", "))));
            r.titles_unnamed += titles[i];
        } else if titles[i] > 0 {
            nth += 1;
            out.push((i, format!("Title {nth}")));
            r.titles_unnamed += titles[i] - 1;
        }
    }
    r.sections = out.len();
    out
}

/// The links drawn on its pages: to its own pages (links.ini) and to web addresses (weblinks.ini).
fn links_of(file: &NoteFile, pages: &[ConvertedPage], fit: &Fit, t: &Target, r: &mut Report) -> (Vec<PageLink>, Vec<WebLinkOut>) {
    let own = file.header.get("FILE_ID").unwrap_or("");
    let mut links = Vec::new();
    let mut webs = Vec::new();
    let mut drop = |why: &'static str| *r.links_left_out.entry(why).or_default() += 1;
    for l in &file.links {
        let m = &l.meta;
        if m.num("LINKINOUT") == Some(1) {
            drop("coming in from elsewhere (each is kept at its start)");
            continue;
        }
        let from = l.page as usize - 1;
        if from >= pages.len() {
            drop("on a page the file does not have");
            continue;
        }
        let Some(area) = m.get("LINKRECT").and_then(rect_of).map(|(x, y, w, h)| fit.rect(x, y, w, h)).and_then(|a| area_on(a, t)) else {
            drop("with no area on the page");
            continue;
        };
        match m.num("LINKTYPE") {
            Some(0) => {
                let fid = m.get("LINKFILEID").unwrap_or("none");
                if !(fid == own || fid == "none" || fid.is_empty()) {
                    drop("to another file");
                    continue;
                }
                let pid = m.get("PAGEID").unwrap_or("");
                match pages.iter().position(|p| !p.file_id.is_empty() && p.file_id == pid) {
                    Some(to) => links.push(PageLink { from, to, area }),
                    None => drop("to a page the file does not have"),
                }
            }
            Some(4) => {
                let addr = m.get("LINKFILE").and_then(b64).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
                if weblinks_address_ok(addr.as_bytes()) {
                    webs.push(WebLinkOut { page: from, area, address: addr });
                } else {
                    drop("to an address Grimoire does not keep");
                }
            }
            Some(1) => drop("to a file"),
            _ => drop("of a kind this import does not know"),
        }
    }
    r.links = links.len();
    r.weblinks = webs.len();
    (links, webs)
}

/// How the strokes made compare with the page's own main layer: of the points of the strokes made, how many
/// land on its ink (within 2 pixels), and of the points of the strokes left out, how many do. In the file's
/// page pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerCheck {
    pub made_points: usize,
    pub made_on_ink: usize,
    pub left_points: usize,
    pub left_on_ink: usize,
    /// pixels the layer inked, and how many of them lie within 3 pixels of a point made
    pub ink_pixels: usize,
    pub ink_near_made: usize,
}

pub fn check_page(file: &NoteFile, pb: &PageBlock) -> Option<LayerCheck> {
    let model = model_of(file);
    let (w, h) = (model.w as usize, model.h as usize);
    let main = pb.layer("MAINLAYER")?;
    let codes = rle::decode(file.block_named(main, "LAYERBITMAP")?, w, h, false)?;
    let ink = |x: f32, y: f32, r: i32| -> bool {
        let (xi, yi) = (x.round() as i32, y.round() as i32);
        (-r..=r).any(|dy| (-r..=r).any(|dx| {
            let (px, py) = (xi + dx, yi + dy);
            px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h && codes[py as usize * w + px as usize] != rle::CODE_TRANSPARENT
        }))
    };
    let (recs, _) = parse_totalpath(file.block_named(&pb.meta, "TOTALPATH")?).ok()?;
    let t = Target::of(&model);
    let fit = Fit::new(&model, &t);
    let mut c = LayerCheck::default();
    let mut near = vec![false; w * h];
    for rec in &recs {
        if rec.pen == PEN_ERASER || rec.pen == PEN_LASSO {
            continue;
        }
        for &(a, b) in &rec.points {
            let (x, y) = fit.point(rec.range, model.range, a, b);
            let on = ink(x, y, 2);
            if rec.live() {
                c.made_points += 1;
                c.made_on_ink += on as usize;
                let (xi, yi) = (x.round() as i32, y.round() as i32);
                let rr = (rec.size as i32 / 200).max(3);
                for dy in -rr..=rr {
                    for dx in -rr..=rr {
                        let (px, py) = (xi + dx, yi + dy);
                        if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                            near[py as usize * w + px as usize] = true;
                        }
                    }
                }
            } else {
                c.left_points += 1;
                c.left_on_ink += on as usize;
            }
        }
    }
    for (i, &code) in codes.iter().enumerate() {
        if code != rle::CODE_TRANSPARENT {
            c.ink_pixels += 1;
            c.ink_near_made += near[i] as usize;
        }
    }
    Some(c)
}

/// The page's own picture, as the tablet drew it: its background, then its layers over it (gray, the file's
/// page size). For a side-by-side look at what the import made.
pub fn page_picture(file: &NoteFile, pb: &PageBlock) -> Option<BgPicture> {
    let model = model_of(file);
    let (w, h) = (model.w as usize, model.h as usize);
    let levels = file.version >= 20230015;
    let mut px = vec![0xffu8; w * h];
    let style = pb.meta.get("PAGESTYLE").unwrap_or("");
    if !style.starts_with("user_") && !background_hidden(pb) {
        if let Some(codes) = pb.layer("BGLAYER").and_then(|bg| file.block_named(bg, "LAYERBITMAP")).and_then(|b| rle::decode(b, w, h, false)) {
            rle::over(&codes, &mut px, levels);
        }
    }
    for key in ["LAYER3", "LAYER2", "LAYER1", "MAINLAYER"] {
        if let Some(codes) = pb.layer(key).and_then(|l| file.block_named(l, "LAYERBITMAP")).and_then(|b| rle::decode(b, w, h, false)) {
            rle::over(&codes, &mut px, levels);
        }
    }
    Some(BgPicture { px, w: w as i32, h: h as i32, ch: 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manta() -> Model {
        Model { name: "Manta".into(), w: 1920, h: 2560, range: MANTA_DIGITIZER }
    }
    fn nomad() -> Model {
        Model { name: "Nomad".into(), w: 1404, h: 1872, range: NOMAD_DIGITIZER }
    }

    #[test]
    fn the_digitizer_corners_land_on_the_page_corners() {
        let m = manta();
        let f = Fit::new(&m, &Target::of(&m));
        // (0, 0) is the page's top right; the far end of both ranges its bottom left
        assert_eq!(f.point(m.range, m.range, 0, 0), (1920.0, 0.0));
        assert_eq!(f.point(m.range, m.range, 21632, 16224), (0.0, 2560.0));
        let (x, y) = f.point(m.range, m.range, 10816, 8112);
        assert!((x - 960.0).abs() < 0.01 && (y - 1280.0).abs() < 0.01);
        // a Nomad's page on the Manta's: scaled by 1920 / 1404, nothing off the page
        let n = nomad();
        let f = Fit::new(&n, &Target::of(&m));
        assert!((f.s - 1920.0 / 1404.0).abs() < 1e-9 && f.ox.abs() < 1e-9 && f.oy.abs() < 1e-6);
        let (x, y) = f.point(n.range, n.range, 15819, 0);
        assert!((x - 1920.0).abs() < 0.01 && (y - 2560.0).abs() < 0.02, "{x} {y}");
        // a record without a range takes the model's
        assert_eq!(f.point((0, 0), n.range, 0, 11864), (0.0, 0.0));
    }

    #[test]
    fn pens_become_the_closest_tools() {
        let (t, p) = tool_for(PEN_INK, 600, Ink::Black, 1.0, 300.0);
        assert_eq!(t, TOOL_INK_PEN);
        assert!((p.size_min_mm - 0.15 * INK_PEN_WIDTH).abs() < 1e-6 && (p.size_max_mm - 0.55 * INK_PEN_WIDTH).abs() < 1e-6);
        let (_, p) = tool_for(PEN_INK, 900, Ink::Black, 1.0, 300.0);
        assert!((p.size_max_mm - 0.825 * INK_PEN_WIDTH).abs() < 1e-5);
        // the needle point pen: one width, size / 100 pixels
        let (t, p) = tool_for(PEN_NEEDLE, 400, Ink::Black, 1.0, 300.0);
        assert_eq!(t, TOOL_FINELINER);
        assert!((p.size_min_mm - 4.7 * 25.4 / 300.0).abs() < 1e-5 && p.size_min_mm == p.size_max_mm);
        let (t, p) = tool_for(PEN_MARKER, 3800, Ink::DarkGray, 1.0, 300.0);
        assert_eq!(t, TOOL_HIGHLIGHTER);
        assert!((p.size_max_mm - 38.7 * 25.4 / 300.0).abs() < 1e-4);
        assert!((p.opacity_max - (1.0 - 157.0 / 255.0)).abs() < 1e-6);
        let (t, p) = tool_for(PEN_CALLIGRAPHY, 1000, Ink::Black, 1.0, 300.0);
        assert_eq!(t, TOOL_FOUNTAIN);
        assert!(p.size_min_mm < p.size_max_mm);
        // a page scaled up draws its widths scaled up with it
        let (_, a) = tool_for(PEN_NEEDLE, 400, Ink::Black, 1.0, 300.0);
        let (_, b) = tool_for(PEN_NEEDLE, 400, Ink::Black, 2.0, 300.0);
        assert!((b.size_max_mm - 2.0 * a.size_max_mm).abs() < 1e-5);
        // gray ink is the pen's own, lighter
        let (_, g) = tool_for(PEN_NEEDLE, 400, Ink::LightGray, 1.0, 300.0);
        assert!(g.opacity_max < 0.25 && g.opacity_min == g.opacity_max);
    }

    #[test]
    fn colours_and_names() {
        assert_eq!(ink_of(0), Some(Ink::Black));
        assert_eq!(ink_of(0x9d), Some(Ink::DarkGray));
        assert_eq!(ink_of(254), Some(Ink::White));
        assert_eq!(ink_of(255), None);
        assert_eq!(clean_name("  a\tb\n c "), "a b c");
        assert!(clean_name(&"é".repeat(100)).len() <= 95);
        assert_eq!(b64("aHR0cHM6Ly9leGFtcGxlLmNvbS8=").unwrap(), b"https://example.com/");
    }
}
