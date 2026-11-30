// Decoding every format: to check an image (decode it all, keep nothing) or to fit it (decode it into the area filter,
// keep the upright result). PNG streams its rows into the filter and JPEG decodes at a reduced size (DCT scaling);
// GIF, WebP, BMP and interlaced PNG have no row output, so they decode whole first.

use std::io::Cursor;

use image::ImageDecoder;

use crate::area::{self, Area};
use crate::pixels::{fitted, Image, Size};
use crate::sniff::{sniff, Format};

/// What to decode for.
#[derive(Clone, Copy)]
pub enum Request {
    /// Decode everything, keep nothing.
    Check,
    /// Decode into the largest size within `max_width` x `max_height` once turned upright by `orientation`.
    Fit { max_width: u32, max_height: u32, orientation: u32 },
}

/// A decoded image: its upright size (as stored for a check), and for a fit the fitted image.
pub struct Decoded {
    pub source: Size,
    pub image: Option<Image>,
}

/// The bytes do not decode; the host only learns that (the ABI answers -1), so no message is kept.
#[derive(Debug)]
pub struct DecodeError;

impl<E: std::error::Error> From<E> for DecodeError {
    fn from(_: E) -> DecodeError {
        DecodeError
    }
}

/// `bytes` decoded for `request`.
pub fn decode(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    match sniff(bytes) {
        Some(Format::Png) => png(bytes, request),
        Some(Format::Jpeg) => jpeg(bytes, request),
        Some(Format::Gif) => gif(bytes, request),
        Some(Format::Webp) => webp(bytes, request),
        Some(Format::Bmp) => bmp(bytes, request),
        None => Err(DecodeError),
    }
}

/// How an image of a stored size is fitted: the target size before orientation.
#[derive(Clone, Copy)]
struct Plan {
    target: Size,
    orientation: u32,
}

impl Request {
    /// The upright size of an image stored at `stored` (as stored for a check), and how a fit scales it. An image
    /// with no pixels is refused: there is nothing to fit or return.
    fn plan(self, stored: Size) -> Result<(Size, Option<Plan>), DecodeError> {
        if stored.width == 0 || stored.height == 0 {
            return Err(DecodeError);
        }
        Ok(match self {
            Request::Check => (stored, None),
            Request::Fit { max_width, max_height, orientation } => {
                let source = stored.oriented(orientation);
                let target = fitted(source, max_width, max_height).oriented(orientation);
                (source, Some(Plan { target, orientation }))
            }
        })
    }
}

/// The fitted image of a whole decoded buffer (`size`, `channels` per pixel), or none for a check.
fn whole(pixels: Vec<u8>, size: Size, channels: usize, plan: Option<Plan>) -> Result<Option<Image>, DecodeError> {
    let Some(Plan { target, orientation }) = plan else {
        return Ok(None);
    };
    let image = if target == size && orientation == 1 && channels >= 3 {
        // Already the fitted size and upright: the decoded buffer is the image, without a copy.
        Image { size, channels, pixels }
    } else {
        area::scale(&pixels, size, channels, target, orientation).ok_or(DecodeError)?
    };
    Ok(Some(image.without_opaque_alpha()))
}

fn png(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    // The module's memory ceiling is the one limit, not the decoder's default of 64 MiB.
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: usize::MAX });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let stored = Size { width: reader.info().width, height: reader.info().height };
    let channels = reader.output_color_type().0.samples();
    let (source, plan) = request.plan(stored)?;
    if reader.info().interlaced {
        // Adam7 delivers rows in passes: the image decodes whole.
        let mut pixels = vec![0; reader.output_buffer_size().ok_or(DecodeError)?];
        reader.next_frame(&mut pixels)?;
        // As on the row path: a file cut short after its last row is damaged too.
        reader.finish()?;
        return Ok(Decoded { source, image: whole(pixels, stored, channels, plan)? });
    }
    let Some(Plan { target, orientation }) = plan else {
        while reader.next_row()?.is_some() {}
        reader.finish()?;
        return Ok(Decoded { source, image: None });
    };
    let mut area = Area::new(stored, target, orientation, channels).ok_or(DecodeError)?;
    while let Some(row) = reader.next_row()? {
        area.push(row.data());
    }
    reader.finish()?;
    Ok(Decoded { source, image: Some(area.finish().without_opaque_alpha()) })
}

fn jpeg(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    decoder.read_info()?;
    let info = decoder.info().ok_or(DecodeError)?;
    let stored = Size { width: info.width as u32, height: info.height as u32 };
    let (source, plan) = request.plan(stored)?;
    // A check decodes every coefficient but writes the smallest pixels: 1/8 of each side.
    let wanted = plan.map_or(Size { width: 1, height: 1 }, |plan| plan.target);
    // Lossless JPEG has no DCT to scale.
    let lossless = info.coding_process == jpeg_decoder::CodingProcess::Lossless;
    let decoded = if lossless { stored } else { scaled(&mut decoder, stored, wanted)? };
    let mut pixels = decoder.decode()?;
    if lossless {
        // `jpeg-decoder` stores every sample of a precision other than 8 in two bytes, whatever pixel format it
        // reports (it calls 2 to 8 bits L8): those become one byte at their precision.
        let precision = sample_precision(bytes).ok_or(DecodeError)?;
        if precision != 8 {
            to_eight_bits(&mut pixels, precision);
        }
    }
    let format = decoder.info().ok_or(DecodeError)?.pixel_format;
    let channels = match format {
        jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::L16 => 1,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::CMYK32 => {
            cmyk_to_rgb(&mut pixels);
            3
        }
    };
    Ok(Decoded { source, image: whole(pixels, decoded, channels, plan)? })
}

/// Sets `decoder` to the smallest DCT scaling (1/8 to 8/8 of each side) at least `wanted` on both sides, and returns
/// the size it decodes to. `jpeg-decoder` takes the smallest scale at which *either* side reaches what is asked, so a
/// narrow image (its short side already 1 pixel at 1/8) would decode too small: the scale is chosen here, for the side
/// that needs the most, and asked for on that side alone (the other side asked for 65,535, which no smaller scale
/// reaches).
fn scaled(decoder: &mut jpeg_decoder::Decoder<Cursor<&[u8]>>, stored: Size, wanted: Size) -> Result<Size, DecodeError> {
    let side = |length: u32, eighths: u32| (length * eighths - 1) / 8 + 1;
    let needed = |length: u32, wanted: u32| [1, 2, 4, 8].into_iter().find(|&e| side(length, e) >= wanted).unwrap_or(8);
    let (by_width, by_height) = (needed(stored.width, wanted.width), needed(stored.height, wanted.height));
    let ask = if by_width >= by_height {
        (side(stored.width, by_width) as u16, u16::MAX)
    } else {
        (u16::MAX, side(stored.height, by_height) as u16)
    };
    let (width, height) = decoder.scale(ask.0, ask.1)?;
    Ok(Size { width: width as u32, height: height as u32 })
}

/// The sample precision (bits) of a JPEG's frame: its first SOF segment's precision byte.
fn sample_precision(bytes: &[u8]) -> Option<u32> {
    let mut at = 2;
    while at + 4 < bytes.len() {
        if bytes[at] != 0xff {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        // SOF0 to SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            return bytes.get(at + 4).map(|&precision| precision as u32);
        }
        at += 2 + u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
    }
    None
}

/// Two-byte samples as `jpeg-decoder` gives them (native byte order, `precision` bits used) to one byte each, in
/// place, scaled from `precision` bits to 8.
fn to_eight_bits(pixels: &mut Vec<u8>, precision: u32) {
    let max = (1u32 << precision) - 1;
    let count = pixels.len() / 2;
    for index in 0..count {
        let sample = u16::from_ne_bytes([pixels[index * 2], pixels[index * 2 + 1]]) as u32;
        pixels[index] = ((sample.min(max) * 255 + max / 2) / max) as u8;
    }
    pixels.truncate(count);
}

/// CMYK as `jpeg-decoder` gives it (ink amounts: 0 is no ink, Adobe's inversion already undone) to RGB in place, as
/// the `image` crate (Photon's decoder) converts it: each colour's remaining light times the key's.
fn cmyk_to_rgb(pixels: &mut Vec<u8>) {
    let count = pixels.len() / 4;
    for index in 0..count {
        let p = index * 4;
        let k = 255 - pixels[p + 3] as u32;
        let (c, m, y) = (255 - pixels[p] as u32, 255 - pixels[p + 1] as u32, 255 - pixels[p + 2] as u32);
        let q = index * 3;
        pixels[q] = (c * k / 255) as u8;
        pixels[q + 1] = (m * k / 255) as u8;
        pixels[q + 2] = (y * k / 255) as u8;
    }
    pixels.truncate(count * 3);
}

fn gif(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    // The module's memory ceiling is the one limit.
    options.set_memory_limit(gif::MemoryLimit::Unlimited);
    let mut decoder = options.read_info(Cursor::new(bytes))?;
    let stored = Size { width: decoder.width() as u32, height: decoder.height() as u32 };
    let frame = decoder.read_next_frame()?.ok_or(DecodeError)?;
    let (source, plan) = request.plan(stored)?;
    if plan.is_none() {
        return Ok(Decoded { source, image: None });
    }
    // The first frame on its logical screen, which is transparent where the frame does not cover it.
    let mut canvas = vec![0u8; stored.bytes(4).ok_or(DecodeError)?];
    let (left, top) = (frame.left as usize, frame.top as usize);
    let (frame_width, screen_width) = (frame.width as usize, stored.width as usize);
    let visible = frame_width.min(screen_width.saturating_sub(left));
    for y in 0..(frame.height as usize).min((stored.height as usize).saturating_sub(top)) {
        let from = y * frame_width * 4;
        let to = ((top + y) * screen_width + left) * 4;
        canvas[to..to + visible * 4].copy_from_slice(&frame.buffer[from..from + visible * 4]);
    }
    Ok(Decoded { source, image: whole(canvas, stored, 4, plan)? })
}

fn webp(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    let stored = Size { width, height };
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    // The first frame of an animation.
    let mut pixels = vec![0; decoder.output_buffer_size().ok_or(DecodeError)?];
    decoder.read_image(&mut pixels)?;
    let (source, plan) = request.plan(stored)?;
    Ok(Decoded { source, image: whole(pixels, stored, channels, plan)? })
}

fn bmp(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    let decoder = image::codecs::bmp::BmpDecoder::new(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    let stored = Size { width, height };
    let channels = decoder.color_type().channel_count() as usize;
    let mut pixels = vec![0; usize::try_from(decoder.total_bytes()).map_err(|_| DecodeError)?];
    decoder.read_image(&mut pixels)?;
    let (source, plan) = request.plan(stored)?;
    Ok(Decoded { source, image: whole(pixels, stored, channels, plan)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_cmyk_by_the_key() {
        // No ink but magenta and half yellow; then full key.
        let mut pixels = vec![0, 255, 128, 0, 0, 0, 0, 255];
        cmyk_to_rgb(&mut pixels);
        assert_eq!(pixels, vec![255, 0, 127, 0, 0, 0]);
    }

    /// A 2x2000 gray JPEG of stripes two rows high: black, white, black...
    fn tall_jpeg() -> Vec<u8> {
        let pixels: Vec<u8> = (0..2000u32).flat_map(|y| [if (y / 2) % 2 == 0 { 0 } else { 255 }; 2]).collect();
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 100).encode(&pixels, 2, 2000, jpeg_encoder::ColorType::Luma).unwrap();
        out
    }

    #[test]
    fn decodes_jpeg_in_full_when_a_scale_would_undershoot_one_side() {
        // Into 1x1000: at 1/2 and 1/4 the width rounds to 1 already, and `jpeg-decoder` picks a scale once either side
        // is large enough, so asked for 1/4 it decodes at 1/8 (1x250, the stripes blurred to gray). Decoded in full,
        // each output row is one stripe: black, white, black...
        let decoded = decode(&tall_jpeg(), Request::Fit { max_width: 4000, max_height: 1000, orientation: 1 }).unwrap();
        let image = decoded.image.unwrap();
        assert_eq!(image.size, Size { width: 1, height: 1000 });
        let rows: Vec<u8> = image.pixels.chunks(3).map(|pixel| pixel[0]).collect();
        assert!(rows[100] < 40 && rows[101] > 215 && rows[998] < 40 && rows[999] > 215, "{:?}", &rows[96..104]);
    }

    /// A gray JPEG of `width` x `height` whose pixels alternate black and white every two along its long side.
    fn striped_jpeg(width: u16, height: u16) -> Vec<u8> {
        let long = width.max(height) as usize;
        let pixels: Vec<u8> = (0..long).map(|at| if (at / 2) % 2 == 0 { 0 } else { 255 }).collect();
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 100)
            .encode(&pixels, width, height, jpeg_encoder::ColorType::Luma)
            .unwrap();
        out
    }

    /// The gray values of a fitted image, pixel by pixel.
    fn grays(image: &Image) -> Vec<u8> {
        image.pixels.chunks(image.channels).map(|pixel| pixel[0]).collect()
    }

    #[test]
    fn decodes_a_narrow_jpeg_at_full_detail_when_unscaled() {
        // A 1-pixel side reaches any request at 1/8 already; the long side decides the scale, and here it needs all.
        for (width, height) in [(1, 64), (64, 1)] {
            let fit = Request::Fit { max_width: 2000, max_height: 2000, orientation: 1 };
            let image = decode(&striped_jpeg(width, height), fit).unwrap().image.unwrap();
            assert_eq!(image.size, Size { width: width as u32, height: height as u32 });
            let values = grays(&image);
            assert!(
                values[8] < 40 && values[9] < 40 && values[10] > 215 && values[11] > 215,
                "{width}x{height}: {values:?}"
            );
        }
    }

    #[test]
    fn scales_a_narrow_jpeg_by_its_long_side() {
        // 1x64 into 1x32: the long side decodes at 1/2, so each output pixel is one two-pixel stripe, alternating.
        let fit = Request::Fit { max_width: 2000, max_height: 32, orientation: 1 };
        let image = decode(&striped_jpeg(1, 64), fit).unwrap().image.unwrap();
        assert_eq!(image.size, Size { width: 1, height: 32 });
        let values = grays(&image);
        assert!(values[4] < 40 && values[5] > 215 && values[6] < 40, "{values:?}");
    }

    #[test]
    fn refuses_an_interlaced_png_cut_short_after_its_last_row() {
        let png = include_bytes!("../fixtures/png-interlaced.png");
        assert!(decode(png, Request::Check).is_ok());
        for cut in [1, 4, 12] {
            let short = &png[..png.len() - cut];
            assert!(decode(short, Request::Check).is_err(), "check, {cut} bytes short");
            let fit = Request::Fit { max_width: 48, max_height: 32, orientation: 1 };
            assert!(decode(short, fit).is_err(), "fit, {cut} bytes short");
        }
    }

    #[test]
    fn refuses_an_image_without_pixels() {
        // A GIF with a 0x0 logical screen and a 1x1 frame.
        let gif = [
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0, 0, 0, 0, 0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0x21, 0xf9, 4, 1, 0,
            0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 1, 0x44, 0, 0x3b,
        ];
        assert!(decode(&gif, Request::Check).is_err());
        assert!(decode(&gif, Request::Fit { max_width: 10, max_height: 10, orientation: 1 }).is_err());
    }

    /// A 1x1 lossless (SOF3) gray JPEG of `precision` bits whose one sample is the predictor's start, half the range.
    fn lossless_midpoint(precision: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xc4, 0, 20, 0, 1];
        bytes.extend([0; 15]);
        bytes.push(0);
        bytes.extend([0xff, 0xc3, 0, 11, precision, 0, 1, 0, 1, 1, 1, 0x11, 0]);
        bytes.extend([0xff, 0xda, 0, 8, 1, 1, 0, 1, 0, 0, 0x7f, 0xff, 0xd9]);
        bytes
    }

    /// An 8-bit lossless (SOF3) gray JPEG of `pixels` (`width` per row), predictor 1, with a Huffman table giving every
    /// difference category a 4-bit code.
    fn lossless_jpeg(width: u16, pixels: &[u8]) -> Vec<u8> {
        let height = (pixels.len() / width as usize) as u16;
        let mut bits: Vec<bool> = Vec::new();
        for (index, &value) in pixels.iter().enumerate() {
            let (x, y) = (index % width as usize, index / width as usize);
            let predicted = match (x, y) {
                (0, 0) => 128,
                (0, _) => pixels[index - width as usize] as i32,
                _ => pixels[index - 1] as i32,
            };
            let difference = value as i32 - predicted;
            let category = 32 - difference.unsigned_abs().leading_zeros();
            bits.extend((0..4).rev().map(|bit| (category >> bit) & 1 == 1));
            let magnitude = if difference >= 0 { difference } else { difference + (1 << category) - 1 } as u32;
            bits.extend((0..category).rev().map(|bit| (magnitude >> bit) & 1 == 1));
        }
        bits.resize(bits.len().div_ceil(8) * 8, true);
        let mut scan = Vec::new();
        for byte in bits.chunks(8).map(|chunk| chunk.iter().fold(0u8, |acc, &bit| acc << 1 | bit as u8)) {
            scan.push(byte);
            if byte == 0xff {
                scan.push(0);
            }
        }
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xc4, 0, 3 + 16 + 9, 0, 0, 0, 0, 9];
        bytes.extend([0; 12]);
        bytes.extend(0..9);
        bytes.extend([0xff, 0xc3, 0, 11, 8]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([1, 1, 0x11, 0, 0xff, 0xda, 0, 8, 1, 1, 0, 1, 0, 0]);
        bytes.extend(scan);
        bytes.extend([0xff, 0xd9]);
        bytes
    }

    #[test]
    fn decodes_a_lossless_jpeg_whole_since_it_has_no_dct_to_scale() {
        // 16x16, left half black, right half white: fitted to 2x2, each output pixel one quarter, black or white.
        let pixels: Vec<u8> = (0..256).map(|index| if index % 16 < 8 { 0 } else { 255 }).collect();
        let jpeg = lossless_jpeg(16, &pixels);
        let unscaled = decode(&jpeg, Request::Fit { max_width: 16, max_height: 16, orientation: 1 }).unwrap();
        assert_eq!(grays(&unscaled.image.unwrap()), pixels);
        let fit = Request::Fit { max_width: 2, max_height: 2, orientation: 1 };
        let image = decode(&jpeg, fit).unwrap().image.unwrap();
        assert_eq!(grays(&image), vec![0, 255, 0, 255]);
    }

    #[test]
    fn reads_lossless_gray_samples_of_every_precision_at_that_precision() {
        // The midpoint, 2^(p-1) of 2^p - 1, rounded to 8 bits: 136 at 4 bits, 129 at 7, 128 from 8 up.
        for precision in 2..=16u32 {
            let fit = Request::Fit { max_width: 10, max_height: 10, orientation: 1 };
            let image = decode(&lossless_midpoint(precision as u8), fit).unwrap().image.unwrap();
            let max = (1u32 << precision) - 1;
            let expected = ((1u32 << (precision - 1)) * 255 + max / 2) / max;
            assert_eq!(grays(&image), vec![expected as u8], "{precision} bits");
        }
    }

    /// A 1x1 lossless (SOF3) RGB JPEG of `precision` bits whose samples are the predictor's start, half the range.
    fn lossless_rgb_midpoint(precision: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xc4, 0, 20, 0, 1];
        bytes.extend([0; 15]);
        bytes.push(0);
        bytes.extend([0xff, 0xc3, 0, 17, precision, 0, 1, 0, 1, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        // Three differences of 0, one bit each, padded with ones.
        bytes.extend([0xff, 0xda, 0, 12, 3, 1, 0, 2, 0, 3, 0, 1, 0, 0, 0x1f, 0xff, 0xd9]);
        bytes
    }

    #[test]
    fn reads_lossless_colour_samples_at_their_precision() {
        for (precision, expected) in [(4u8, 136u8), (8, 128), (12, 128), (16, 128)] {
            let fit = Request::Fit { max_width: 10, max_height: 10, orientation: 1 };
            let image = decode(&lossless_rgb_midpoint(precision), fit).unwrap().image.unwrap();
            assert_eq!(image.pixels[..3], [expected; 3], "{precision} bits");
        }
    }

    #[test]
    fn refuses_unknown_and_damaged_bytes() {
        assert!(decode(b"hello", Request::Check).is_err());
        assert!(decode(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", Request::Check).is_err());
        assert!(decode(&[0xff, 0xd8, 0xff, 0xe0, 0, 16], Request::Check).is_err());
        assert!(decode(b"GIF89a\x01\0", Request::Check).is_err());
        assert!(decode(b"RIFF\x04\0\0\0WEBP", Request::Check).is_err());
        assert!(decode(b"BM\0\0\0\0", Request::Check).is_err());
    }
}
