//! The layers' bitmaps (protocol RATTA_RLE): runs of (colour code, length) byte pairs over the page's pixels,
//! row by row from the top left (README.md, Bitmaps).
//!
//! A length byte below 0x80 is a run of length + 1. 0xff is a run of 0x4000 pixels (0x400 in a white page's
//! background). A byte with its top bit set is the high part of a longer run: with the next pair of the same
//! colour the run is 1 + that pair's length + ((high & 0x7f) + 1) * 128; followed by another colour, it is
//! ((high & 0x7f) + 1) * 128 on its own. One left at the end fills the page by the largest power-of-two share
//! of it that fits.

/// A pixel no layer drew (the code for "background"): transparent.
pub const CODE_TRANSPARENT: u8 = 0x62;

/// The codes of `data` for a w x h page, or None when the runs do not make exactly w x h pixels.
pub fn decode(data: &[u8], w: usize, h: usize, white_page: bool) -> Option<Vec<u8>> {
    let total = w.checked_mul(h)?;
    let mut out: Vec<u8> = Vec::with_capacity(total);
    let put = |out: &mut Vec<u8>, c: u8, n: usize| -> bool {
        if out.len() + n > total {
            return false;
        }
        out.resize(out.len() + n, c);
        true
    };
    let mut held: Option<(u8, u8)> = None;
    let mut i = 0;
    while i + 1 < data.len() {
        let (c, n) = (data[i], data[i + 1]);
        i += 2;
        if let Some((hc, hn)) = held.take() {
            let high = (((hn & 0x7f) as usize) + 1) << 7;
            if c == hc {
                if !put(&mut out, c, 1 + n as usize + high) {
                    return None;
                }
                continue;
            }
            if !put(&mut out, hc, high) {
                return None;
            }
        }
        let ok = if n == 0xff {
            put(&mut out, c, if white_page { 0x400 } else { 0x4000 })
        } else if n & 0x80 != 0 {
            held = Some((c, n));
            true
        } else {
            put(&mut out, c, n as usize + 1)
        };
        if !ok {
            return None;
        }
    }
    if let Some((hc, hn)) = held {
        let gap = total - out.len();
        let fill = (0..8).rev().map(|s| (((hn & 0x7f) as usize) + 1) << s).find(|&l| l <= gap);
        if let Some(l) = fill {
            put(&mut out, hc, l);
        }
    }
    (out.len() == total).then_some(out)
}

/// The gray a code shows, or None for a transparent pixel. Files of signature 20230015 and later (`gray_levels`)
/// name their grays by their own level and keep any other level as the pixel's own (antialiased edges); the
/// earlier ones have codes for four grays only.
pub fn tone(code: u8, gray_levels: bool) -> Option<u8> {
    Some(match code {
        CODE_TRANSPARENT => return None,
        0x61 | 0x66 => 0x00, // black, a marker's black
        0x65 => 0xff,        // white
        _ if gray_levels => match code {
            0x9d | 0x9e => 0x9d, // dark gray, a marker's dark gray
            0xc9 | 0xca => 0xc9, // gray, a marker's gray
            0x63 => 0x30,        // the earlier files' dark gray, as these files keep it
            0x64 => 0x50,        // and their gray
            other => other,
        },
        0x63 | 0x67 => 0x9d,
        0x64 | 0x68 => 0xc9,
        other => other,
    })
}

/// A layer's codes as gray over white (a page's picture).
pub fn to_gray(codes: &[u8], gray_levels: bool) -> Vec<u8> {
    codes.iter().map(|&c| tone(c, gray_levels).unwrap_or(0xff)).collect()
}

/// `top` drawn over `under` (both codes of one page): the gray of each pixel `top` drew, else `under`'s.
pub fn over(top: &[u8], under: &mut [u8], gray_levels: bool) {
    for (t, u) in top.iter().zip(under.iter_mut()) {
        if let Some(g) = tone(*t, gray_levels) {
            *u = g;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_runs_long_runs_and_the_special_length() {
        // 3 black, then a long white run: high 0x81 ((1 + 1) * 128 = 256) with the next pair's 4: 1 + 4 + 256
        let d = [0x61, 2, 0x65, 0x81, 0x65, 4];
        let px = decode(&d, 264, 1, false).unwrap();
        assert_eq!(&px[..3], &[0x61; 3]);
        assert!(px[3..].iter().all(|&c| c == 0x65));
        // a held run followed by another colour stands alone
        let d = [0x61, 0x80, 0x65, 0];
        let px = decode(&d, 129, 1, false).unwrap();
        assert_eq!(px.iter().filter(|&&c| c == 0x61).count(), 128);
        // 0xff: 0x4000, or 0x400 on a white page's background
        assert_eq!(decode(&[0x62, 0xff], 0x4000, 1, false).unwrap().len(), 0x4000);
        assert_eq!(decode(&[0x62, 0xff], 0x400, 1, true).unwrap().len(), 0x400);
    }

    #[test]
    fn a_run_left_at_the_end_fills_the_page_and_a_wrong_size_is_refused() {
        // held 0x83: (3 + 1) * 128 = 512, shifted down until it fits the 100 left: 64
        let px = decode(&[0x61, 35, 0x62, 0x83], 100, 1, false).unwrap();
        assert_eq!(px.iter().filter(|&&c| c == 0x62).count(), 64);
        assert!(decode(&[0x61, 9], 11, 1, false).is_none());
        assert!(decode(&[0x61, 9], 9, 1, false).is_none());
    }

    #[test]
    fn grays_by_the_files_age() {
        assert_eq!(tone(0x62, true), None);
        assert_eq!(tone(0x9d, true), Some(0x9d));
        assert_eq!(tone(0x63, false), Some(0x9d));
        assert_eq!(tone(0x63, true), Some(0x30));
        assert_eq!(tone(0x7f, true), Some(0x7f));
    }
}
