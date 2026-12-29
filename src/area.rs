// The area filter: scales an image down row by row, each output pixel the average of the source area it covers, and
// turns it upright by its EXIF orientation as it writes the output. Rows go in one at a time, so a streamed decoder
// never holds the source whole; the filter keeps one horizontally reduced row and one accumulating output row.
//
// Coverage is exact integer arithmetic: in units of 1 / (source size * target size), source pixel `s` covers
// [s * target, (s + 1) * target) and output pixel `x` covers [x * source, (x + 1) * source), so every output row is
// complete exactly when its last covering source row arrives.

use crate::pixels::{Image, Size};

/// A scaling in progress: `push` every source row in order, then `finish`.
pub struct Area {
    source: Size,
    /// The output size before orientation.
    target: Size,
    orientation: u32,
    /// Channels per input pixel: 1 gray, 2 gray and alpha, 3 RGB, 4 RGBA.
    input: usize,
    /// Channels per output pixel: 4 when the input has alpha, else 3.
    channels: usize,
    /// For each output column, its first source column and how many it covers.
    spans: Vec<(u32, u32)>,
    /// The share of each covered source column in its output column, in span order; each column's shares sum to 1.
    shares: Vec<f32>,
    /// The current source row reduced horizontally: `target.width * channels`, alpha-premultiplied when there is alpha.
    row: Vec<f32>,
    /// The output row being accumulated, and the source coverage it holds so far.
    sum: Vec<f32>,
    sum_weight: f32,
    rows_in: u32,
    rows_out: u32,
    /// The upright output.
    out: Vec<u8>,
}

impl Area {
    /// A filter from `source` (rows of `input` channels) to `target` (before `orientation`, at most `source`);
    /// `None` when the output does not fit in memory's address space.
    pub fn new(source: Size, target: Size, orientation: u32, input: usize) -> Option<Area> {
        let channels = if input == 2 || input == 4 { 4 } else { 3 };
        let out = vec![0; target.bytes(channels)?];
        let (spans, shares) =
            if source == target { (Vec::new(), Vec::new()) } else { columns(source.width, target.width) };
        let row = vec![0.0; if source == target { 0 } else { target.width as usize * channels }];
        Some(Area {
            source,
            target,
            orientation,
            input,
            channels,
            spans,
            shares,
            sum: row.clone(),
            row,
            sum_weight: 0.0,
            rows_in: 0,
            rows_out: 0,
            out,
        })
    }

    /// Takes the next source row (`source.width * input` bytes).
    pub fn push(&mut self, row: &[u8]) {
        if self.source == self.target {
            match self.input {
                1 => self.copy::<1>(row),
                2 => self.copy::<2>(row),
                3 => self.copy::<3>(row),
                _ => self.copy::<4>(row),
            }
            self.rows_in += 1;
            return;
        }
        match self.input {
            1 => self.reduce::<1>(row),
            2 => self.reduce::<2>(row),
            3 => self.reduce::<3>(row),
            _ => self.reduce::<4>(row),
        }
        self.accumulate();
    }

    /// The upright output, once every source row went in.
    pub fn finish(self) -> Image {
        debug_assert_eq!(self.rows_in, self.source.height);
        Image { size: self.target.oriented(self.orientation), channels: self.channels, pixels: self.out }
    }

    /// Writes a source row unscaled, turned upright.
    fn copy<const IN: usize>(&mut self, row: &[u8]) {
        let y = self.rows_in;
        if self.upright() && IN == self.channels {
            let start = self.place(0, y);
            self.out[start..start + row.len()].copy_from_slice(row);
            return;
        }
        for x in 0..self.source.width {
            let pixel = rgba::<IN>(row, x as usize);
            let at = self.place(x, y);
            self.out[at..at + self.channels].copy_from_slice(&pixel[..self.channels]);
        }
    }

    /// Reduces a source row to `target.width` pixels into `self.row`.
    fn reduce<const IN: usize>(&mut self, row: &[u8]) {
        let alpha = IN == 2 || IN == 4;
        // RGB, most photos: slices, so the bounds are checked once per span instead of once per channel.
        if IN == 3 {
            let mut shares = self.shares.as_slice();
            for (&(first, count), out) in self.spans.iter().zip(self.row.as_chunks_mut::<3>().0) {
                let (covered, rest) = shares.split_at(count as usize);
                shares = rest;
                let from = first as usize * 3;
                let mut sum = [0f32; 3];
                for (w, p) in covered.iter().zip(row[from..from + count as usize * 3].as_chunks::<3>().0) {
                    sum[0] += w * p[0] as f32;
                    sum[1] += w * p[1] as f32;
                    sum[2] += w * p[2] as f32;
                }
                *out = sum;
            }
            return;
        }
        let mut share = 0;
        for (x, &(first, count)) in self.spans.iter().enumerate() {
            let (mut r, mut g, mut b, mut a) = (0f32, 0f32, 0f32, 0f32);
            for s in first..first + count {
                let w = self.shares[share];
                share += 1;
                let [pr, pg, pb, pa] = rgba::<IN>(row, s as usize);
                if alpha {
                    // Premultiplied, so a transparent pixel's color does not bleed into its neighbours.
                    let wa = w * pa as f32;
                    r += wa * pr as f32;
                    g += wa * pg as f32;
                    b += wa * pb as f32;
                    a += wa;
                } else {
                    r += w * pr as f32;
                    g += w * pg as f32;
                    b += w * pb as f32;
                }
            }
            let at = x * self.channels;
            self.row[at] = r;
            self.row[at + 1] = g;
            self.row[at + 2] = b;
            if alpha {
                self.row[at + 3] = a;
            }
        }
    }

    /// Adds `self.row` to the output rows it covers, emitting each one that is complete.
    fn accumulate(&mut self) {
        let (source, target) = (self.source.height as u64, self.target.height as u64);
        let y = self.rows_in as u64;
        self.rows_in += 1;
        let (mut at, end) = (y * target, (y + 1) * target);
        while at < end {
            let row_end = (self.rows_out as u64 + 1) * source;
            let next = end.min(row_end);
            let weight = (next - at) as f32;
            for (sum, value) in self.sum.iter_mut().zip(&self.row) {
                *sum += weight * value;
            }
            self.sum_weight += weight;
            at = next;
            if at == row_end {
                self.emit();
            }
        }
    }

    /// Writes the accumulated output row, turned upright, and starts the next.
    fn emit(&mut self) {
        let y = self.rows_out;
        if self.upright() && self.channels == 3 {
            let start = self.place(0, y);
            let w = self.sum_weight;
            for (out, sum) in self.out[start..start + self.sum.len()].iter_mut().zip(&self.sum) {
                *out = byte(sum / w);
            }
            self.next_row();
            return;
        }
        for x in 0..self.target.width {
            let at = x as usize * self.channels;
            let pixel = if self.channels == 4 {
                let a = self.sum[at + 3];
                if a > 0.0 {
                    [
                        byte(self.sum[at] / a),
                        byte(self.sum[at + 1] / a),
                        byte(self.sum[at + 2] / a),
                        byte(a / self.sum_weight),
                    ]
                } else {
                    [0, 0, 0, 0]
                }
            } else {
                let w = self.sum_weight;
                [byte(self.sum[at] / w), byte(self.sum[at + 1] / w), byte(self.sum[at + 2] / w), 255]
            };
            let to = self.place(x, y);
            self.out[to..to + self.channels].copy_from_slice(&pixel[..self.channels]);
        }
        self.next_row();
    }

    fn next_row(&mut self) {
        self.sum.fill(0.0);
        self.sum_weight = 0.0;
        self.rows_out += 1;
    }

    /// Whether output rows are written as they come, without turning them.
    fn upright(&self) -> bool {
        !matches!(self.orientation, 2..=8)
    }

    /// The byte offset in the upright output of output pixel (`x`, `y`) before orientation.
    fn place(&self, x: u32, y: u32) -> usize {
        let Size { width: w, height: h } = self.target;
        let (ox, oy, row) = match self.orientation {
            2 => (w - 1 - x, y, w),
            3 => (w - 1 - x, h - 1 - y, w),
            4 => (x, h - 1 - y, w),
            5 => (y, x, h),
            6 => (h - 1 - y, x, h),
            7 => (h - 1 - y, w - 1 - x, h),
            8 => (y, w - 1 - x, h),
            _ => (x, y, w),
        };
        (oy as usize * row as usize + ox as usize) * self.channels
    }
}

/// Each output column's span of source columns and their shares, scaling `source` columns to `target`.
fn columns(source: u32, target: u32) -> (Vec<(u32, u32)>, Vec<f32>) {
    let (source, target) = (source as u64, target as u64);
    let mut spans = Vec::with_capacity(target as usize);
    let mut shares = Vec::with_capacity((source + target) as usize);
    for x in 0..target {
        let (start, end) = (x * source, (x + 1) * source);
        let (first, last) = (start / target, end.div_ceil(target));
        spans.push((first as u32, (last - first) as u32));
        for s in first..last {
            let covered = end.min((s + 1) * target) - start.max(s * target);
            shares.push(covered as f32 / source as f32);
        }
    }
    (spans, shares)
}

/// Source pixel `x` of a row of `IN` channels as RGBA.
#[inline(always)]
fn rgba<const IN: usize>(row: &[u8], x: usize) -> [u8; 4] {
    let p = &row[x * IN..x * IN + IN];
    match IN {
        1 => [p[0], p[0], p[0], 255],
        2 => [p[0], p[0], p[0], p[1]],
        3 => [p[0], p[1], p[2], 255],
        _ => [p[0], p[1], p[2], p[3]],
    }
}

/// A channel value, rounded half up; `as` saturates at 255.
#[inline(always)]
fn byte(value: f32) -> u8 {
    (value + 0.5) as u8
}

/// `pixels` (rows of `input` channels, `size`) scaled to `target` and turned upright; `None` when the output does not
/// fit in memory's address space.
pub fn scale(pixels: &[u8], size: Size, input: usize, target: Size, orientation: u32) -> Option<Image> {
    let mut area = Area::new(size, target, orientation, input)?;
    let stride = size.width as usize * input;
    for row in pixels.chunks_exact(stride).take(size.height as usize) {
        area.push(row);
    }
    Some(area.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    #[test]
    fn averages_exact_blocks() {
        // 4x2 gray to 2x1: each output pixel the mean of a 2x2 block.
        let pixels = [0, 100, 200, 255, 50, 50, 0, 1];
        let image = scale(&pixels, size(4, 2), 1, size(2, 1), 1).unwrap();
        assert_eq!(image.channels, 3);
        assert_eq!(image.pixels, vec![50, 50, 50, 114, 114, 114]);
    }

    #[test]
    fn weights_partial_coverage() {
        // 3 columns to 2: output 0 covers source 0 and half of 1, output 1 the other half of 1 and 2.
        let pixels = [0, 90, 180];
        let image = scale(&pixels, size(3, 1), 1, size(2, 1), 1).unwrap();
        assert_eq!(image.pixels, vec![30, 30, 30, 150, 150, 150]);
    }

    #[test]
    fn shares_of_each_column_sum_to_one() {
        for (source, target) in [(4000, 2000), (3000, 1999), (7, 3), (2001, 2000), (1, 1), (6000, 1)] {
            let (spans, shares) = columns(source, target);
            let mut at = 0;
            for &(_, count) in &spans {
                let total: f32 = shares[at..at + count as usize].iter().sum();
                assert!((total - 1.0).abs() < 1e-4, "{source} -> {target}: {total}");
                at += count as usize;
            }
            assert_eq!(at, shares.len());
        }
    }

    #[test]
    fn emits_every_row_for_awkward_ratios() {
        for (from, to) in [(3000, 1999), (2001, 2000), (7, 3), (5, 1)] {
            let pixels = vec![200; from as usize * 3];
            let image = scale(&pixels, size(3, from), 1, size(1, to), 1).unwrap();
            assert_eq!(image.size, size(1, to));
            assert!(image.pixels.iter().all(|&value| value == 200), "{from} -> {to}");
        }
    }

    #[test]
    fn premultiplies_alpha_so_transparent_color_does_not_bleed() {
        // Opaque blue beside transparent red: the average is blue at half alpha.
        let pixels = [0, 0, 255, 255, 255, 0, 0, 0];
        let image = scale(&pixels, size(2, 1), 4, size(1, 1), 1).unwrap();
        assert_eq!(image.pixels, vec![0, 0, 255, 128]);
        // All transparent stays transparent black.
        let clear = scale(&[9, 9, 9, 0, 9, 9, 9, 0], size(2, 1), 4, size(1, 1), 1).unwrap();
        assert_eq!(clear.pixels, vec![0, 0, 0, 0]);
    }

    #[test]
    fn expands_gray_and_gray_alpha() {
        let gray = scale(&[10, 20], size(2, 1), 1, size(2, 1), 1).unwrap();
        assert_eq!((gray.channels, gray.pixels), (3, vec![10, 10, 10, 20, 20, 20]));
        let gray_alpha = scale(&[10, 255, 20, 0], size(2, 1), 2, size(2, 1), 1).unwrap();
        assert_eq!((gray_alpha.channels, gray_alpha.pixels), (4, vec![10, 10, 10, 255, 20, 20, 20, 0]));
    }

    /// A 3x2 image of pixels numbered 1 to 6, stored row by row, as gray.
    const STORED: [u8; 6] = [1, 2, 3, 4, 5, 6];

    fn upright(orientation: u32) -> (Size, Vec<u8>) {
        let image = scale(&STORED, size(3, 2), 1, size(3, 2), orientation).unwrap();
        (image.size, image.pixels.chunks(3).map(|pixel| pixel[0]).collect())
    }

    #[test]
    fn turns_every_orientation_upright() {
        // Stored:  1 2 3
        //          4 5 6
        assert_eq!(upright(1), (size(3, 2), vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(upright(2), (size(3, 2), vec![3, 2, 1, 6, 5, 4]));
        assert_eq!(upright(3), (size(3, 2), vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(upright(4), (size(3, 2), vec![4, 5, 6, 1, 2, 3]));
        assert_eq!(upright(5), (size(2, 3), vec![1, 4, 2, 5, 3, 6]));
        assert_eq!(upright(6), (size(2, 3), vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(upright(7), (size(2, 3), vec![6, 3, 5, 2, 4, 1]));
        assert_eq!(upright(8), (size(2, 3), vec![3, 6, 2, 5, 1, 4]));
    }

    #[test]
    fn turns_while_scaling() {
        // 4x2 gray halves to 2x1, then orientation 6 makes it 1x2.
        let pixels = [10, 10, 30, 30, 10, 10, 30, 30];
        let image = scale(&pixels, size(4, 2), 1, size(2, 1), 6).unwrap();
        assert_eq!(image.size, size(1, 2));
        assert_eq!(image.pixels, vec![10, 10, 10, 30, 30, 30]);
    }
}
