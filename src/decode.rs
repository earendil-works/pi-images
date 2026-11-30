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
    /// The upright size of an image stored at `stored` (as stored for a check), and how a fit scales it.
    fn plan(self, stored: Size) -> (Size, Option<Plan>) {
        match self {
            Request::Check => (stored, None),
            Request::Fit { max_width, max_height, orientation } => {
                let source = stored.oriented(orientation);
                let target = fitted(source, max_width, max_height).oriented(orientation);
                (source, Some(Plan { target, orientation }))
            }
        }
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
    let (source, plan) = request.plan(stored);
    if reader.info().interlaced {
        // Adam7 delivers rows in passes: the image decodes whole.
        let mut pixels = vec![0; reader.output_buffer_size().ok_or(DecodeError)?];
        reader.next_frame(&mut pixels)?;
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
    let (source, plan) = request.plan(stored);
    // A check decodes every coefficient but writes the smallest pixels: 1/8 of each side.
    let wanted = plan.map_or(Size { width: 1, height: 1 }, |plan| plan.target);
    let decoded = scaled(&mut decoder, stored, wanted)?;
    let mut pixels = decoder.decode()?;
    let format = decoder.info().ok_or(DecodeError)?.pixel_format;
    let channels = match format {
        jpeg_decoder::PixelFormat::L8 => 1,
        jpeg_decoder::PixelFormat::L16 => {
            // Big-endian 16-bit gray: keep the high byte.
            let count = pixels.len() / 2;
            for index in 0..count {
                pixels[index] = pixels[index * 2];
            }
            pixels.truncate(count);
            1
        }
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::CMYK32 => {
            cmyk_to_rgb(&mut pixels);
            3
        }
    };
    Ok(Decoded { source, image: whole(pixels, decoded, channels, plan)? })
}

/// Sets `decoder` to the smallest DCT scaling (1/8 to 8/8 of each side) at least `wanted` on both sides, and returns
/// the size it decodes to. `jpeg-decoder` picks a scale once either side is large enough, so the scale is chosen here
/// and asked for by its exact size; where that would still undershoot (tiny sides round alike), it decodes in full.
fn scaled(decoder: &mut jpeg_decoder::Decoder<Cursor<&[u8]>>, stored: Size, wanted: Size) -> Result<Size, DecodeError> {
    let side = |length: u32, eighths: u32| (length * eighths - 1) / 8 + 1;
    let eighths = [1, 2, 4, 8]
        .into_iter()
        .find(|&eighths| side(stored.width, eighths) >= wanted.width && side(stored.height, eighths) >= wanted.height)
        .unwrap_or(8);
    let ask = Size { width: side(stored.width, eighths), height: side(stored.height, eighths) };
    let (width, height) = decoder.scale(ask.width as u16, ask.height as u16)?;
    let size = Size { width: width as u32, height: height as u32 };
    if size.width >= wanted.width && size.height >= wanted.height {
        return Ok(size);
    }
    let (width, height) = decoder.scale(stored.width as u16, stored.height as u16)?;
    Ok(Size { width: width as u32, height: height as u32 })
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
    let (source, plan) = request.plan(stored);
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
    let (source, plan) = request.plan(stored);
    Ok(Decoded { source, image: whole(pixels, stored, channels, plan)? })
}

fn bmp(bytes: &[u8], request: Request) -> Result<Decoded, DecodeError> {
    let decoder = image::codecs::bmp::BmpDecoder::new(Cursor::new(bytes))?;
    let (width, height) = decoder.dimensions();
    let stored = Size { width, height };
    let channels = decoder.color_type().channel_count() as usize;
    let mut pixels = vec![0; usize::try_from(decoder.total_bytes()).map_err(|_| DecodeError)?];
    decoder.read_image(&mut pixels)?;
    let (source, plan) = request.plan(stored);
    Ok(Decoded { source, image: whole(pixels, stored, channels, plan)? })
}

/// The image `shrink` makes of `image`: `size`, by the same area filter.
pub fn shrink(image: &Image, size: Size) -> Option<Image> {
    area::scale(&image.pixels, image.size, image.channels, size, 1)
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
