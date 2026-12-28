//! Pictures as the programs of Windows hand them on that know no PNG file (D-0072): a bitmap with a header and without a
//! file around it.
use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Transformations};
use std::io::Cursor;

/// How long the header is that names the bits of each colour and says that they are sRGB, `BITMAPV5HEADER`.
const HEADER: u32 = 124;

/// The bitmap (`CF_DIBV5`) of the picture in a PNG file: from its last line up, four bytes to a pixel, which are blue,
/// green, red and how opaque it is.
pub(super) fn from_png(file: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = Decoder::new(Cursor::new(file));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let about = reader.next_frame(&mut pixels).ok()?;
    let (width, height) = (about.width, about.height);
    let size = width.checked_mul(height)?.checked_mul(4)?;
    let mut header = [0; HEADER as usize / 4];
    // One plane of 32 bits to a pixel.
    header[..6].copy_from_slice(&[HEADER, width, height, 1 | 32 << 16, BITFIELDS, size]);
    header[10..15].copy_from_slice(&[0xff_0000, 0xff00, 0xff, 0xff00_0000, SRGB]);
    header[27] = IMAGES;
    let mut bitmap = Vec::with_capacity(HEADER as usize + size as usize);
    bitmap.extend(header.iter().flat_map(|word: &u32| word.to_le_bytes()));
    for line in pixels.chunks_exact(about.line_size).rev() {
        match about.color_type {
            ColorType::GrayscaleAlpha => {
                bitmap.extend(line.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]));
            }
            ColorType::Rgba => {
                bitmap.extend(line.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
            }
            _ => return None,
        }
    }
    Some(bitmap)
}

/// `BI_BITFIELDS`: the header says which bits of a pixel are what.
const BITFIELDS: u32 = 3;
/// `LCS_sRGB`, and `LCS_GM_IMAGES` for what the colours are to be kept like.
const SRGB: u32 = u32::from_be_bytes(*b"sRGB");
const IMAGES: u32 = 4;

/// The PNG file of a picture that is there from its first line down, four bytes to a pixel: blue, green, red and one that
/// says nothing.
pub(super) fn to_png(width: u32, height: u32, pixels: &[u8]) -> Option<Vec<u8>> {
    let colours = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]);
    let colours: Vec<_> = colours.collect();
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, width, height);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&colours).ok()?;
    writer.finish().ok()?;
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(
        kind: ColorType,
        depth: BitDepth,
        (width, height): (u32, u32),
        bytes: &[u8],
    ) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = Encoder::new(&mut file, width, height);
        encoder.set_color(kind);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(bytes).unwrap();
        writer.finish().unwrap();
        file
    }

    #[test]
    fn a_program_that_knows_only_bitmaps_has_the_picture_the_right_way_up_and_as_opaque() {
        // Two lines of three.
        let rgba: Vec<_> = (1..=24).collect();
        let bitmap = from_png(&file(ColorType::Rgba, BitDepth::Eight, (3, 2), &rgba)).unwrap();
        let (header, pixels) = bitmap.split_at(124);
        let word = |at: usize| u32::from_le_bytes(*header[at..].first_chunk().unwrap());
        assert_eq!([word(0), word(4), word(8), word(20)], [124, 3, 2, 24]);
        assert_eq!((word(12), word(16)), (1 | 32 << 16, 3));
        assert_eq!(
            [word(40), word(44), word(48), word(52)],
            [0xff_0000, 0xff00, 0xff, 0xff00_0000]
        );
        assert_eq!((word(56), word(108)), (0x7352_4742, 4));
        let below = [15, 14, 13, 16, 19, 18, 17, 20, 23, 22, 21, 24];
        let above = [3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12];
        assert_eq!(pixels, [below, above].concat());
    }

    #[test]
    fn every_kind_of_png_becomes_a_bitmap() {
        let one = |kind, depth, bytes: &[u8]| {
            let bitmap = from_png(&file(kind, depth, (1, 1), bytes)).unwrap();
            <[u8; 4]>::try_from(&bitmap[124..]).unwrap()
        };
        assert_eq!(
            one(ColorType::Rgb, BitDepth::Eight, &[1, 2, 3]),
            [3, 2, 1, 255]
        );
        assert_eq!(one(ColorType::Grayscale, BitDepth::One, &[0x80]), [255; 4]);
        assert_eq!(
            one(ColorType::GrayscaleAlpha, BitDepth::Eight, &[7, 9]),
            [7, 7, 7, 9]
        );
        let wide = [1, 0, 2, 0, 3, 0, 4, 0];
        assert_eq!(one(ColorType::Rgba, BitDepth::Sixteen, &wide), [3, 2, 1, 4]);
        assert_eq!(from_png(b"\x89PNG\r\n\x1a\n"), None);
    }

    #[test]
    fn a_bitmap_becomes_a_png_of_the_same_colours() {
        let bgrx = [1, 2, 3, 0, 4, 5, 6, 0];
        let file = to_png(1, 2, &bgrx).unwrap();
        assert_eq!(super::super::whole_png(&file), Some(&file[..]));
        assert_eq!(
            from_png(&file).unwrap()[124..],
            [4, 5, 6, 255, 1, 2, 3, 255]
        );
        assert_eq!(to_png(2, 2, &bgrx), None);
    }
}
