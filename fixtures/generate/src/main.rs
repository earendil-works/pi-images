// Writes the test fixtures: synthetic images in every format and variant the library decodes, and a manifest
// (`fixtures.json`) of what each must decode to. Small ones go to `<dir>/` (committed), large ones (photos, a
// screenshot, an 8192x8192 image) to `<dir>/large/` (made before tests and benches). Deterministic: a rerun writes the
// same bytes. Run: cargo run --locked --release -p generate -- fixtures

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use image::ImageEncoder;

type Rgba = [u8; 4];

const R: Rgba = [230, 30, 30, 255];
const G: Rgba = [30, 200, 60, 255];
const B: Rgba = [40, 60, 220, 255];
const W: Rgba = [245, 245, 245, 255];
const K: Rgba = [15, 15, 15, 255];
const Y: Rgba = [240, 220, 30, 255];
const CLEAR: Rgba = [0, 0, 0, 0];

/// The block grid every small fixture shows: 3x2 blocks of 16 pixels, distinct colours so any turn shows.
const GRID: [[Rgba; 3]; 2] = [[R, G, B], [W, K, Y]];
const BLOCK: u32 = 16;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: generate <fixtures dir>"));
    fs::create_dir_all(dir.join("large")).unwrap();
    let mut manifest = Vec::new();
    small(&dir, &mut manifest);
    fs::write(dir.join("fixtures.json"), format!("[\n{}\n]\n", manifest.join(",\n"))).unwrap();
    large(&dir.join("large"));
}

/// One manifest entry: the file, its format, its size, and the grid it shows (`grid` rows of RGBA per block, in the
/// image at `offset`), how far a lossy encoding may stray per channel, and `kind` (`image`, or `bomb` for one past the
/// memory ceiling).
struct Entry<'a> {
    file: &'a str,
    format: &'a str,
    size: (u32, u32),
    grid: Vec<Vec<Rgba>>,
    offset: (u32, u32),
    tolerance: u8,
    kind: &'a str,
}

impl Entry<'_> {
    fn json(&self) -> String {
        let rows: Vec<String> = self
            .grid
            .iter()
            .map(|row| {
                format!(
                    "[{}]",
                    row.iter().map(|c| format!("[{},{},{},{}]", c[0], c[1], c[2], c[3])).collect::<Vec<_>>().join(",")
                )
            })
            .collect();
        format!(
            "  {{\"file\":\"{}\",\"format\":\"{}\",\"width\":{},\"height\":{},\"block\":{},\"offset\":[{},{}],\"tolerance\":{},\"kind\":\"{}\",\"grid\":[{}]}}",
            self.file, self.format, self.size.0, self.size.1, BLOCK, self.offset.0, self.offset.1, self.tolerance, self.kind, rows.join(",")
        )
    }
}

fn write(dir: &Path, manifest: &mut Vec<String>, entry: Entry, bytes: Vec<u8>) {
    fs::write(dir.join(entry.file), bytes).unwrap();
    manifest.push(entry.json());
}

fn grid(colors: impl Fn(Rgba) -> Rgba) -> Vec<Vec<Rgba>> {
    GRID.iter().map(|row| row.iter().map(|&c| colors(c)).collect()).collect()
}

fn luma(c: Rgba) -> u8 {
    ((c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114 + 500) / 1000) as u8
}

/// The grid as pixels of `colors(block)`, `BLOCK` pixels per block.
fn pixels(grid: &[Vec<Rgba>]) -> (u32, u32, Vec<u8>) {
    let (width, height) = (grid[0].len() as u32 * BLOCK, grid.len() as u32 * BLOCK);
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            out.extend_from_slice(&grid[(y / BLOCK) as usize][(x / BLOCK) as usize]);
        }
    }
    (width, height, out)
}

/// Keeps `n` of every 4 channels.
fn channels(rgba: &[u8], n: usize) -> Vec<u8> {
    rgba.as_chunks::<4>().0.iter().flat_map(|p| p[..n].to_vec()).collect()
}

fn gray(rgba: &[u8], alpha: bool) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(
            |p| if alpha { vec![luma([p[0], p[1], p[2], 255]), p[3]] } else { vec![luma([p[0], p[1], p[2], 255])] },
        )
        .collect()
}

/// The grid with its black block transparent.
fn with_hole() -> Vec<Vec<Rgba>> {
    grid(|c| if c == K { CLEAR } else { c })
}

fn image_entry<'a>(file: &'a str, format: &'a str, grid: Vec<Vec<Rgba>>, tolerance: u8) -> Entry<'a> {
    let size = (grid[0].len() as u32 * BLOCK, grid.len() as u32 * BLOCK);
    Entry { file, format, size, grid, offset: (0, 0), tolerance, kind: "image" }
}

fn small(dir: &Path, manifest: &mut Vec<String>) {
    let plain = grid(|c| c);
    let (w, h, rgba) = pixels(&plain);
    let hole = with_hole();
    let (_, _, rgba_hole) = pixels(&hole);
    let gray_grid = grid(|c| {
        let l = luma(c);
        [l, l, l, 255]
    });
    let gray_hole = grid(|c| {
        if c == K {
            CLEAR
        } else {
            let l = luma(c);
            [l, l, l, 255]
        }
    });

    // PNG
    write(
        dir,
        manifest,
        image_entry("png-rgb.png", "png", plain.clone(), 0),
        png(w, h, png::ColorType::Rgb, png::BitDepth::Eight, &channels(&rgba, 3)),
    );
    write(
        dir,
        manifest,
        image_entry("png-rgba.png", "png", hole.clone(), 0),
        png(w, h, png::ColorType::Rgba, png::BitDepth::Eight, &rgba_hole),
    );
    write(
        dir,
        manifest,
        image_entry("png-gray.png", "png", gray_grid.clone(), 0),
        png(w, h, png::ColorType::Grayscale, png::BitDepth::Eight, &gray(&rgba, false)),
    );
    write(
        dir,
        manifest,
        image_entry("png-gray-alpha.png", "png", gray_hole.clone(), 0),
        png(w, h, png::ColorType::GrayscaleAlpha, png::BitDepth::Eight, &gray(&rgba_hole, true)),
    );
    write(dir, manifest, image_entry("png-palette.png", "png", hole.clone(), 0), palette_png(w, h, &rgba_hole));
    let sixteen: Vec<u8> = channels(&rgba, 3).iter().flat_map(|&v| [v, v]).collect();
    write(
        dir,
        manifest,
        image_entry("png-16bit.png", "png", plain.clone(), 0),
        png(w, h, png::ColorType::Rgb, png::BitDepth::Sixteen, &sixteen),
    );
    write(
        dir,
        manifest,
        image_entry("png-interlaced.png", "png", plain.clone(), 0),
        interlaced_png(w, h, &channels(&rgba, 3)),
    );
    write(dir, manifest, image_entry("png-animated.png", "png", plain.clone(), 0), animated_png(w, h, &rgba));

    // JPEG
    let jpeg_entry = |file| image_entry(file, "jpeg", plain.clone(), 48);
    write(dir, manifest, jpeg_entry("jpeg-baseline.jpg"), jpeg(w, h, &rgba, jpeg_encoder::ColorType::Rgba, |_| {}));
    write(
        dir,
        manifest,
        jpeg_entry("jpeg-444.jpg"),
        jpeg(w, h, &rgba, jpeg_encoder::ColorType::Rgba, |e| {
            e.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_4_4)
        }),
    );
    write(
        dir,
        manifest,
        jpeg_entry("jpeg-progressive.jpg"),
        jpeg(w, h, &rgba, jpeg_encoder::ColorType::Rgba, |e| e.set_progressive(true)),
    );
    write(
        dir,
        manifest,
        jpeg_entry("jpeg-restart.jpg"),
        jpeg(w, h, &rgba, jpeg_encoder::ColorType::Rgba, |e| e.set_restart_interval(1)),
    );
    write(
        dir,
        manifest,
        image_entry("jpeg-gray.jpg", "jpeg", gray_grid.clone(), 48),
        jpeg(w, h, &gray(&rgba, false), jpeg_encoder::ColorType::Luma, |_| {}),
    );
    let cmyk: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| to_cmyk([p[0], p[1], p[2]])).collect();
    write(
        dir,
        manifest,
        image_entry("jpeg-cmyk.jpg", "jpeg", plain.clone(), 48),
        jpeg(w, h, &cmyk, jpeg_encoder::ColorType::Cmyk, |_| {}),
    );

    // GIF
    write(dir, manifest, image_entry("gif-static.gif", "gif", plain.clone(), 0), gif(w, h, &[(&plain, 0, 0)]));
    write(dir, manifest, image_entry("gif-transparent.gif", "gif", hole.clone(), 0), gif(w, h, &[(&hole, 0, 0)]));
    let other = grid(|c| [255 - c[0], 255 - c[1], 255 - c[2], 255]);
    write(
        dir,
        manifest,
        image_entry("gif-animated.gif", "gif", plain.clone(), 0),
        gif(w, h, &[(&plain, 0, 0), (&other, 0, 0)]),
    );
    let offset = Entry {
        file: "gif-offset.gif",
        format: "gif",
        size: (w + 16, h + 16),
        grid: plain.clone(),
        offset: (16, 16),
        tolerance: 0,
        kind: "image",
    };
    write(dir, manifest, offset, gif(w + 16, h + 16, &[(&plain, 16, 16)]));
    let bomb = Entry {
        file: "gif-bomb.gif",
        format: "gif",
        size: (16000, 16000),
        grid: vec![vec![K]],
        offset: (0, 0),
        tolerance: 0,
        kind: "bomb",
    };
    write(dir, manifest, bomb, gif(16000, 16000, &[(&[vec![K]], 0, 0)]));

    // WebP
    write(
        dir,
        manifest,
        image_entry("webp-lossless.webp", "webp", plain.clone(), 0),
        lossless_webp(w, h, &channels(&rgba, 3), image_webp::ColorType::Rgb8),
    );
    write(
        dir,
        manifest,
        image_entry("webp-lossless-alpha.webp", "webp", hole.clone(), 0),
        lossless_webp(w, h, &rgba_hole, image_webp::ColorType::Rgba8),
    );
    write(
        dir,
        manifest,
        image_entry("webp-lossy.webp", "webp", plain.clone(), 48),
        lossy_webp(w, h, &channels(&rgba, 3), false),
    );
    write(
        dir,
        manifest,
        image_entry("webp-lossy-alpha.webp", "webp", hole.clone(), 48),
        lossy_webp(w, h, &rgba_hole, true),
    );
    let (_, _, rgba_other) = pixels(&other);
    write(
        dir,
        manifest,
        image_entry("webp-animated.webp", "webp", plain.clone(), 48),
        animated_webp(w, h, &[&rgba, &rgba_other]),
    );

    // BMP
    write(
        dir,
        manifest,
        image_entry("bmp-24.bmp", "bmp", plain.clone(), 0),
        bmp(w, h, &channels(&rgba, 3), image::ExtendedColorType::Rgb8),
    );
    write(
        dir,
        manifest,
        image_entry("bmp-32.bmp", "bmp", hole.clone(), 0),
        bmp(w, h, &rgba_hole, image::ExtendedColorType::Rgba8),
    );
    write(
        dir,
        manifest,
        image_entry("bmp-8.bmp", "bmp", gray_grid.clone(), 0),
        bmp(w, h, &gray(&rgba, false), image::ExtendedColorType::L8),
    );
    write(dir, manifest, image_entry("bmp-topdown.bmp", "bmp", plain, 0), top_down_bmp(w, h, &rgba));
}

/// Ink amounts (0 is none) for `rgb`, as print software separates it, so `RGB = (255 - c)(255 - k) / 255` returns it.
fn to_cmyk(rgb: [u8; 3]) -> [u8; 4] {
    let k = 255 - rgb.iter().copied().max().unwrap();
    if k == 255 {
        return [0, 0, 0, 255];
    }
    let ink = |v: u8| (255 - (v as u32 * 255 / (255 - k) as u32)) as u8;
    [ink(rgb[0]), ink(rgb[1]), ink(rgb[2]), k]
}

fn png(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(color);
    encoder.set_depth(depth);
    encoder.write_header().unwrap().write_image_data(data).unwrap();
    out
}

fn palette_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut colors: Vec<Rgba> = Vec::new();
    let indices: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let c = [p[0], p[1], p[2], p[3]];
            let at = colors.iter().position(|&known| known == c).unwrap_or_else(|| {
                colors.push(c);
                colors.len() - 1
            });
            at as u8
        })
        .collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>());
    encoder.set_trns(colors.iter().map(|c| c[3]).collect::<Vec<_>>());
    encoder.write_header().unwrap().write_image_data(&indices).unwrap();
    out
}

fn animated_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    let inverted: Vec<u8> =
        rgba.as_chunks::<4>().0.iter().flat_map(|p| [255 - p[0], 255 - p[1], 255 - p[2], 255]).collect();
    writer.write_image_data(&inverted).unwrap();
    writer.finish().unwrap();
    out
}

/// An Adam7-interlaced RGB PNG, which `png`'s encoder does not write: each pass's rows unfiltered, deflated together.
fn interlaced_png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    const PASSES: [(u32, u32, u32, u32); 7] =
        [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let mut raw = Vec::new();
    for (x0, y0, dx, dy) in PASSES {
        if x0 >= w || y0 >= h {
            continue;
        }
        for y in (y0..h).step_by(dy as usize) {
            raw.push(0);
            for x in (x0..w).step_by(dx as usize) {
                let at = ((y * w + x) * 3) as usize;
                raw.extend_from_slice(&rgb[at..at + 3]);
            }
        }
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    zlib.write_all(&raw).unwrap();
    let idat = zlib.finish().unwrap();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 1]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", idat), (b"IEND", Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(&data);
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    }
    out
}

fn jpeg(
    w: u32,
    h: u32,
    data: &[u8],
    color: jpeg_encoder::ColorType,
    set: impl FnOnce(&mut jpeg_encoder::Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    jpeg_quality(w, h, data, color, 95, set)
}

/// A JPEG at `quality`, 4:2:0 as cameras write them unless `set` changes it.
fn jpeg_quality(
    w: u32,
    h: u32,
    data: &[u8],
    color: jpeg_encoder::ColorType,
    quality: u8,
    set: impl FnOnce(&mut jpeg_encoder::Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    set(&mut encoder);
    encoder.encode(data, w as u16, h as u16, color).unwrap();
    out
}

/// A GIF of `frames` (a grid and its position), each with its own palette; a transparent block is the palette's
/// transparent index.
fn gif(w: u32, h: u32, frames: &[(&[Vec<Rgba>], u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut out, w as u16, h as u16, &[]).unwrap();
        for &(grid, left, top) in frames {
            let (fw, fh, rgba) = pixels(grid);
            let mut colors: Vec<Rgba> = Vec::new();
            let buffer: Vec<u8> = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    let c = [p[0], p[1], p[2], p[3]];
                    (colors.iter().position(|&known| known == c).unwrap_or_else(|| {
                        colors.push(c);
                        colors.len() - 1
                    })) as u8
                })
                .collect();
            let transparent = colors.iter().position(|c| c[3] == 0).map(|at| at as u8);
            let mut palette: Vec<u8> = colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
            // A palette of at least two colours.
            palette.resize(palette.len().max(6), 0);
            let frame = gif::Frame {
                width: fw as u16,
                height: fh as u16,
                left: left as u16,
                top: top as u16,
                buffer: buffer.into(),
                palette: Some(palette),
                transparent,
                ..gif::Frame::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
    }
    out
}

fn lossless_webp(w: u32, h: u32, data: &[u8], color: image_webp::ColorType) -> Vec<u8> {
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out).encode(data, w, h, color).unwrap();
    out
}

fn lossy_webp(w: u32, h: u32, data: &[u8], alpha: bool) -> Vec<u8> {
    let encoder = if alpha { webp::Encoder::from_rgba(data, w, h) } else { webp::Encoder::from_rgb(data, w, h) };
    encoder.encode(90.0).to_vec()
}

fn animated_webp(w: u32, h: u32, frames: &[&[u8]]) -> Vec<u8> {
    let config = webp::WebPConfig::new().unwrap();
    let mut encoder = webp::AnimEncoder::new(w, h, &config);
    for (index, frame) in frames.iter().enumerate() {
        encoder.add_frame(webp::AnimFrame::from_rgba(frame, w, h, index as i32 * 100));
    }
    encoder.encode().to_vec()
}

fn bmp(w: u32, h: u32, data: &[u8], color: image::ExtendedColorType) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut out).write_image(data, w, h, color).unwrap();
    out
}

/// A 24-bit BMP stored top-down (negative height), which `image`'s encoder does not write.
fn top_down_bmp(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = (w * 3).div_ceil(4) * 4;
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + stride * h).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(stride * h).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in 0..h {
        let mut row = Vec::new();
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            row.extend_from_slice(&[rgba[at + 2], rgba[at + 1], rgba[at]]);
        }
        row.resize(stride as usize, 0);
        out.extend_from_slice(&row);
    }
    out
}

/// Deterministic noise: xorshift.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// A photo-like RGB image: smooth light and colour gradients, shapes with edges, and grain, so it compresses like a
/// photo.
fn photo(w: u32, h: u32) -> Vec<u8> {
    let mut noise = Noise(0x9e37_79b9);
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    let (fw, fh) = (w as f32, h as f32);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / fw, y as f32 / fh);
            let light = 0.55 + 0.35 * (u * 3.1 + v * 1.7).sin() * (v * 2.3).cos();
            let disc = ((u - 0.62).powi(2) + (v - 0.4).powi(2)).sqrt() < 0.18;
            let band = ((u * 40.0 + v * 7.0).sin() > 0.92) as u32 as f32;
            let base = if disc { [0.85, 0.45, 0.2] } else { [0.35 + 0.3 * v, 0.5 + 0.2 * u, 0.65 - 0.3 * v] };
            let grain = (noise.next() % 25) as f32 - 12.0;
            for channel in base {
                let value = 255.0 * channel * light * (1.0 - 0.3 * band) + grain;
                out.push(value.clamp(0.0, 255.0) as u8);
            }
        }
    }
    out
}

/// A screenshot-like RGB image: flat bands and text-like stripes.
fn screenshot(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let band = ((y >> 5) + (x >> 7)) % 5;
            let text = (y % 32) < 14 && (x * 7 + y * 3) % 11 < 4;
            out.extend_from_slice(&if text {
                [30, 30, 40]
            } else {
                [230 - band as u8 * 20, 235 - band as u8 * 10, 240]
            });
        }
    }
    out
}

fn large(dir: &Path) {
    let photo_4000 = photo(4000, 3000);
    fs::write(
        dir.join("photo-4000x3000.jpg"),
        jpeg_quality(4000, 3000, &photo_4000, jpeg_encoder::ColorType::Rgb, 90, |_| {}),
    )
    .unwrap();
    fs::write(
        dir.join("photo-4000x3000-progressive.jpg"),
        jpeg_quality(4000, 3000, &photo_4000, jpeg_encoder::ColorType::Rgb, 90, |e| e.set_progressive(true)),
    )
    .unwrap();
    fs::write(dir.join("photo-4000x3000.webp"), lossless_webp(4000, 3000, &photo_4000, image_webp::ColorType::Rgb8))
        .unwrap();
    drop(photo_4000);
    fs::write(
        dir.join("photo-3000x2000.png"),
        png(3000, 2000, png::ColorType::Rgb, png::BitDepth::Eight, &photo(3000, 2000)),
    )
    .unwrap();
    fs::write(
        dir.join("screen-3000x2000.png"),
        png(3000, 2000, png::ColorType::Rgb, png::BitDepth::Eight, &screenshot(3000, 2000)),
    )
    .unwrap();
    fs::write(
        dir.join("photo-300x200.jpg"),
        jpeg_quality(300, 200, &photo(300, 200), jpeg_encoder::ColorType::Rgb, 85, |_| {}),
    )
    .unwrap();
    fs::write(
        dir.join("photo-300x200.png"),
        png(300, 200, png::ColorType::Rgb, png::BitDepth::Eight, &photo(300, 200)),
    )
    .unwrap();
    // Wider than JPEG allows.
    fs::write(
        dir.join("wide-70000x1.png"),
        png(70_000, 1, png::ColorType::Rgb, png::BitDepth::Eight, &vec![90; 210_000]),
    )
    .unwrap();
    // Decoded whole (interlaced), 192 MiB of RGB: the size the memory ceiling is set for.
    fs::write(dir.join("gradient-8192x8192-interlaced.png"), interlaced_png(8192, 8192, &gradient(8192, 8192)))
        .unwrap();
}

fn gradient(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            out.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 128]);
        }
    }
    out
}
