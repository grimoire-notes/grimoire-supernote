//! Synthetic `.note` files (testnote.rs) read and converted: strokes with pressure and lean, both models, two
//! pages, erased and lassoed strokes, an eraser over a stroke still on the page, gray and white ink, a ruled
//! template and one of the owner's own, titles, keywords and links.

use grimoire::prelude::*;
use grimoire_platform::pressure_fit;
use noteimport::convert::{LINE_EDGE, INK_PEN_WIDTH};
use noteimport::path::*;
use noteimport::rle::CODE_TRANSPARENT;
use noteimport::testnote::*;
use noteimport::{convert, model_of, note, Target};

fn line(x0: f32, y0: f32, x1: f32, y1: f32, n: usize) -> Vec<(f32, f32)> {
    (0..n).map(|i| {
        let t = i as f32 / (n - 1) as f32;
        (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
    }).collect()
}

/// Two Manta pages: a ruled one with an ink stroke (a pressure ramp), a needle point stroke, a gray marker, an
/// erased stroke, a lasso that deleted another, and a white one with a calligraphy stroke and a star.
fn two_pages() -> TNote {
    let mut n = TNote::new("N5");
    let (w, h) = n.size();
    let mut ink = TStroke::new(PEN_INK, 600, line(200.0, 300.0, 1000.0, 340.0, 40));
    ink.pressures = (0..40).map(|i| 200 + i * 50).collect();
    ink.tilts = (0..40).map(|i| (1800 + i as u16 * 10, 3000)).collect();
    let needle = TStroke::new(PEN_NEEDLE, 400, line(200.0, 500.0, 900.0, 500.0, 20));
    let mut marker = TStroke::new(PEN_MARKER, 3800, line(150.0, 320.0, 1100.0, 320.0, 10));
    marker.colour = 1;
    let mut erased = TStroke::new(PEN_INK, 600, line(300.0, 900.0, 800.0, 900.0, 10));
    erased.state = -99;
    let mut deleted = TStroke::new(PEN_NEEDLE, 400, line(300.0, 1000.0, 800.0, 1000.0, 10));
    deleted.state = -16;
    let mut lasso = TStroke::new(PEN_LASSO, 200, line(250.0, 950.0, 850.0, 1050.0, 8));
    lasso.erased = vec![5];
    n.pages.push(TPage { style: "style_8mm_ruled_line_a5x2".into(), background: Some(ruled(w, h, 95)), strokes: vec![ink, needle, marker, erased, deleted, lasso], id: "P1".into(), ..Default::default() });
    let cal = TStroke::new(PEN_CALLIGRAPHY, 1000, line(400.0, 400.0, 900.0, 700.0, 12));
    let mut star = TStroke::new(5, 200, vec![(800.0, 800.0), (850.0, 950.0), (720.0, 860.0), (880.0, 860.0), (750.0, 950.0), (800.0, 800.0)]);
    star.kind = "fiveStarsSignal".into();
    n.pages.push(TPage { style: "style_white_a5x2".into(), background: Some(vec![CODE_TRANSPARENT; (w * h) as usize]), strokes: vec![cal, star], id: "P2".into(), ..Default::default() });
    n
}

#[test]
fn the_container_reads_back_as_written() {
    let bytes = two_pages().bytes();
    let f = note::parse(&bytes).unwrap();
    assert_eq!(f.version, 20260016);
    assert_eq!(f.pages.len(), 2);
    assert_eq!(f.pages[0].meta.get("PAGEID"), Some("P1"));
    assert!(f.pages[0].layer("BGLAYER").is_some() && f.pages[0].layer("MAINLAYER").is_some());
    let m = model_of(&f);
    assert_eq!((m.w, m.h, m.range), (1920, 2560, MANTA_DIGITIZER));
    let (recs, bad) = parse_totalpath(f.block_named(&f.pages[0].meta, "TOTALPATH").unwrap()).unwrap();
    assert_eq!((recs.len(), bad), (6, 0));
    assert_eq!((recs[0].pen, recs[0].size, recs[0].points.len(), recs[0].number), (PEN_INK, 600, 40, 1));
    assert_eq!(recs[0].pressures[39], 200 + 39 * 50);
    assert_eq!((recs[3].state, recs[4].state, recs[5].erased.clone()), (-99, -16, vec![5]));
}

#[test]
fn strokes_on_the_page_become_grimoire_strokes_and_erased_ones_do_not() {
    let bytes = two_pages().bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.pages.len(), 2);
    let p = &c.pages[0].page;
    assert_eq!((p.w, p.h), (1920, 2560));
    let tools: Vec<ToolKind> = p.strokes.iter().map(|s| s.tool).collect();
    assert_eq!(tools, vec![TOOL_INK_PEN, TOOL_FINELINER, TOOL_HIGHLIGHTER], "the erased stroke, the deleted one and the lasso are left out");
    let ink = &p.strokes[0];
    assert_eq!(ink.pts.len(), 40);
    // its points where they were written (the digitizer's units round to an eighth of a pixel)
    assert!((ink.pts[0].x - 200.0).abs() < 0.2 && (ink.pts[0].y - 300.0).abs() < 0.2, "{:?}", ink.pts[0]);
    assert!((ink.pts[39].x - 1000.0).abs() < 0.2 && (ink.pts[39].y - 340.0).abs() < 0.2);
    // its pressure through the tablet's fit, its lean in degrees
    for (j, pt) in ink.pts.iter().enumerate() {
        assert_eq!(pt.pressure, pressure_fit((200 + j as u16 * 50) as f32 / 4095.0));
    }
    assert!((ink.pts[0].tilt_x - 18.0).abs() < 1e-4 && (ink.pts[0].tilt_y - 30.0).abs() < 1e-4);
    assert!((ink.params.size_max_mm - 0.55 * INK_PEN_WIDTH).abs() < 1e-5);
    // the needle point pen: one width
    let needle = &p.strokes[1];
    assert!((needle.params.size_max_mm - ((4.0 + LINE_EDGE) as f32 * 25.4 / 300.0)).abs() < 1e-5);
    assert_eq!(needle.params.size_min_mm, needle.params.size_max_mm);
    // the gray marker: the highlighter, lighter
    assert!(p.strokes[2].params.opacity_max < 0.5);
    let r = &c.report;
    assert_eq!((r.erased, r.lasso_records, r.eraser_records, r.erase_strokes), (2, 1, 0, 0));
    // page 2: the calligraphy pen as the fountain pen, the star as a fineliner (a pen this import does not know)
    let p2 = &c.pages[1].page;
    assert_eq!(p2.strokes.iter().map(|s| s.tool).collect::<Vec<_>>(), vec![TOOL_FOUNTAIN, TOOL_FINELINER]);
    assert_eq!(r.unknown_pens.get(&5), Some(&1));
    assert_eq!(r.points, 40 + 20 + 10 + 12 + 6);
}

#[test]
fn the_template_is_a_picture_and_a_white_page_is_blank() {
    let bytes = two_pages().bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    let pic = c.pages[0].picture.as_ref().expect("the ruled page's picture");
    assert_eq!((pic.w, pic.h, pic.ch), (1920, 2560, 1));
    assert_eq!(pic.px[95 * 1920 + 10], 0, "a rule");
    assert_eq!(pic.px[96 * 1920 + 1900], 0);
    assert_eq!(pic.px[97 * 1920 + 10], 255, "paper between the rules");
    assert!(c.pages[1].picture.is_none(), "style_white is Blank");
    assert_eq!((c.report.picture_papers, c.report.blank_papers), (1, 1));
}

#[test]
fn a_nomad_file_on_a_manta_page_and_the_other_way() {
    let mut n = TNote::new("N6");
    let (w, h) = n.size();
    assert_eq!((w, h), (1404, 1872));
    n.pages.push(TPage {
        style: "style_dots".into(),
        background: Some(ruled(w, h, 100)),
        strokes: vec![TStroke::new(PEN_NEEDLE, 400, line(100.0, 200.0, 1300.0, 1800.0, 30))],
        id: "N1".into(),
        ..Default::default()
    });
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let m = model_of(&f);
    assert_eq!((m.w, m.h, m.range), (1404, 1872, NOMAD_DIGITIZER));
    // on its own page
    let own = convert(&f, Target::of(&m));
    let s0 = &own.pages[0].page.strokes[0];
    assert!((s0.pts[0].x - 100.0).abs() < 0.2 && (s0.pts[29].y - 1800.0).abs() < 0.2);
    // on the Manta's: everything 1920 / 1404 as far, as wide, and the template's picture at the Manta's size
    let k = 1920.0 / 1404.0;
    let big = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    let s1 = &big.pages[0].page.strokes[0];
    assert!((s1.pts[0].x - 100.0 * k).abs() < 0.3 && (s1.pts[29].y - 1800.0 * k).abs() < 0.3, "{:?}", s1.pts[29]);
    assert!((s1.params.size_max_mm - s0.params.size_max_mm * k).abs() < 1e-4);
    let pic = big.pages[0].picture.as_ref().unwrap();
    assert_eq!((pic.w, pic.h), (1920, 2560));
    // a rule 100 px down the Nomad's page is about 137 down the Manta's
    let col: Vec<u8> = (0..2560).map(|y| pic.px[y * 1920 + 500]).collect();
    let first = col.iter().position(|&g| g < 128).unwrap();
    assert!((136..=139).contains(&first), "{first}");
    // and a Manta file on a Nomad page: scaled down
    let manta = two_pages().bytes();
    let fm = note::parse(&manta).unwrap();
    let small = convert(&fm, Target { w: 1404, h: 1872, dpi: 300.0 });
    let s = &small.pages[0].page.strokes[0];
    assert!((s.pts[0].x - 200.0 / k).abs() < 0.3 && (s.pts[0].y - 300.0 / k).abs() < 0.3);
    // a page of another shape: fitted inside and centred
    let wide = convert(&f, Target { w: 2000, h: 1872, dpi: 300.0 });
    assert!((wide.pages[0].page.strokes[0].pts[0].x - (100.0 + (2000.0 - 1404.0) / 2.0)).abs() < 0.3);
}

#[test]
fn an_eraser_over_a_stroke_still_on_the_page_becomes_an_erase_stroke() {
    let mut n = TNote::new("N5");
    let a = TStroke::new(PEN_INK, 600, line(100.0, 100.0, 900.0, 100.0, 20)); // 1: partly erased
    let mut b = TStroke::new(PEN_INK, 600, line(100.0, 300.0, 900.0, 300.0, 20)); // 2: erased whole
    b.state = -99;
    let mut e1 = TStroke::new(PEN_ERASER, 400, line(500.0, 50.0, 500.0, 150.0, 6)); // 3: over 1
    e1.colour = 255;
    e1.erased = vec![1];
    let mut e2 = TStroke::new(PEN_ERASER, 400, line(500.0, 250.0, 500.0, 350.0, 6)); // 4: over 2 only
    e2.colour = 255;
    e2.erased = vec![2];
    let after = TStroke::new(PEN_INK, 600, line(450.0, 90.0, 550.0, 110.0, 5)); // 5: written over the gap after
    n.pages.push(TPage { strokes: vec![a, b, e1, e2, after], id: "P1".into(), ..Default::default() });
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    let s = &c.pages[0].page.strokes;
    assert_eq!(s.iter().map(|s| s.tool).collect::<Vec<_>>(), vec![TOOL_INK_PEN, TOOL_ERASER, TOOL_INK_PEN]);
    assert_eq!(s[1].seed >> 24, 0, "the precise eraser's round tip");
    assert!((s[1].pts[0].x - 500.0).abs() < 0.2);
    assert_eq!((c.report.eraser_records, c.report.erase_strokes, c.report.erased), (2, 1, 1));
}

#[test]
fn gray_and_white_ink_and_colours_not_known() {
    let mut n = TNote::new("N5");
    let mut dark = TStroke::new(PEN_NEEDLE, 400, line(100.0, 100.0, 900.0, 100.0, 5));
    dark.colour = 0x9d;
    let mut light = TStroke::new(PEN_INK, 600, line(100.0, 200.0, 900.0, 200.0, 5));
    light.colour = 2;
    let mut white = TStroke::new(PEN_INK, 600, line(100.0, 300.0, 900.0, 300.0, 5));
    white.colour = 254;
    let mut odd = TStroke::new(PEN_NEEDLE, 400, line(100.0, 400.0, 900.0, 400.0, 5));
    odd.colour = 77;
    n.pages.push(TPage { strokes: vec![dark, light, white, odd], id: "P1".into(), ..Default::default() });
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    let s = &c.pages[0].page.strokes;
    assert!((s[0].params.opacity_max - (1.0 - 157.0 / 255.0)).abs() < 1e-6);
    assert!((s[1].params.opacity_max - (1.0 - 201.0 / 255.0)).abs() < 1e-6);
    // white ink: an erase stroke in its pen's texture (the Ink pen's is the fineliner's), its widths kept
    assert_eq!(s[2].tool, TOOL_ERASER);
    assert_eq!(s[2].seed >> 24, TOOL_FINELINER.0 as u32 + 1);
    assert!((s[2].params.size_max_mm - 0.55 * INK_PEN_WIDTH).abs() < 1e-5);
    assert_eq!(s[3].params.opacity_max, 1.0, "a colour not known is black");
    assert_eq!(c.report.white_ink, 1);
    assert_eq!(c.report.unknown_colours.get(&77), Some(&1));
}

#[test]
fn titles_keywords_and_links() {
    let mut n = two_pages();
    n.pages.push(TPage { id: "P3".into(), ..Default::default() });
    n.titles = vec![1, 1, 3];
    n.keywords = vec![(2, "Groceries".into()), (2, "  Lists\n".into()), (2, "Groceries".into())];
    let link = |page, kind, inout, page_id: &str, file_id: &str, url: &str| TLink { page, kind, inout, rect: (100, 200, 300, 80), page_id: page_id.into(), file_id: file_id.into(), url: url.into(), rect_text: None };
    let own = n.file_id.clone();
    n.links = vec![
        link(1, 0, 0, "P3", &own, ""),
        link(3, 0, 1, "P1", &own, ""),
        link(2, 0, 0, "P1", "F2026other", ""),
        link(2, 4, 0, "", "none", "https://example.com/a,b"),
        link(2, 4, 0, "", "none", "javascript:alert(1)"),
        link(1, 1, 0, "", "F2026other", ""),
        link(1, 0, 0, "P9", &own, ""),
    ];
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.sections, vec![(0, "Title 1".to_string()), (1, "Groceries, Lists".to_string()), (2, "Title 2".to_string())]);
    assert_eq!(c.report.titles_unnamed, 1);
    assert_eq!(c.links.len(), 1);
    assert_eq!((c.links[0].from, c.links[0].to), (0, 2));
    assert_eq!(c.links[0].area, Rect { x: 100, y: 200, w: 300, h: 80 });
    assert_eq!(c.weblinks.len(), 1);
    assert_eq!(c.weblinks[0].address, "https://example.com/a,b");
    let left = &c.report.links_left_out;
    assert_eq!(left.values().sum::<usize>(), 5, "{left:?}");
}

#[test]
fn a_template_of_the_owners_own_is_read_by_the_cores_picture_reader() {
    // a 1404 x 1872 gray PNG with a dark square, as the tablet keeps a custom template's background
    let mut px = vec![255u8; 1404 * 1872];
    for y in 500..700 {
        px[y * 1404 + 300..y * 1404 + 500].fill(20);
    }
    let dir = std::env::temp_dir().join(format!("noteimport-png-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.png");
    assert_eq!(bgimage_write_png(&path.to_string_lossy(), &BgPicture { px, w: 1404, h: 1872, ch: 1 }), 0);
    let png = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut n = TNote::new("N6");
    n.pages.push(TPage { style: "user_squares".into(), background_png: Some(png), id: "P1".into(), ..Default::default() });
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1404, h: 1872, dpi: 300.0 });
    let pic = c.pages[0].picture.as_ref().expect("the template's picture");
    assert_eq!((pic.w, pic.h), (1404, 1872));
    assert!(pic.px[600 * 1404 + 400] < 40 && pic.px[100 * 1404 + 100] > 240);
}

#[test]
fn damaged_files_are_refused_and_damaged_records_counted() {
    let bytes = two_pages().bytes();
    let cut = &bytes[..bytes.len() - 100];
    assert!(note::parse(cut).unwrap_err().0.contains("cut short"));
    // a record whose counts disagree is left out and counted
    let mut n = TNote::new("N5");
    n.pages.push(TPage { strokes: vec![TStroke::new(PEN_INK, 600, line(1.0, 1.0, 50.0, 50.0, 4)), TStroke::new(PEN_INK, 600, line(1.0, 1.0, 50.0, 50.0, 4))], id: "P1".into(), ..Default::default() });
    let mut bytes = n.bytes();
    // the second record's second count (k before its pressures): find the first record's length and step over it
    let f = note::parse(&bytes).unwrap();
    let tp = f.pages[0].meta.num("TOTALPATH").unwrap() as usize + 4;
    let first = u32::from_le_bytes(bytes[tp + 4..tp + 8].try_into().unwrap()) as usize;
    let second = tp + 8 + first + 4;
    let k_at = second + 212 + 4 + 4 * 8;
    assert_eq!(u32::from_le_bytes(bytes[k_at..k_at + 4].try_into().unwrap()), 4);
    bytes[k_at] = 5;
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!((c.pages[0].page.strokes.len(), c.report.unreadable_records), (1, 1));
}

// ---- a file that is not what the tablet writes ----

#[test]
fn metadata_parses_in_time_linear_in_its_length() {
    // a block of "<a:" with no '>' made every '<' scan to its end: 2 MB took minutes
    let block = b"<a:".repeat(700_000);
    let t = std::time::Instant::now();
    let m = note::Meta::parse(&block);
    assert!(m.0.is_empty());
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
    // a key that crosses a line is no key, so the scan that skips ahead misses nothing a line holds
    let m = note::Meta::parse(b"<a:xx<bb\nc:v><d:1>");
    assert_eq!(m.0, vec![("d".to_string(), "1".to_string())]);
}

/// "note" + signature, the blocks given (each written as a u32 length and its bytes, at the offsets returned),
/// then the footer `footer(offsets)` and "tail".
fn raw_note(blocks: &[Vec<u8>], footer: impl Fn(&[u32]) -> String) -> Vec<u8> {
    let mut d = b"noteSN_FILE_VER_20260016".to_vec();
    let mut at = Vec::new();
    for b in blocks {
        at.push(d.len() as u32);
        d.extend_from_slice(&(b.len() as u32).to_le_bytes());
        d.extend_from_slice(b);
    }
    let f = footer(&at);
    let fa = d.len() as u32;
    d.extend_from_slice(&(f.len() as u32).to_le_bytes());
    d.extend_from_slice(f.as_bytes());
    d.extend_from_slice(b"tail");
    d.extend_from_slice(&fa.to_le_bytes());
    d
}

#[test]
fn one_block_named_by_every_page_and_layer_is_refused_without_reading_it_again_and_again() {
    // block 1 (the second, at a known offset): a page whose five layers are itself, and a long value
    let header = b"<FILE_TYPE:NOTE><APPLY_EQUIPMENT:N5>".to_vec();
    let a = 24 + 4 + header.len() as u32;
    let mut page = format!("<MAINLAYER:{a}><LAYER1:{a}><LAYER2:{a}><LAYER3:{a}><BGLAYER:{a}><X:").into_bytes();
    page.extend(std::iter::repeat_n(b'x', 200_000));
    page.push(b'>');
    let d = raw_note(&[header, page], |at| {
        assert_eq!(at[1], a);
        let mut f = format!("<FILE_FEATURE:{}>", at[0]);
        for n in 1..=2000 {
            f.push_str(&format!("<PAGE{n}:{a}>"));
        }
        f
    });
    // 12,000 uses of a 200 KB block: refused once the metadata passes its budget, long before 2.4 GB of copies
    let t = std::time::Instant::now();
    let e = note::parse(&d).unwrap_err();
    assert!(e.0.contains("more metadata than a notebook holds"), "{e}");
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn two_pages_naming_one_block_of_strokes_are_refused() {
    let mut n = TNote::new("N5");
    n.pages.push(TPage { strokes: vec![TStroke::new(PEN_INK, 600, line(1.0, 1.0, 50.0, 50.0, 4))], id: "P1".into(), ..Default::default() });
    n.pages.push(TPage { id: "P2".into(), path_of: Some(0), ..Default::default() });
    let e = note::parse(&n.bytes()).unwrap_err();
    assert!(e.0.contains("two pages name one block of strokes"), "{e}");
}

#[test]
fn titles_keywords_and_links_are_read_up_to_their_caps() {
    let mut n = TNote::new("N5");
    n.pages.push(TPage { id: "P1".into(), ..Default::default() });
    n.keywords = (0..note::NOTE_MAX_MARKS + 1).map(|k| (1, format!("word {k}"))).collect();
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    assert_eq!((f.keywords.len(), f.marks_left_out), (note::NOTE_MAX_MARKS, 1));
    let t = std::time::Instant::now();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
    // as many as the name's 95 bytes hold, in their order; the rest counted
    assert!(c.sections[0].1.len() <= 95 && c.sections[0].1.starts_with("word 0, word 1, "));
    assert_eq!(c.report.keywords + c.report.keywords_unused, note::NOTE_MAX_MARKS);
    assert_eq!(c.report.keywords, c.sections[0].1.split(", ").count());
    assert_eq!(c.report.marks_left_out, 1);
}

#[test]
fn web_links_past_what_the_core_keeps_are_left_out_and_counted() {
    let mut n = TNote::new("N5");
    n.pages.push(TPage { id: "P1".into(), ..Default::default() });
    n.links = (0..257)
        .map(|k| TLink { page: 1, kind: 4, inout: 0, rect: (10, 10 + k, 100, 5), page_id: String::new(), file_id: "none".into(), url: format!("https://example.com/{k}"), rect_text: None })
        .collect();
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.weblinks.len(), 256);
    assert_eq!(c.report.links_left_out.get("past the 256 web links a page keeps"), Some(&1));
}

#[test]
fn the_cli_check_stays_short_whatever_a_record_says() {
    // a size of 2e9 made the check mark a square 2e7 pixels a side for each point; a point far off the page
    // made its coordinates overflow
    let mut n = TNote::new("N5");
    let mut big = TStroke::new(PEN_NEEDLE, 2_000_000_000, vec![(500.0, 500.0), (510.0, 500.0)]);
    big.pressures = vec![1000, 1000];
    // (a range of 1000 units: a point 1e10 pixels down the page, past what an i32 holds)
    let mut far = TStroke::new(PEN_INK, 600, vec![(100.0, 1.0e10)]);
    far.range = Some((1000, 1000));
    n.pages.push(TPage { strokes: vec![big, far], id: "P1".into(), ..Default::default() });
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let t = std::time::Instant::now();
    let c = noteimport::convert::check_page(&f, &f.pages[0]).unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(c.made_points, 3);
}

// ---- what does not read in a file that otherwise does ----

#[test]
fn a_title_keyword_or_link_whose_block_does_not_read_is_left_out_and_the_notebook_comes_in() {
    let mut n = two_pages();
    n.titles = vec![1];
    n.keywords = vec![(2, "Kept".into())];
    // an offset past the file, an offset of 0, and a key that names no page
    n.extra_footer = "<TITLE_00010000:999999999><KEYWORD_00010001:999999999><LINKO_00010002:999999999><TITLE_00020003:0><LINKO_xx:24>".into();
    let bytes = n.bytes();
    let f = note::parse(&bytes).expect("one damaged entry leaves the rest of the notebook");
    assert_eq!((f.titles.len(), f.keywords.len(), f.links.len(), f.marks_unreadable), (1, 1, 0, 5));
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.sections, vec![(0, "Title 1".to_string()), (1, "Kept".to_string())]);
    assert_eq!(c.report.marks_unreadable, 5);
    assert!(c.report.to_string().contains("5 whose entry does not read"), "{}", c.report);
}

#[test]
fn a_page_whose_strokes_do_not_read_comes_in_without_them_and_counted() {
    let mut n = two_pages();
    n.pages[0].bad_path = true;
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.pages.len(), 2);
    assert!(c.pages[0].page.strokes.is_empty());
    assert!(c.pages[0].picture.is_some(), "its template still comes in");
    assert_eq!(c.pages[1].page.strokes.len(), 2);
    assert_eq!(c.report.unreadable_pages, 1);
}

#[test]
fn a_page_or_layer_whose_block_does_not_read_is_left_out_and_counted() {
    let mut n = two_pages();
    n.pages[1].bad_layer = true;
    // a third page whose own block lies past the file
    n.extra_footer = "<PAGE3:999999999>".into();
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    assert_eq!((f.pages.len(), f.pages_unreadable, f.layers_unreadable), (3, 1, 1));
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.pages.len(), 3);
    assert!(c.pages[2].page.strokes.is_empty() && c.pages[2].picture.is_none(), "brought in blank");
    assert_eq!(c.pages[1].page.strokes.len(), 2, "the page with a damaged layer keeps its strokes");
    assert_eq!((c.report.pages_unreadable, c.report.layers_unreadable), (1, 1));
    assert!(c.report.templates_left_out.is_empty(), "each counted once: {:?}", c.report.templates_left_out);
}

#[test]
fn a_page_or_strokes_value_that_is_no_number_is_counted_and_the_pages_keep_their_places() {
    // page 2's strokes value is no number; page 3's value is no offset and page 4's lies past the file: each page
    // comes in (blank, or without its strokes), counted, and none moves to another page's place
    let mut n2 = two_pages();
    n2.pages[1].path_text = Some("12x".into());
    n2.extra_footer = "<PAGE3:12x><PAGE4:999999999>".into();
    let bytes2 = n2.bytes();
    let f2 = note::parse(&bytes2).unwrap();
    assert_eq!((f2.pages.len(), f2.pages_unreadable), (4, 2));
    let c = convert(&f2, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert!(c.pages[1].page.strokes.is_empty());
    assert_eq!((c.report.unreadable_pages, c.report.pages_unreadable), (1, 2));
}

#[test]
fn what_makes_the_whole_file_untrustworthy_still_refuses_it() {
    // the header
    let mut n = two_pages();
    n.header_at = Some(999_999_999);
    assert!(note::parse(&n.bytes()).unwrap_err().0.contains("header"));
    // the footer (a file cut short), overlapping blocks of strokes and the limits: see
    // damaged_files_are_refused_and_damaged_records_counted, two_pages_naming_one_block_of_strokes_are_refused and
    // one_block_named_by_every_page_and_layer_is_refused_without_reading_it_again_and_again
    let mut n = two_pages();
    n.pages[1].path_of = Some(0);
    assert!(note::parse(&n.bytes()).unwrap_err().0.contains("two pages name one block of strokes"));
}

#[test]
fn a_hidden_background_is_blank_and_counted() {
    let mut n = two_pages();
    n.pages[0].layerinfo = Some(r##"[{"layerId"#0,"isBackgroundLayer"#false,"isVisible"#true},{"layerId"#-1,"isBackgroundLayer"#true,"isVisible"#false}]"##.into());
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert!(c.pages[0].picture.is_none());
    assert_eq!(c.report.hidden_backgrounds, 1);
    assert!(c.report.templates_left_out.is_empty());
}

#[test]
fn a_page_id_on_two_pages_takes_its_links_to_the_first() {
    let mut n = two_pages();
    n.pages.push(TPage { id: "P2".into(), ..Default::default() });
    let own = n.file_id.clone();
    n.links = vec![TLink { page: 1, kind: 0, inout: 0, rect: (100, 200, 300, 80), page_id: "P2".into(), file_id: own, url: String::new(), rect_text: None }];
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.links.len(), 1);
    assert_eq!(c.links[0].to, 1, "pages 2 and 3 share P2: the link goes to page 2");
}

#[test]
fn a_link_area_of_huge_numbers_does_not_overflow() {
    let mut n = two_pages();
    let own = n.file_id.clone();
    n.links = vec![TLink { page: 1, kind: 0, inout: 0, rect: (0, 0, 1, 1), page_id: "P2".into(), file_id: own, url: String::new(), rect_text: Some("-1e300,0,2e300,10".into()) }];
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    assert_eq!(c.links.len(), 1);
    assert_eq!(c.links[0].area, Rect { x: 0, y: 0, w: 1920, h: 10 });
}

#[test]
fn keywords_name_a_page_as_far_as_its_95_bytes_go() {
    let mut n = two_pages();
    // twenty short ones fit (89 bytes); then two of four long ones; a repeat after that is passed over, not counted
    n.keywords = (1..=20).map(|k| (1, format!("k{k}"))).collect();
    let long = "x".repeat(40);
    n.keywords.extend((0..4).map(|k| (2, format!("{long}{k}"))));
    n.keywords.push((2, format!("{long}0")));
    n.keywords.push((2, "   ".into()));
    let bytes = n.bytes();
    let f = note::parse(&bytes).unwrap();
    let c = convert(&f, Target { w: 1920, h: 2560, dpi: 300.0 });
    let names: Vec<&str> = c.sections.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(names[0], (1..=20).map(|k| format!("k{k}")).collect::<Vec<_>>().join(", "));
    assert_eq!(names[1], format!("{long}0, {long}1"));
    assert_eq!((c.report.keywords, c.report.keywords_unused), (22, 2));
}
