//! Which way a cluster asks to be shown: as a picture or as ink (UTS #51).

/// How a grapheme cluster asks to be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// As a colour picture: it says so with U+FE0F, or its first character is one that is a picture by default.
    Picture,
    /// As ink: it says so with U+FE0E.
    Ink,
    /// It does not say.
    Either,
}

pub fn shown(cluster: &str) -> Shown {
    if cluster.is_ascii() {
        return Shown::Either;
    }
    for ch in cluster.chars() {
        match ch {
            '\u{fe0f}' => return Shown::Picture,
            '\u{fe0e}' => return Shown::Ink,
            _ => {}
        }
    }
    match cluster.chars().next() {
        Some(ch) if is_picture(ch) => Shown::Picture,
        _ => Shown::Either,
    }
}

/// Whether the character is a picture unless it is told otherwise.
pub fn is_picture(ch: char) -> bool {
    let ch = ch as u32;
    ch >= PICTURES[0].0
        && PICTURES
            .binary_search_by(|&(first, last)| {
                if last < ch {
                    std::cmp::Ordering::Less
                } else if first > ch {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
}

/// Characters that take no room and have no glyph of their own: joiners and variation selectors.
pub fn is_silent(ch: char) -> bool {
    matches!(ch, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
}

/// The property Emoji_Presentation of the Unicode Character Database 16.0.0, as inclusive ranges.
#[rustfmt::skip]
const PICTURES: &[(u32, u32)] = &[
    (0x231a, 0x231b), (0x23e9, 0x23ec), (0x23f0, 0x23f0), (0x23f3, 0x23f3), (0x25fd, 0x25fe),
    (0x2614, 0x2615), (0x2648, 0x2653), (0x267f, 0x267f), (0x2693, 0x2693), (0x26a1, 0x26a1),
    (0x26aa, 0x26ab), (0x26bd, 0x26be), (0x26c4, 0x26c5), (0x26ce, 0x26ce), (0x26d4, 0x26d4),
    (0x26ea, 0x26ea), (0x26f2, 0x26f3), (0x26f5, 0x26f5), (0x26fa, 0x26fa), (0x26fd, 0x26fd),
    (0x2705, 0x2705), (0x270a, 0x270b), (0x2728, 0x2728), (0x274c, 0x274c), (0x274e, 0x274e),
    (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797), (0x27b0, 0x27b0), (0x27bf, 0x27bf),
    (0x2b1b, 0x2b1c), (0x2b50, 0x2b50), (0x2b55, 0x2b55), (0x1f004, 0x1f004), (0x1f0cf, 0x1f0cf),
    (0x1f18e, 0x1f18e), (0x1f191, 0x1f19a), (0x1f1e6, 0x1f1ff), (0x1f201, 0x1f201), (0x1f21a, 0x1f21a),
    (0x1f22f, 0x1f22f), (0x1f232, 0x1f236), (0x1f238, 0x1f23a), (0x1f250, 0x1f251), (0x1f300, 0x1f320),
    (0x1f32d, 0x1f335), (0x1f337, 0x1f37c), (0x1f37e, 0x1f393), (0x1f3a0, 0x1f3ca), (0x1f3cf, 0x1f3d3),
    (0x1f3e0, 0x1f3f0), (0x1f3f4, 0x1f3f4), (0x1f3f8, 0x1f43e), (0x1f440, 0x1f440), (0x1f442, 0x1f4fc),
    (0x1f4ff, 0x1f53d), (0x1f54b, 0x1f54e), (0x1f550, 0x1f567), (0x1f57a, 0x1f57a), (0x1f595, 0x1f596),
    (0x1f5a4, 0x1f5a4), (0x1f5fb, 0x1f64f), (0x1f680, 0x1f6c5), (0x1f6cc, 0x1f6cc), (0x1f6d0, 0x1f6d2),
    (0x1f6d5, 0x1f6d7), (0x1f6dc, 0x1f6df), (0x1f6eb, 0x1f6ec), (0x1f6f4, 0x1f6fc), (0x1f7e0, 0x1f7eb),
    (0x1f7f0, 0x1f7f0), (0x1f90c, 0x1f93a), (0x1f93c, 0x1f945), (0x1f947, 0x1f9ff), (0x1fa70, 0x1fa7c),
    (0x1fa80, 0x1fa89), (0x1fa8f, 0x1fac6), (0x1face, 0x1fadc), (0x1fadf, 0x1fae9), (0x1faf0, 0x1faf8),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cluster_is_shown_as_it_asks() {
        for picture in [
            "😀",
            "❤\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "🇷🇴",
            "👍🏽",
            "👨\u{200d}👩\u{200d}👧",
        ] {
            assert_eq!(shown(picture), Shown::Picture, "{picture}");
        }
        assert_eq!(shown("❤\u{fe0e}"), Shown::Ink);
        assert_eq!(shown("😀\u{fe0e}"), Shown::Ink);
        for either in ["❤", "1", "©", "漢", "→", "é"] {
            assert_eq!(shown(either), Shown::Either, "{either}");
        }
        assert!(PICTURES.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }
}
