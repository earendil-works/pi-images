// Encoding the kept image as PNG or JPEG; `None` when it cannot be encoded.

use std::io::Write;

use crate::pixels::Image;

/// `image` as PNG: RGB or RGBA, 8 bits, adaptive filtering, DEFLATE level 1. Measured on a 2000x1333 photo and a
/// screenshot: `fdeflate`'s fast path (`Compression::Fast`) took 135 and 69 ms for 4.2 and 5.0 MB, so a screenshot
/// missed the byte limit and became a lossy JPEG; level 1 takes 187 and 55 ms for 4.3 and 0.3 MB; level 6
/// (`Balanced`) 862 and 95 ms for 4.0 and 0.2 MB.
pub fn png(image: &Image) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.size.width, image.size.height);
    encoder.set_color(if image.channels == 4 { png::ColorType::Rgba } else { png::ColorType::Rgb });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_filter(png::Filter::Adaptive);
    encoder.set_deflate_compression(png::DeflateCompression::Level(1));
    let mut writer = encoder.write_header().ok()?;
    let mut stream = writer.stream_writer().ok()?;
    stream.write_all(&image.pixels).ok()?;
    stream.finish().ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// `image` as baseline JPEG at `quality` (1 to 100), 4:2:0; an alpha channel is ignored. JPEG's sides end at 65,535.
pub fn jpeg(image: &Image, quality: u8) -> Option<Vec<u8>> {
    let width = u16::try_from(image.size.width).ok()?;
    let height = u16::try_from(image.size.height).ok()?;
    let color = if image.channels == 4 { jpeg_encoder::ColorType::Rgba } else { jpeg_encoder::ColorType::Rgb };
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    // `jpeg-encoder` defaults to 4:4:4; 4:2:0 is what cameras and other encoders write, and smaller.
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    encoder.encode(&image.pixels, width, height, color).ok()?;
    Some(out)
}
