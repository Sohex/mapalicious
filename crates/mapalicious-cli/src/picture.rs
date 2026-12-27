//! Turning an image file into the plain RGB array the library draws.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits};
use mapalicious::{grey_levels, on_white};

use crate::Failure;
use crate::kind::{SIGNATURE, is_netcdf};

#[cfg(feature = "netcdf")]
const NETCDF: &str = "a NetCDF file, not a PNG or JPEG image";
#[cfg(not(feature = "netcdf"))]
use crate::kind::WITHOUT as NETCDF;

/// The most pixels read: room for a 21600 x 10800 world, the largest in common
/// use.
const MAX_PIXELS: u64 = 1 << 28;
/// The most the decoder may hold, and the biggest file read: enough for that
/// world in 16-bit colour with alpha, uncompressed.
const MAX_BYTES: u64 = 1 << 31;
/// 8-bit RGB, three bytes to a pixel, row-major, north at the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    /// Whether any of it was transparent, and so blended onto white.
    pub was_transparent: bool,
}

/// Reads a PNG or JPEG file, told apart by content.
///
/// # Errors
///
/// A [`Failure`] naming the file.
pub fn read(path: &Path) -> Result<Picture, Failure> {
    open(path).map(to_rgb)
}

/// As [`read`], but keeping the pixels as the file has them.
pub(crate) fn open(path: &Path) -> Result<DynamicImage, Failure> {
    let fail = |why: String| Failure::Failed(format!("{}: {why}", path.display()));
    let file = File::open(path).map_err(|e| fail(cannot(e)))?;
    let data = read_up_to(file, MAX_BYTES).map_err(fail)?;
    decode_image(&data).map_err(fail)
}

fn cannot(e: impl std::fmt::Display) -> String {
    format!("cannot read the input image: {e}")
}

/// The bytes of a picture that is no more than `limit` of them.
fn read_up_to(mut from: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    // The start first, so that a big file of something else is not read whole.
    (&mut from)
        .take(SIGNATURE)
        .read_to_end(&mut data)
        .map_err(cannot)?;
    format(&data)?;
    let mut whole = Cursor::new(std::mem::take(&mut data))
        .chain(from)
        .take(limit + 1);
    whole.read_to_end(&mut data).map_err(cannot)?;
    if data.len() as u64 > limit {
        return Err("the file is too big to read; save the image smaller".to_owned());
    }
    Ok(data)
}

fn format(data: &[u8]) -> Result<ImageFormat, String> {
    if data.is_empty() {
        return Err("the file is empty".to_owned());
    }
    match image::guess_format(data) {
        Ok(found @ (ImageFormat::Png | ImageFormat::Jpeg)) => Ok(found),
        _ if is_netcdf(data) => Err(NETCDF.to_owned()),
        _ => Err("not a PNG, JPEG or NetCDF file, or a damaged one".to_owned()),
    }
}

/// The size of a PNG or JPEG, from its header.
pub(crate) fn size(path: &Path) -> Result<(ImageFormat, u32, u32), Failure> {
    let fail = |why: String| Failure::Failed(format!("{}: {why}", path.display()));
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| fail(cannot(e)))?;
    let format = reader
        .format()
        .ok_or_else(|| fail("cannot tell what the image is".to_owned()))?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| fail(format!("the image is damaged or unsupported: {e}")))?;
    Ok((format, width, height))
}

/// Decodes the bytes of a PNG or JPEG.
///
/// # Errors
///
/// A sentence saying what is wrong with them.
pub fn decode(data: &[u8]) -> Result<Picture, String> {
    decode_image(data).map(to_rgb)
}

fn decode_image(data: &[u8]) -> Result<DynamicImage, String> {
    let format = format(data)?;
    let damaged = |e: image::ImageError| format!("the image is damaged or unsupported: {e}");
    // The decoder accepts a cut-short JPEG and makes up the rest.
    if format == ImageFormat::Jpeg && !jpeg_is_complete(data) {
        return Err("the image is damaged: the JPEG is cut short".to_owned());
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().map_err(damaged)?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    decoder.set_limits(limits).map_err(damaged)?;
    DynamicImage::from_decoder(decoder).map_err(damaged)
}

/// The alpha of each pixel in 8 bits, for a picture that has any.
pub(crate) fn alpha(image: &DynamicImage) -> Option<Vec<u8>> {
    /// From 16 bits to the nearest of 8.
    #[allow(clippy::cast_possible_truncation, reason = "at most 255")]
    fn narrow(a: u16) -> u8 {
        ((u32::from(a) + 128) / 257) as u8
    }
    match image {
        DynamicImage::ImageLumaA8(i) => Some(i.pixels().map(|p| p.0[1]).collect()),
        DynamicImage::ImageRgba8(i) => Some(i.pixels().map(|p| p.0[3]).collect()),
        DynamicImage::ImageLumaA16(i) => Some(i.pixels().map(|p| narrow(p.0[1])).collect()),
        DynamicImage::ImageRgba16(i) => Some(i.pixels().map(|p| narrow(p.0[3])).collect()),
        _ => None,
    }
}

/// Grey levels as the file has them, and the level that is white.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Grey {
    pub(crate) levels: Vec<u16>,
    pub(crate) white: u16,
}

/// Red, green and blue of each pixel as the file has them, and the level that
/// is white. Alpha is passed over.
pub(crate) fn colours(image: &DynamicImage) -> (Box<dyn Iterator<Item = [u16; 3]> + '_>, u16) {
    fn each<'a, P: image::Pixel + 'a>(
        image: &'a ImageBuffer<P, Vec<P::Subpixel>>,
        rgb: impl Fn(&[P::Subpixel]) -> [P::Subpixel; 3] + 'a,
    ) -> Box<dyn Iterator<Item = [u16; 3]> + 'a>
    where
        P::Subpixel: Into<u16>,
    {
        Box::new(
            image
                .pixels()
                .map(move |p| rgb(p.channels()).map(Into::into)),
        )
    }
    let luma = |p: &[u8]| [p[0]; 3];
    let luma16 = |p: &[u16]| [p[0]; 3];
    let rgb = |p: &[u8]| [p[0], p[1], p[2]];
    let rgb16 = |p: &[u16]| [p[0], p[1], p[2]];
    match image {
        DynamicImage::ImageLuma8(i) => (each(i, luma), 255),
        DynamicImage::ImageLumaA8(i) => (each(i, luma), 255),
        DynamicImage::ImageRgb8(i) => (each(i, rgb), 255),
        DynamicImage::ImageRgba8(i) => (each(i, rgb), 255),
        DynamicImage::ImageLuma16(i) => (each(i, luma16), u16::MAX),
        DynamicImage::ImageLumaA16(i) => (each(i, luma16), u16::MAX),
        DynamicImage::ImageRgb16(i) => (each(i, rgb16), u16::MAX),
        DynamicImage::ImageRgba16(i) => (each(i, rgb16), u16::MAX),
        // Not what a PNG or JPEG decodes to.
        _ => (Box::new(std::iter::once([0, 1, 2])), 0),
    }
}

/// The levels of a picture that is grey all over, whatever it is stored as;
/// `None` if any pixel has a colour. Alpha is passed over.
pub(crate) fn grey(image: &DynamicImage) -> Option<Grey> {
    let (colours, white) = colours(image);
    grey_levels(colours).map(|levels| Grey { levels, white })
}

fn check_size(width: u32, height: u32) -> Result<(), String> {
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!(
            "the image is {width} x {height}, more than the {MAX_PIXELS} pixels that can be \
             read; scale it down"
        ));
    }
    Ok(())
}

/// Whether a JPEG's markers lead to the one that ends it.
fn jpeg_is_complete(data: &[u8]) -> bool {
    // Past the start-of-image marker.
    let mut rest = data.get(2..).unwrap_or_default();
    while let Some(skip) = rest.iter().position(|&b| b == 0xFF) {
        rest = &rest[skip..][1..];
        match *rest {
            [0xD9, ..] => return true,
            // A stuffed or fill byte, or a marker with nothing after it.
            [0x00 | 0x01 | 0xD0..=0xD8 | 0xFF, ..] => {}
            // Any other marker starts a segment that gives its length, and
            // which may hold an end marker of its own, as a thumbnail does.
            [_, high, low, ..] => {
                let length = usize::from(u16::from_be_bytes([high, low]));
                rest = rest[1..].get(length..).unwrap_or_default();
            }
            _ => break,
        }
    }
    false
}

/// Drops to 8-bit RGB, blending anything transparent onto white.
pub(crate) fn to_rgb(image: DynamicImage) -> Picture {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let mut was_transparent = false;
    let rgb = if image.color().has_alpha() {
        let mut data = image.into_rgba8().into_raw();
        // In place, since a second copy of a big image is a lot of memory. Each
        // pixel moves down to where three bytes a pixel puts it.
        for i in 0..width * height {
            let [r, g, b, a] = [0, 1, 2, 3].map(|k| data[4 * i + k]);
            was_transparent |= a < u8::MAX;
            for (k, c) in [r, g, b].into_iter().enumerate() {
                data[3 * i + k] = on_white(c, a);
            }
        }
        data.truncate(3 * width * height);
        data.shrink_to_fit();
        data
    } else {
        image.into_rgb8().into_raw()
    };
    Picture {
        width,
        height,
        rgb,
        was_transparent,
    }
}

impl Picture {
    /// Turns a picture whose middle is at longitude `degrees` into one with 0 in
    /// the middle, blending neighbouring columns when the shift is not a whole
    /// number of them.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a column count, and a mean of two bytes"
    )]
    pub fn recentre(&mut self, degrees: f64) {
        let turns = (degrees / 360.0).rem_euclid(1.0);
        // Nothing moves, and going through a big picture takes a while.
        if turns <= 0.0 {
            return;
        }
        let shift = turns * self.width as f64;
        let whole = shift as usize % self.width;
        // For a whole number of columns this is 0, or close enough to 0 or 1
        // that the rounding below gives the pixels back unchanged.
        let part = shift - shift.floor();
        let last = self.width - 1;
        for row in self.rgb.chunks_exact_mut(3 * self.width) {
            row.rotate_right(3 * whole);
            // Each pixel takes `part` of its western neighbour, from east to
            // west so that the neighbour is still the old one.
            let wrapped: [u8; 3] = std::array::from_fn(|k| row[3 * last + k]);
            for i in (0..row.len()).rev() {
                let west = if i < 3 { wrapped[i] } else { row[i - 3] };
                let mixed = f64::from(row[i]) * (1.0 - part) + f64::from(west) * part;
                row[i] = mixed.round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use proptest::prelude::*;

    use super::*;

    fn png(width: u32, height: u32, colour: ExtendedColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        PngEncoder::new(&mut out)
            .write_image(data, width, height, colour)
            .unwrap();
        out
    }

    fn jpeg() -> Vec<u8> {
        let data: Vec<u8> = (0..32 * 16 * 3_u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out)
            .write_image(&data, 32, 16, ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    #[test]
    fn every_kind_of_png_becomes_rgb() {
        for (colour, data, want) in [
            (ExtendedColorType::L8, vec![7], [7, 7, 7]),
            (ExtendedColorType::Rgb8, vec![1, 2, 3], [1, 2, 3]),
            // 16-bit, in this machine's byte order, is scaled down.
            (
                ExtendedColorType::L16,
                0x8080_u16.to_ne_bytes().to_vec(),
                [128; 3],
            ),
            (
                ExtendedColorType::Rgb16,
                [0xFFFF_u16, 0, 0x0101]
                    .iter()
                    .flat_map(|c| c.to_ne_bytes())
                    .collect(),
                [255, 0, 1],
            ),
        ] {
            let got = decode(&png(1, 1, colour, &data)).unwrap();
            assert_eq!(got.rgb, want, "{colour:?}");
            assert!(!got.was_transparent);
        }
    }

    #[test]
    fn grey_levels_and_alpha_keep_their_16_bits() {
        let bytes = |v: &[u16]| v.iter().flat_map(|c| c.to_ne_bytes()).collect::<Vec<_>>();
        let image = |colour, data: &[u8]| decode_image(&png(2, 1, colour, data)).unwrap();
        let got = image(ExtendedColorType::L16, &bytes(&[1, 40000]));
        let want = |levels: [u16; 2], white| {
            Some(Grey {
                levels: levels.to_vec(),
                white,
            })
        };
        assert_eq!(grey(&got), want([1, 40000], u16::MAX));
        assert_eq!(alpha(&got), None);
        let got = image(ExtendedColorType::La16, &bytes(&[7, 128, 9, 385]));
        assert_eq!(grey(&got), want([7, 9], u16::MAX));
        // 128 / 257 rounds to 0, and 385 to 1.
        assert_eq!(alpha(&got), Some(vec![0, 1]));
        let got = image(
            ExtendedColorType::Rgba16,
            &bytes(&[5, 5, 5, 65535, 6, 6, 6, 129]),
        );
        assert_eq!(grey(&got), want([5, 6], u16::MAX));
        assert_eq!(alpha(&got), Some(vec![255, 1]));
        let got = image(ExtendedColorType::Rgb16, &bytes(&[5, 5, 5, 6, 6, 7]));
        assert_eq!(grey(&got), None);
        let got = image(ExtendedColorType::Rgb16, &bytes(&[5, 5, 5, 600, 600, 600]));
        assert_eq!(grey(&got), want([5, 600], u16::MAX));
        assert_eq!(
            grey(&image(ExtendedColorType::L8, &[3, 250])),
            want([3, 250], 255)
        );
        let got = image(ExtendedColorType::La8, &[3, 10, 250, 20]);
        assert_eq!(grey(&got), want([3, 250], 255));
        assert_eq!(alpha(&got), Some(vec![10, 20]));
        let got = image(ExtendedColorType::Rgb8, &[3, 3, 3, 4, 4, 4]);
        assert_eq!(grey(&got), want([3, 4], 255));
        let got = image(ExtendedColorType::Rgba8, &[3, 3, 3, 10, 4, 5, 4, 20]);
        assert_eq!(grey(&got), None);
        assert_eq!(alpha(&got), Some(vec![10, 20]));
        for coloured in [[2, 1, 1], [1, 2, 1], [1, 1, 2]] {
            let data = [coloured, [9, 9, 9]].concat();
            assert_eq!(grey(&image(ExtendedColorType::Rgb8, &data)), None);
        }
    }

    #[test]
    fn transparency_is_blended_onto_white() {
        // Opaque, clear and half clear.
        let data = [10, 20, 30, 255, 10, 20, 30, 0, 0, 100, 255, 128];
        let got = decode(&png(3, 1, ExtendedColorType::Rgba8, &data)).unwrap();
        // 0 * 128/255 + 255 * 127/255 = 127; 100 gives 177.2.
        assert_eq!(got.rgb, [10, 20, 30, 255, 255, 255, 127, 177, 255]);
        assert!(got.was_transparent);
        assert_eq!((got.width, got.height), (3, 1));

        let grey = decode(&png(1, 1, ExtendedColorType::La8, &[0, 0])).unwrap();
        assert_eq!((grey.rgb, grey.was_transparent), (vec![255; 3], true));
        let solid = decode(&png(1, 1, ExtendedColorType::Rgba8, &[1, 2, 3, 255])).unwrap();
        assert!(!solid.was_transparent);
    }

    /// A palette PNG, 2 x 1: red and a clear blue. Written out by hand, since the
    /// encoder cannot.
    const PALETTE: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 3,
        0, 0, 0, 195, 252, 143, 184, 0, 0, 0, 6, 80, 76, 84, 69, 255, 0, 0, 0, 0, 255, 108, 161,
        253, 142, 0, 0, 0, 2, 116, 82, 78, 83, 255, 0, 229, 183, 48, 74, 0, 0, 0, 11, 73, 68, 65,
        84, 120, 156, 99, 96, 96, 4, 0, 0, 4, 0, 2, 191, 122, 63, 74, 0, 0, 0, 0, 73, 69, 78, 68,
        174, 66, 96, 130,
    ];

    #[test]
    fn a_palette_is_expanded_with_its_transparency() {
        let got = decode(PALETTE).unwrap();
        assert_eq!(got.rgb, [255, 0, 0, 255, 255, 255]);
        assert!(got.was_transparent);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        for (data, want) in [
            (&b""[..], "empty"),
            (b"a map of the world", "not a PNG, JPEG or NetCDF"),
            (b"GIF89a\x01\x00\x01\x00", "not a PNG, JPEG or NetCDF"),
            // What is not looked into first, such as a pipe, is told too.
            (b"CDF\x01\x00\x00\x00\x00", "a NetCDF file"),
        ] {
            let got = decode(data).unwrap_err();
            assert!(got.contains(want), "{got}");
        }
    }

    #[test]
    fn a_cut_short_picture_is_refused() {
        let pixels = vec![5; 64 * 32 * 3];
        let png = png(64, 32, ExtendedColorType::Rgb8, &pixels);
        for data in [png, jpeg()] {
            assert!(decode(&data).is_ok());
            for length in [data.len() / 2, data.len() * 3 / 4, 20] {
                let got = decode(&data[..length]).unwrap_err();
                assert!(got.contains("damaged"), "{length} of {}: {got}", data.len());
            }
        }
    }

    #[test]
    fn only_a_file_within_the_limit_is_read() {
        let data = PALETTE;
        let limit = data.len() as u64;
        assert_eq!(read_up_to(data, limit).unwrap(), data);
        assert_eq!(read_up_to(data, limit + 100).unwrap(), data);
        let got = read_up_to(data, limit - 1).unwrap_err();
        assert!(got.contains("too big"), "{got}");
        // Not a picture, however long, and it is not read to find out.
        let got = read_up_to(std::io::repeat(0), limit).unwrap_err();
        assert!(got.contains("not a PNG, JPEG or NetCDF"), "{got}");
    }

    #[test]
    fn a_jpeg_must_reach_its_end_marker() {
        let soi = [0xFF, 0xD8];
        for (rest, complete) in [
            (&[0xFF, 0xD9][..], true),
            (&[0xFF, 0xD9, 1, 2, 3], true),
            (&[], false),
            (&[0xFF], false),
            (&[0xD9], false),
            // Stuffed, restart and fill bytes have no length.
            (&[0xFF, 0x00, 0xFF, 0xD9], true),
            (&[0xFF, 0x01, 0xFF, 0xD9], true),
            (&[0xFF, 0xD0, 0xFF, 0xD7, 0xFF, 0xD9], true),
            (&[0xFF, 0xFF, 0xFF, 0xD9], true),
            // An end marker inside a segment does not count.
            (&[0xFF, 0xE1, 0, 4, 0xFF, 0xD9], false),
            (&[0xFF, 0xE1, 0, 4, 0xFF, 0xD9, 0xFF, 0xD9], true),
            // A length of 0x0102 skips 258 bytes, not to the marker at 3.
            (&[0xFF, 0xE1, 1, 2, 0xFF, 0xD9], false),
            (&[0xFF, 0xE1], false),
            (&[0xFF, 0xE1, 0], false),
            // A length past the end.
            (&[0xFF, 0xE1, 0xFF, 0xFF], false),
        ] {
            let data = [&soi[..], rest].concat();
            assert_eq!(jpeg_is_complete(&data), complete, "{rest:?}");
        }
        let mut long = vec![0xFF, 0xD8, 0xFF, 0xE1, 1, 2];
        long.resize(long.len() + 256, 0);
        long.extend([0xFF, 0xD9]);
        assert!(jpeg_is_complete(&long));
    }

    #[test]
    fn the_size_limit_admits_the_biggest_common_world() {
        assert!(check_size(21600, 10800).is_ok());
        assert!(check_size(1 << 14, 1 << 14).is_ok());
        assert!(check_size((1 << 14) + 1, 1 << 14).is_err());
        assert!(check_size(u32::MAX, u32::MAX).is_err());
    }

    /// Six columns, each pixel's channels `c`, `c + 1` and `c + 2` for a
    /// column's `c`, on two rows.
    fn strip(columns: [u8; 6]) -> Picture {
        let row: Vec<u8> = columns.iter().flat_map(|&c| [c, c + 1, c + 2]).collect();
        Picture {
            width: 6,
            height: 2,
            rgb: row.repeat(2),
            was_transparent: false,
        }
    }

    #[test]
    fn recentring_moves_whole_columns() {
        let start = [0, 10, 20, 30, 40, 50];
        for (degrees, want) in [
            (0.0, start),
            (360.0, start),
            // Middle at 60 east: everything belongs one column further east.
            (60.0, [50, 0, 10, 20, 30, 40]),
            (-300.0, [50, 0, 10, 20, 30, 40]),
            (-60.0, [10, 20, 30, 40, 50, 0]),
            (180.0, [30, 40, 50, 0, 10, 20]),
            (-180.0, [30, 40, 50, 0, 10, 20]),
            // A hair off a whole column is still that column.
            (59.999_999_999, [50, 0, 10, 20, 30, 40]),
            (-1e-13, start),
        ] {
            let mut got = strip(start);
            got.recentre(degrees);
            assert_eq!(got, strip(want), "{degrees}");
        }
    }

    #[test]
    fn recentring_by_part_of_a_column_blends_neighbours() {
        let start = [0, 10, 20, 30, 40, 200];
        // A quarter of a column east: three quarters of the pixel and a quarter
        // of its western neighbour.
        let mut got = strip(start);
        got.recentre(15.0);
        assert_eq!(got, strip([50, 8, 18, 28, 38, 160]));
        // And one and a half columns.
        let mut got = strip(start);
        got.recentre(90.0);
        assert_eq!(got, strip([120, 100, 5, 15, 25, 35]));
    }

    proptest! {
        #[test]
        fn any_bytes_are_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = decode(&bytes);
            for magic in [&b"\x89PNG\r\n\x1a\n"[..], b"\xff\xd8\xff"] {
                let _ = decode(&[magic, &bytes].concat());
            }
        }

        #[test]
        fn a_damaged_picture_is_read_or_refused(
            which in 0..2_usize,
            at in any::<prop::sample::Index>(),
            byte in any::<u8>(),
        ) {
            let mut data = vec![PALETTE.to_vec(), jpeg()].swap_remove(which);
            let at = at.index(data.len());
            data[at] = byte;
            let _ = decode(&data);
        }
    }
}
