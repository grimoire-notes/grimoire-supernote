//! paper-pack: Grimoire's papers as page templates for the tablet's own notes app (tools/paper-pack.sh).
//!
//!   paper-pack <out-dir> <name>
//!
//! Writes the folder <out-dir>/<name>/ and <out-dir>/<name>.zip, which holds that folder:
//!
//!   README.txt               what the pack is and how to install it (README.txt here, filled in)
//!   contact-sheet.png        every paper at a glance
//!   Manta/Grimoire/NN *.png  1920 x 2560, 8-bit gray
//!   Nomad/Grimoire/NN *.png  1404 x 1872, 8-bit gray
//!   PDF/*.pdf                every paper as one page, a file for each device
//!
//! Each page is drawn by the core's paper_render at 300 dpi, the dpi the port draws its pages at on both
//! tablets, with Seyes at the layout's millimetres (paper_set_panel_ppi(0), as the port leaves it). The
//! Grimoire folder is what goes into MyStyle on the tablet: its name is the group the papers are listed
//! under in the notes app's Customization tab.

use grimoire::prelude::*;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

const DPI: f32 = 300.0;
const LINK: &str = "https://github.com/grimoire-notes/grimoire-supernote";
const GROUP: &str = "Grimoire";

struct Device {
    name: &'static str,
    w: i32,
    h: i32,
}

// The screens' sizes (the notes app's recommended template sizes for each).
const DEVICES: [Device; 2] = [Device { name: "Manta", w: 1920, h: 2560 }, Device { name: "Nomad", w: 1404, h: 1872 }];

enum Source {
    /// a built-in paper, under Grimoire's own name for it (paper_name)
    Fixed(PaperKind),
    /// a custom music layout: its name, its parts and its systems; a page too short for that many to be
    /// written in gets fewer (music_max_systems, as the Custom music sheet holds a layout to its page)
    Music(&'static str, &'static [MusicPart], i32),
}

struct Paper {
    src: Source,
    /// a line for README.txt
    about: &'static str,
}

const fn fixed(k: PaperKind, about: &'static str) -> Paper {
    Paper { src: Source::Fixed(k), about }
}
const fn music(name: &'static str, parts: &'static [MusicPart], systems: i32, about: &'static str) -> Paper {
    Paper { src: Source::Music(name, parts, systems), about }
}

// The papers, in the order they are numbered. Blank is left out (the notes app has its own), and so are
// image papers (a picture kept in a Grimoire notebook).
const PAPERS: [Paper; 23] = [
    fixed(PAPER_NARROW, "lines 5.5 mm apart, a header line, a double margin"),
    fixed(PAPER_MEDIUM, "lines 7.1 mm apart, a header line, a double margin"),
    fixed(PAPER_WIDE, "lines 9 mm apart, a header line, a double margin"),
    fixed(PAPER_NARROW_NM, "lines 5.5 mm apart and a header line"),
    fixed(PAPER_MEDIUM_NM, "lines 7.1 mm apart and a header line"),
    fixed(PAPER_WIDE_NM, "lines 9 mm apart and a header line"),
    fixed(PAPER_SEYES, "French ruling: an 8 mm grid, 2 mm fine lines, a margin"),
    fixed(PAPER_CORNELL, "a cue column, notes on 7.1 mm lines, a summary block"),
    fixed(PAPER_DOTS, "a dot every 5 mm"),
    fixed(PAPER_GRID, "5 mm squares, every fifth line heavier"),
    fixed(PAPER_RETICLE, "a small cross every 5 mm"),
    fixed(PAPER_ISO, "triangles of 5 mm sides, for isometric drawing"),
    fixed(PAPER_HEX, "hexagons of 4 mm sides"),
    fixed(PAPER_MUSIC, "8 five-line staves"),
    fixed(PAPER_GRAND, "5 piano systems: treble and bass clefs, a brace"),
    fixed(PAPER_TAB, "9 six-line tab staves marked TAB"),
    fixed(PAPER_BASS4, "10 four-line tab staves"),
    fixed(PAPER_BASS5, "10 five-line tab staves"),
    fixed(PAPER_BASS6, "9 six-line tab staves"),
    fixed(PAPER_BASS7, "8 seven-line tab staves"),
    music("Staff and tab", &[PART_TREBLE, PART_TAB6], 5, "a treble staff over a six-line tab"),
    music("Melody and lyrics", &[PART_TREBLE, PART_LYRICS], 7, "a treble staff with a lyric line under it"),
    music("Drum staff", &[PART_PERC], 8, "five-line staves with the percussion clef"),
];

fn die(what: &str) -> ! {
    eprintln!("paper-pack: {what}");
    std::process::exit(1);
}

fn name_of(p: &Paper) -> &'static str {
    match p.src {
        Source::Fixed(k) => paper_name(k),
        Source::Music(name, ..) => name,
    }
}

/// "01 Narrow rule": the file's name without its extension (no character the tablet refuses in a name:
/// \ / : * ? " < >)
fn file_stem(i: usize, p: &Paper) -> String {
    let s = format!("{:02} {}", i + 1, name_of(p));
    assert!(!s.chars().any(|c| "\\/:*?\"<>".contains(c)), "{s}");
    s
}

fn kind_for(p: &Paper, page_h: i32) -> PaperKind {
    match p.src {
        Source::Fixed(k) => k,
        Source::Music(_, parts, systems) => {
            let mut m = MusicLayout { systems, n: parts.len() as i32, ..Default::default() };
            m.part[..parts.len()].copy_from_slice(parts);
            m.systems = systems.min(music_max_systems(&m, page_h, DPI));
            music_encode(&m)
        }
    }
}

fn systems_of(k: PaperKind) -> i32 {
    let mut m = MusicLayout::default();
    if music_decode(k, &mut m) {
        m.systems
    } else {
        0
    }
}

fn render(k: PaperKind, w: i32, h: i32) -> Canvas {
    let mut c = Canvas::default();
    if canvas_init(&mut c, w, h) != 0 {
        die("out of memory");
    }
    paper_render(&mut c, k, Rect { x: 0, y: 0, w, h }, DPI);
    c
}

/// The canvas's pixels, w bytes a row.
fn rows(c: &Canvas) -> Vec<u8> {
    let w = c.w as usize;
    let mut out = Vec::with_capacity(w * c.h as usize);
    for y in 0..c.h as usize {
        let at = y * c.stride as usize;
        out.extend_from_slice(&c.px[at..at + w]);
    }
    out
}

/// An 8-bit gray PNG of c, marked 300 dpi, with a title and a comment naming where it comes from.
fn png_of(c: &Canvas, title: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, c.w as u32, c.h as u32);
    e.set_color(png::ColorType::Grayscale);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    // 300 dpi in pixels per metre
    let ppm = (DPI / 0.0254).round() as u32;
    e.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
    let text = [
        ("Title", title.to_string()),
        ("Software", format!("Grimoire {GRIMOIRE_VERSION}, paper pack")),
        ("Comment", format!("Grimoire paper pack. {LINK}")),
    ];
    for (k, v) in text {
        e.add_text_chunk(k.to_string(), v).unwrap_or_else(|err| die(&format!("png text: {err}")));
    }
    let mut w = e.write_header().unwrap_or_else(|err| die(&format!("png: {err}")));
    w.write_image_data(&rows(c)).unwrap_or_else(|err| die(&format!("png: {err}")));
    w.finish().unwrap_or_else(|err| die(&format!("png: {err}")));
    out
}

/// A PDF string literal's body: ASCII as it is, with \ ( ) escaped.
fn pdf_str(s: &str) -> String {
    let mut o = String::new();
    for ch in s.chars() {
        match ch {
            '\\' | '(' | ')' => {
                o.push('\\');
                o.push(ch);
            }
            c if c.is_ascii() && !c.is_ascii_control() => o.push(c),
            _ => o.push('?'),
        }
    }
    o
}

/// A PDF of the pages, one picture each: 8-bit gray, deflated, on a page of the picture's size at 300 dpi
/// (so a page prints true to size), each page labelled with its paper's name.
fn pdf_of(pages: &[(String, &Canvas)], title: &str) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    let mut offs: Vec<usize> = Vec::new();
    b.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
    // Objects: 1 catalog, 2 pages, 3 info, then three a page (page, contents, picture).
    let n = pages.len();
    let obj = |b: &mut Vec<u8>, offs: &mut Vec<usize>, body: &[u8]| {
        offs.push(b.len());
        b.extend_from_slice(format!("{} 0 obj\n", offs.len()).as_bytes());
        b.extend_from_slice(body);
        b.extend_from_slice(b"\nendobj\n");
    };
    let mut labels = String::new();
    for (i, (name, _)) in pages.iter().enumerate() {
        let _ = write!(labels, "{i} << /P ({}) >> ", pdf_str(name));
    }
    obj(&mut b, &mut offs, format!("<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [ {labels}] >> >>").as_bytes());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 3 * i)).collect();
    obj(&mut b, &mut offs, format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes());
    obj(&mut b, &mut offs, format!("<< /Title ({}) /Producer (Grimoire {GRIMOIRE_VERSION}, paper pack) >>", pdf_str(title)).as_bytes());
    for (i, (_, c)) in pages.iter().enumerate() {
        let (pw, ph) = (c.w as f32 * 72.0 / DPI, c.h as f32 * 72.0 / DPI);
        let (contents, pic) = (5 + 3 * i, 6 + 3 * i);
        obj(
            &mut b,
            &mut offs,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /P0 {pic} 0 R >> >> /Contents {contents} 0 R >>")
                .as_bytes(),
        );
        let draw = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /P0 Do Q");
        obj(&mut b, &mut offs, format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).as_bytes());
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&rows(c), 9);
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            c.w,
            c.h,
            z.len()
        )
        .into_bytes();
        body.extend_from_slice(&z);
        body.extend_from_slice(b"\nendstream");
        obj(&mut b, &mut offs, &body);
    }
    let xref = b.len();
    let mut t = format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1);
    for o in &offs {
        let _ = writeln!(t, "{o:010} 00000 n ");
    }
    let _ = write!(t, "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len() + 1);
    b.extend_from_slice(t.as_bytes());
    b
}

// The contact sheet: every paper as it is on the Manta, shrunk six times (a box filter: canvas_blit_fit), in
// rows of six, each named under it.
const SHEET_COLS: i32 = 6;
const THUMB_W: i32 = 320;
const THUMB_H: i32 = 427;
const PAD: i32 = 56;
const GAP_X: i32 = 40;
const LABEL_H: i32 = 64;
const GAP_Y: i32 = 28;
const HEAD_H: i32 = 250;

fn contact_sheet(thumbs: &[(String, Canvas)]) -> Canvas {
    let n = thumbs.len() as i32;
    let rows_ = (n + SHEET_COLS - 1) / SHEET_COLS;
    let w = 2 * PAD + SHEET_COLS * THUMB_W + (SHEET_COLS - 1) * GAP_X;
    let h = HEAD_H + rows_ * (THUMB_H + LABEL_H) + (rows_ - 1) * GAP_Y + PAD;
    let mut s = Canvas::default();
    if canvas_init(&mut s, w, h) != 0 {
        die("out of memory");
    }
    font_draw(&mut s, FontFace::Bold, 56.0, PAD, PAD + 44, "Grimoire papers", 0);
    font_draw(&mut s, FontFace::Regular, 30.0, PAD, PAD + 94, "Page templates for the Supernote notes app, drawn by Grimoire's paper code at 300 dpi.", 40);
    font_draw(&mut s, FontFace::Regular, 30.0, PAD, PAD + 134, "Manta 1920 x 2560, Nomad 1404 x 1872.  github.com/grimoire-notes/grimoire-supernote", 40);
    for (i, (name, c)) in thumbs.iter().enumerate() {
        let (col, row) = (i as i32 % SHEET_COLS, i as i32 / SHEET_COLS);
        let x = PAD + col * (THUMB_W + GAP_X);
        let y = HEAD_H + row * (THUMB_H + LABEL_H + GAP_Y);
        let at = Rect { x, y, w: THUMB_W, h: THUMB_H };
        canvas_blit_fit(&mut s, c, at);
        // the page's edge (outside it, so the thumbnail keeps every pixel)
        canvas_rect_outline(&mut s, Rect { x: x - 2, y: y - 2, w: THUMB_W + 4, h: THUMB_H + 4 }, 2, 0);
        let tw = font_measure(FontFace::Regular, 28.0, name);
        font_draw(&mut s, FontFace::Regular, 28.0, x + (THUMB_W - tw) / 2, y + THUMB_H + 42, name, 0);
    }
    s
}

fn write(path: &Path, data: &[u8]) {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).unwrap_or_else(|e| die(&format!("{}: {e}", dir.display())));
    }
    fs::write(path, data).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
}

const README: &str = include_str!("../README.txt");

/// The README template has each placeholder once and no other '@': checked on the template itself, before
/// the pack's name (which may hold an '@') goes in.
fn readme_template_ok() -> bool {
    README.matches("@NAME@").count() == 1
        && README.matches("@PAPERS@").count() == 1
        && !README.replace("@NAME@", "").replace("@PAPERS@", "").contains('@')
}

/// The pack's name is one folder in out-dir: a single plain path component, so never "." or ".." (out-dir itself
/// or the folder above it), nor a path.
fn name_ok(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(n)), None) if n == std::ffi::OsStr::new(name))
}

/// The file every pack folder holds, written into the folder as soon as the run has made it. A run replaces
/// <out>/<name>/ and the <out>/<name>.zip beside it only when that folder holds this file, and then removes both
/// whole: a file added inside the folder since goes too, and so does whatever is at <name>.zip. Without it, nothing
/// of that name is removed or written over. It is not in the zip.
const MARKER: &str = ".made-by-paper-pack";
const MARKER_TEXT: &str = "This folder was made by tools/paper-pack.sh (grimoire-supernote). A later run of the\n\
                           same name replaces it, with its zip, only while this file is in it.\n";

/// What is at top (the pack's folder) and zip before a run: Ok(true) for an earlier pack, a folder holding MARKER,
/// which the run replaces; Ok(false) when neither is there. Anything else there is not known to be the tool's: an
/// error naming it, and the run leaves it alone.
fn earlier_pack(top: &Path, zip: &Path) -> Result<bool, String> {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let fix = "Remove it yourself, or choose another name or out-dir.";
    let marked = match fs::symlink_metadata(top) {
        Err(e) if gone(&e) => false,
        Err(e) => return Err(format!("{}: {e}", top.display())),
        // (a real folder holding the marker as a real file: a link to either is not taken for one)
        Ok(m) if m.is_dir() && fs::symlink_metadata(top.join(MARKER)).is_ok_and(|m| m.is_file()) => true,
        Ok(_) => return Err(format!("{} is not a pack folder made by paper-pack (it has no {MARKER}), so it is left alone. {fix}", top.display())),
    };
    if !marked {
        match fs::symlink_metadata(zip) {
            Err(e) if gone(&e) => {}
            Err(e) => return Err(format!("{}: {e}", zip.display())),
            Ok(_) => return Err(format!("{} is there without a pack folder made by paper-pack beside it, so it is left alone. {fix}", zip.display())),
        }
    }
    Ok(marked)
}

/// "<path>: <error>", or for a name taken while the run drew its pages, that it is left alone.
fn at(p: &Path, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::AlreadyExists {
        format!("{} appeared during the run, so it is left alone", p.display())
    } else {
        format!("{}: {e}", p.display())
    }
}

/// Removes an earlier pack (earlier_pack said Ok(true)): the zip first (as a name: a link goes, not what it points
/// at; none is fine), then what the folder holds, the marker last, then the folder, so a removal that stops midway
/// leaves the folder marked for the next run. An error names the path that failed.
fn remove_pack(top: &Path, zip: &Path) -> Result<(), String> {
    match fs::remove_file(zip) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        r => r.map_err(|e| at(zip, e))?,
    }
    let entries: Vec<fs::DirEntry> = fs::read_dir(top).and_then(|d| d.collect()).map_err(|e| at(top, e))?;
    for entry in entries.iter().filter(|e| e.file_name() != MARKER) {
        let p = entry.path();
        // (file_type does not follow a link: a link inside goes, not what it points at)
        let dir = entry.file_type().map_err(|e| at(&p, e))?.is_dir();
        if dir { fs::remove_dir_all(&p) } else { fs::remove_file(&p) }.map_err(|e| at(&p, e))?;
    }
    let marker = top.join(MARKER);
    fs::remove_file(&marker).map_err(|e| at(&marker, e))?;
    fs::remove_dir(top).map_err(|e| at(top, e))
}

/// Just before the pack is written: makes its folder, with the marker in it, and takes the zip's name, each only
/// while it is free (create_dir, create_new), so nothing of either name that appeared while the pages were drawn is
/// marked or written over. When the zip's name is taken, the folder just made goes again.
fn start_pack(top: &Path, zip: &Path) -> Result<fs::File, String> {
    if let Some(out) = top.parent() {
        fs::create_dir_all(out).map_err(|e| at(out, e))?;
    }
    fs::create_dir(top).map_err(|e| at(top, e))?;
    let marker = top.join(MARKER);
    fs::write(&marker, MARKER_TEXT).map_err(|e| at(&marker, e))?;
    fs::OpenOptions::new().write(true).create_new(true).open(zip).map_err(|e| {
        // (the folder is this run's, with only the marker in it)
        let _ = fs::remove_file(&marker);
        let _ = fs::remove_dir(top);
        at(zip, e)
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        die("usage: paper-pack <out-dir> <name>");
    }
    let (out, name) = (Path::new(&args[1]), args[2].as_str());
    if !name_ok(name) {
        die(&format!("the name must be one folder name, not \"{name}\""));
    }
    if !readme_template_ok() {
        die("README.txt must hold @NAME@ and @PAPERS@ once each and no other '@'");
    }
    // (name_ok keeps top one folder in out-dir; earlier_pack lets a run replace what is there only when it is a pack
    // this tool made)
    let top = out.join(name);
    let zpath = out.join(format!("{name}.zip"));
    match earlier_pack(&top, &zpath) {
        Ok(true) => remove_pack(&top, &zpath).unwrap_or_else(|e| die(&e)),
        Ok(false) => {}
        Err(e) => die(&e),
    }
    if font_init() != 0 {
        die("the fonts did not load");
    }
    // Paper labels, clefs and TAB come from Terminess in both themes; Classic is the default.
    font_set_gothic(false);
    paper_set_panel_ppi(0.0, DPI);

    // (path in the zip, bytes, deflate)
    let mut entries: Vec<(String, Vec<u8>, bool)> = Vec::new();
    let mut thumbs: Vec<(String, Canvas)> = Vec::new();
    let mut list = String::new();
    for (di, d) in DEVICES.iter().enumerate() {
        let mut pages: Vec<(String, Canvas)> = Vec::new();
        for (i, p) in PAPERS.iter().enumerate() {
            let k = kind_for(p, d.h);
            let c = render(k, d.w, d.h);
            let stem = file_stem(i, p);
            let rel = format!("{}/{GROUP}/{stem}.png", d.name);
            entries.push((rel, png_of(&c, &format!("{} ({})", name_of(p), d.name)), false));
            if di == 0 {
                let _ = writeln!(list, "{stem:<22} {}", p.about);
            }
            let s = systems_of(k);
            if s > 0 {
                println!("{} {stem}: {s} systems", d.name);
            }
            pages.push((stem, c));
        }
        let refs: Vec<(String, &Canvas)> = pages.iter().map(|(s, c)| (s.clone(), c)).collect();
        let title = format!("Grimoire papers, {}", d.name);
        entries.push((format!("PDF/{title}.pdf"), pdf_of(&refs, &title), false));
        if di == 0 {
            thumbs = pages;
        }
    }
    let sheet = contact_sheet(&thumbs);
    entries.push(("contact-sheet.png".to_string(), png_of(&sheet, "Grimoire papers"), false));
    let readme = README.replace("@PAPERS@", list.trim_end()).replace("@NAME@", name);
    entries.push(("README.txt".to_string(), readme.into_bytes(), true));

    // The folder and its marker first: a run that stops midway leaves a folder the next run may still replace.
    let mut zfile = start_pack(&top, &zpath).unwrap_or_else(|e| die(&e));
    let mut zbuf = Buf::default();
    {
        let mut z = zip_begin(&mut zbuf);
        for (rel, data, deflate) in &entries {
            write(&top.join(rel), data);
            if zip_add(&mut z, &format!("{name}/{rel}"), data, *deflate) != 0 {
                die("zip: an entry was refused");
            }
        }
        if zip_end(&mut z) != 0 {
            die("zip: not written");
        }
    }
    zfile.write_all(&zbuf.data).unwrap_or_else(|e| die(&at(&zpath, e)));
    println!("{} files in {}", entries.len(), top.display());
    println!("{} ({} bytes)", zpath.display(), zbuf.data.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A fresh, empty folder of the test's own under the system's temporary folder.
    fn scratch(test: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("paper-pack-test-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn names_are_one_folder() {
        for bad in ["", ".", "..", "a/b", "./x", "x/", "/abs", "x/."] {
            assert!(!name_ok(bad), "{bad:?}");
        }
        for good in ["grimoire-papers-2026-12-01", "...", ".x", "grimoire-papers@2.3.0", "a\\b"] {
            assert!(name_ok(good), "{good:?}");
        }
    }

    #[test]
    fn the_readme_template_has_its_placeholders() {
        assert!(readme_template_ok());
    }

    #[test]
    fn nothing_there_is_a_fresh_pack() {
        let d = scratch("fresh");
        assert_eq!(earlier_pack(&d.join("p"), &d.join("p.zip")), Ok(false));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_earlier_pack_is_replaced() {
        let d = scratch("earlier");
        let (top, zip) = (d.join("p"), d.join("p.zip"));
        fs::create_dir_all(top.join("Manta")).unwrap();
        fs::write(top.join(MARKER), MARKER_TEXT).unwrap();
        fs::write(top.join("Manta/01 Narrow rule.png"), b"png").unwrap();
        fs::write(&zip, b"zip").unwrap();
        fs::write(d.join("beside.txt"), b"keep").unwrap();
        assert_eq!(earlier_pack(&top, &zip), Ok(true));
        remove_pack(&top, &zip).unwrap();
        assert!(!top.exists() && !zip.exists());
        // (and nothing beside them)
        assert_eq!(fs::read(d.join("beside.txt")).unwrap(), b"keep");
        // An earlier pack whose zip is gone is replaced too.
        fs::create_dir_all(&top).unwrap();
        fs::write(top.join(MARKER), MARKER_TEXT).unwrap();
        assert_eq!(earlier_pack(&top, &zip), Ok(true));
        remove_pack(&top, &zip).unwrap();
        assert!(!top.exists());
        fs::remove_dir_all(&d).unwrap();
    }

    /// A marked pack folder p with a file in Manta, and its zip.
    fn pack_at(d: &Path) -> (PathBuf, PathBuf) {
        let (top, zip) = (d.join("p"), d.join("p.zip"));
        fs::create_dir_all(top.join("Manta")).unwrap();
        fs::write(top.join(MARKER), MARKER_TEXT).unwrap();
        fs::write(top.join("Manta/01 Narrow rule.png"), b"png").unwrap();
        (top, zip)
    }

    #[test]
    fn a_zip_that_cannot_go_keeps_the_folder() {
        let d = scratch("stuck-zip");
        let (top, zip) = pack_at(&d);
        // (a folder of the zip's name: no file removal takes it, on any system)
        fs::create_dir_all(zip.join("x")).unwrap();
        let e = remove_pack(&top, &zip).unwrap_err();
        assert!(e.starts_with(&zip.display().to_string()), "{e}");
        assert!(top.join(MARKER).is_file() && top.join("Manta/01 Narrow rule.png").is_file());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_removal_that_stops_keeps_the_marker() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch("stuck-removal");
        let (top, zip) = pack_at(&d);
        let manta = top.join("Manta");
        fs::set_permissions(&manta, fs::Permissions::from_mode(0o555)).unwrap();
        // (a user the folder's mode does not stop, root, can remove it: nothing to test then)
        let locked = fs::write(manta.join("probe"), b"").is_err();
        if locked {
            let e = remove_pack(&top, &zip).unwrap_err();
            assert!(e.starts_with(&manta.display().to_string()), "{e}");
            assert!(top.join(MARKER).is_file());
            assert_eq!(earlier_pack(&top, &zip), Ok(true));
        }
        fs::set_permissions(&manta, fs::Permissions::from_mode(0o755)).unwrap();
        remove_pack(&top, &zip).unwrap();
        assert!(!top.exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_name_that_appears_during_the_run_is_left_alone() {
        let d = scratch("appeared");
        let (top, zip) = (d.join("p"), d.join("p.zip"));
        // A folder of the pack's name: not marked, its file kept.
        fs::create_dir_all(&top).unwrap();
        fs::write(top.join("README.txt"), b"mine").unwrap();
        let e = start_pack(&top, &zip).unwrap_err();
        assert!(e.contains("appeared during the run"), "{e}");
        assert!(!top.join(MARKER).exists() && !zip.exists());
        assert_eq!(fs::read(top.join("README.txt")).unwrap(), b"mine");
        fs::remove_dir_all(&top).unwrap();
        // A zip of the pack's name: kept, and the folder made for the pack goes again.
        fs::write(&zip, b"someone's zip").unwrap();
        let e = start_pack(&top, &zip).unwrap_err();
        assert!(e.starts_with(&zip.display().to_string()), "{e}");
        assert!(!top.exists());
        assert_eq!(fs::read(&zip).unwrap(), b"someone's zip");
        fs::remove_file(&zip).unwrap();
        // Both free: the folder, its marker and an empty zip.
        drop(start_pack(&top, &zip).unwrap());
        assert!(top.join(MARKER).is_file() && fs::read(&zip).unwrap().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_folder_the_tool_did_not_make_is_left_alone() {
        let d = scratch("unmarked");
        let (top, zip) = (d.join("Documents"), d.join("Documents.zip"));
        fs::create_dir_all(&top).unwrap();
        fs::write(top.join("letter.txt"), b"mine").unwrap();
        let e = earlier_pack(&top, &zip).unwrap_err();
        assert!(e.contains("left alone") && e.contains(MARKER), "{e}");
        assert_eq!(fs::read(top.join("letter.txt")).unwrap(), b"mine");
        // The marker as a folder is not the marker.
        fs::create_dir_all(top.join(MARKER)).unwrap();
        assert!(earlier_pack(&top, &zip).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_or_a_link_of_the_name_is_left_alone() {
        let d = scratch("other");
        let (top, zip) = (d.join("p"), d.join("p.zip"));
        fs::write(&top, b"a file").unwrap();
        assert!(earlier_pack(&top, &zip).is_err());
        fs::remove_file(&top).unwrap();
        // A link to a pack folder is not one: the folder it points at is not out-dir's to replace.
        let real = d.join("real");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join(MARKER), MARKER_TEXT).unwrap();
        std::os::unix::fs::symlink(&real, &top).unwrap();
        assert!(earlier_pack(&top, &zip).is_err());
        assert!(real.join(MARKER).exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_zip_without_its_pack_folder_is_left_alone() {
        let d = scratch("zip");
        let (top, zip) = (d.join("p"), d.join("p.zip"));
        fs::write(&zip, b"someone's zip").unwrap();
        let e = earlier_pack(&top, &zip).unwrap_err();
        assert!(e.contains("left alone"), "{e}");
        assert_eq!(fs::read(&zip).unwrap(), b"someone's zip");
        fs::remove_dir_all(&d).unwrap();
    }
}
