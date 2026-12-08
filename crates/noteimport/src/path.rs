//! A page's strokes: its TOTALPATH block. A u32 count of records, then each record as a u32 length and that
//! many bytes, in the order they were drawn. A record holds the pen, its colour and size, the stroke's box,
//! the digitizer's range, the points in the digitizer's units, a pressure, a lean and a flag per point, and
//! after them its state, its number on the page, the numbers of the strokes it erased and the outline the
//! tablet drew (README.md, Strokes, has the layout).

use crate::note::NoteError;

/// A record's points, and a page's records, past these are not read (a page of the tablet's own holds far
/// fewer).
pub const PATH_MAX_POINTS: usize = 1_000_000;
pub const PATH_MAX_RECORDS: usize = 100_000;

/// The pen types (the record's first u32; the tablet's own plugin interface names 10, 11, 15 and 16).
pub const PEN_PRESSURE_OLD: u32 = 1;
pub const PEN_ERASER: u32 = 3;
pub const PEN_LASSO: u32 = 4;
pub const PEN_NEEDLE: u32 = 10;
pub const PEN_MARKER: u32 = 11;
pub const PEN_CALLIGRAPHY_OLD: u32 = 14;
pub const PEN_CALLIGRAPHY: u32 = 15;
pub const PEN_INK: u32 = 16;

/// The digitizer's range on the Manta (along the page's height, then its width) and on the Nomad: 10 um a unit.
pub const MANTA_DIGITIZER: (u32, u32) = (21632, 16224);
pub const NOMAD_DIGITIZER: (u32, u32) = (15819, 11864);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathRecord {
    pub pen: u32,
    pub colour: u32,
    /// the pen's size: hundredths of a pixel of the file's page (README.md, Pens)
    pub size: u32,
    /// what the tablet took the stroke for ("others", "straightLine", "fiveStarsSignal")
    pub kind: String,
    /// the digitizer's range along the page's height and along its width (`MANTA_DIGITIZER`)
    pub range: (u32, u32),
    /// (along the page's height, along its width from its right edge), in the digitizer's units
    pub points: Vec<(u32, u32)>,
    /// 0 to 4095, one a point
    pub pressures: Vec<u16>,
    /// the pen's lean, two components in hundredths of a degree, one a point
    pub tilts: Vec<(u16, u16)>,
    /// one a point (1 in every record seen)
    pub flags: Vec<u8>,
    /// 0 for a stroke on the page; another value for one erased or deleted (README.md, Erasing)
    pub state: i32,
    /// its number on the page, from 1, which an eraser's record names
    pub number: u32,
    /// an eraser's or a lasso's record: the numbers of the strokes it took
    pub erased: Vec<u32>,
}

impl PathRecord {
    /// A stroke still on the page (not erased, not deleted).
    pub fn live(&self) -> bool {
        self.state == 0
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u32(&mut self) -> Option<u32> {
        let v = self.b.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let v = self.b.get(self.at..end)?;
        self.at = end;
        Some(v)
    }
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// One record's bytes; None when it does not read as the layout says (it is then left out and counted).
pub fn parse_record(r: &[u8]) -> Option<PathRecord> {
    let mut c = Cursor { b: r, at: 0 };
    let pen = c.u32()?;
    let colour = c.u32()?;
    let size = c.u32()?;
    c.take(36)?; // nine values that do not change between strokes (README.md)
    let kind = text(c.take(52)?);
    c.take(24)?; // the box: least x, least y, middle x, middle y, greatest x, greatest y (page pixels)
    c.take(4)?;
    let range = (c.u32()?, c.u32()?);
    c.take(52)?; // "superNoteNote"
    c.take(20)?;
    let rects = c.u32()? as usize;
    c.take(rects.checked_mul(24)?)?; // a lasso's: the screen's own areas
    let k = c.u32()? as usize;
    if k > PATH_MAX_POINTS {
        return None;
    }
    let raw = c.take(k * 8)?;
    let points = raw.chunks_exact(8).map(|p| (u32::from_le_bytes([p[0], p[1], p[2], p[3]]), u32::from_le_bytes([p[4], p[5], p[6], p[7]]))).collect();
    if c.u32()? as usize != k {
        return None;
    }
    let pressures = c.take(k * 2)?.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    if c.u32()? as usize != k {
        return None;
    }
    let tilts = c.take(k * 4)?.chunks_exact(4).map(|p| (u16::from_le_bytes([p[0], p[1]]), u16::from_le_bytes([p[2], p[3]]))).collect();
    if c.u32()? as usize != k {
        return None;
    }
    let flags = c.take(k)?.to_vec();
    // After the points: two u32, the state, one more, the stroke's number, ten more, then the list of the
    // strokes it erased. A record cut before them is a stroke on the page with no number.
    let mut rec = PathRecord { pen, colour, size, kind, range, points, pressures, tilts, flags, ..Default::default() };
    let tail = &r[c.at..];
    let at = |o: usize| tail.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    if let (Some(state), Some(number)) = (at(8), at(16)) {
        rec.state = state as i32;
        rec.number = number;
        if let Some(n) = at(60) {
            let n = n as usize;
            if n <= 1_000_000 && tail.len() >= 64 + 4 * n {
                rec.erased = (0..n).filter_map(|i| at(64 + 4 * i)).collect();
            }
        }
    }
    Some(rec)
}

/// A page's TOTALPATH block: its records, and how many did not read.
pub fn parse_totalpath(b: &[u8]) -> Result<(Vec<PathRecord>, usize), NoteError> {
    let mut c = Cursor { b, at: 0 };
    let n = c.u32().ok_or_else(|| NoteError("a page's strokes are cut short".into()))? as usize;
    if n > PATH_MAX_RECORDS {
        return Err(NoteError("a page holds more strokes than this import reads".into()));
    }
    let mut out = Vec::with_capacity(n.min(4096));
    let mut bad = 0;
    for _ in 0..n {
        let Some(len) = c.u32() else {
            bad += 1;
            break;
        };
        let Some(r) = c.take(len as usize) else {
            bad += 1;
            break;
        };
        match parse_record(r) {
            Some(rec) => out.push(rec),
            None => bad += 1,
        }
    }
    Ok((out, bad))
}
