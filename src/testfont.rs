//! A two-glyph TrueType font: empty .notdef and a solid rectangle at U+E000.

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn checksum(padded: &[u8]) -> u32 {
    let (words, remainder) = padded.as_chunks::<4>();
    assert!(remainder.is_empty());
    words
        .iter()
        .fold(0, |sum, &word| sum.wrapping_add(u32::from_be_bytes(word)))
}

fn names() -> Vec<u8> {
    let strings = [
        "Box",
        "Regular",
        "Box-1",
        "Box Regular",
        "Version 1.0",
        "Box-Regular",
    ];
    let mut table = words(&[0, strings.len() as u16, 6 + 12 * strings.len() as u16]);
    let mut storage = Vec::new();
    for (i, name) in strings.iter().enumerate() {
        let offset = storage.len() as u16;
        storage.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
        let length = storage.len() as u16 - offset;
        table.extend(words(&[3, 1, 0x409, i as u16 + 1, length, offset]));
    }
    table.extend(storage);
    table
}

/// Dimensions and advance are in font units (1000 per em).
pub(crate) fn rectangle(width: u16, height: u16, advance: u16) -> Vec<u8> {
    assert!(
        width > 0 && width <= advance && advance <= i16::MAX as u16 && (1..=800).contains(&height)
    );
    let head = words(&[
        1, 0, 1, 0, 0, 0, // version, revision, checksum adjustment
        0x5f0f, 0x3cf5, 3, 1000, // magic, flags, units per em
        0, 0, 0, 0, 0, 0, 0, 0, // timestamps
        0, 0, width, height, // bounds
        0, 8, 2, 0, 0, // style, ppem, direction, short loca, format
    ]);
    let hhea = words(&[
        1,
        0,
        800,
        (-200i16) as u16,
        0, // version, ascent, descent, line gap
        advance,
        0,
        advance - width,
        width, // max advance, bearings, extent
        1,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        2, // upright caret, reserved, format, two long metrics
    ]);
    let cmap = words(&[
        0, 1, 3, 1, 0, 12, // Windows Unicode BMP subtable
        4, 32, 0, 4, 4, 1, 0, // format 4, two segments
        0xe000, 0xffff, 0, 0xe000, 0xffff, // end codes, pad, start codes
        0x2001, 1, 0, 0, // deltas map U+E000 to 1 and the sentinel to 0
    ]);
    let glyf = words(&[
        1,
        0,
        0,
        width,
        height,
        3,
        0, // one contour ending at point 3, no hints
        0x0101,
        0x0101, // four on-curve points with signed 16-bit deltas
        0,
        0,
        width,
        0, // x: clockwise from bottom left
        0,
        height,
        0,
        height.wrapping_neg(), // y
    ]);
    let loca = words(&[0, 0, (glyf.len() / 2) as u16]);
    let mut post = words(&[3, 0, 0, 0, (-100i16) as u16, 50]);
    post.resize(32, 0);
    let tables = [
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", words(&[advance, 0, advance, 0])),
        (b"loca", loca),
        (
            b"maxp",
            words(&[1, 0, 2, 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
        ),
        (b"name", names()),
        (b"post", post),
    ];
    let count = tables.len() as u16;
    let selector = count.ilog2() as u16;
    let search = 16 << selector;
    let mut font = words(&[1, 0, count, search, selector, count * 16 - search]);
    font.resize(12 + 16 * tables.len(), 0);
    let mut adjustment = 0;
    for (i, (tag, data)) in tables.into_iter().enumerate() {
        let offset = font.len();
        if tag == b"head" {
            adjustment = offset + 8;
        }
        font.extend_from_slice(&data);
        font.resize(font.len().next_multiple_of(4), 0);
        let sum = checksum(&font[offset..]);
        let entry = &mut font[12 + 16 * i..];
        entry[..4].copy_from_slice(tag);
        entry[4..8].copy_from_slice(&sum.to_be_bytes());
        entry[8..12].copy_from_slice(&(offset as u32).to_be_bytes());
        entry[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
    // The head directory checksum uses zero here, unlike the whole-font sum.
    let value = 0xb1b0_afbau32.wrapping_sub(checksum(&font));
    font[adjustment..adjustment + 4].copy_from_slice(&value.to_be_bytes());
    font
}
