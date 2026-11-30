// Images in memory: sizes, the fitted size, and pixel buffers of 3 (RGB) or 4 (RGBA) channels per pixel.

/// A width and height in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    /// The size turned by EXIF `orientation`: 5 to 8 swap width and height; any other value is upright, as the area
    /// filter takes it.
    pub fn oriented(self, orientation: u32) -> Size {
        if matches!(orientation, 5..=8) {
            Size { width: self.height, height: self.width }
        } else {
            self
        }
    }

    /// Bytes of a buffer of this size with `channels` per pixel; `None` past the address space.
    pub fn bytes(self, channels: usize) -> Option<usize> {
        (self.width as usize).checked_mul(self.height as usize)?.checked_mul(channels)
    }
}

/// The largest size within `max_width` x `max_height` with `size`'s aspect, never larger than `size`, at least 1x1.
/// The same arithmetic as Durable's processors use (JavaScript's `Math.round` equals `f64::round` for positive
/// values), so every processor fits an image to the same size.
pub fn fitted(size: Size, max_width: u32, max_height: u32) -> Size {
    let scale = 1f64.min(max_width as f64 / size.width as f64).min(max_height as f64 / size.height as f64);
    Size {
        width: ((size.width as f64 * scale).round() as u32).max(1),
        height: ((size.height as f64 * scale).round() as u32).max(1),
    }
}

/// An upright image: rows top to bottom, RGB or RGBA.
pub struct Image {
    pub size: Size,
    /// 3 or 4.
    pub channels: usize,
    pub pixels: Vec<u8>,
}

impl Image {
    /// The image with its alpha channel dropped in place when every pixel is opaque, so it encodes and keeps less.
    pub fn without_opaque_alpha(mut self) -> Image {
        if self.channels != 4 || self.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255) {
            return self;
        }
        // Each RGB triple moves to an index at or below its source, so a forward pass never overwrites unread pixels.
        let count = self.pixels.len() / 4;
        for index in 0..count {
            self.pixels.copy_within(index * 4..index * 4 + 3, index * 3);
        }
        self.pixels.truncate(count * 3);
        self.pixels.shrink_to_fit();
        self.channels = 3;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    #[test]
    fn fits_within_the_limits_keeping_the_aspect() {
        assert_eq!(fitted(size(4000, 3000), 2000, 2000), size(2000, 1500));
        assert_eq!(fitted(size(3000, 4000), 2000, 2000), size(1500, 2000));
        assert_eq!(fitted(size(4000, 1000), 2000, 2000), size(2000, 500));
    }

    #[test]
    fn never_enlarges_and_keeps_one_pixel_per_side() {
        assert_eq!(fitted(size(300, 200), 2000, 2000), size(300, 200));
        assert_eq!(fitted(size(6000, 2), 2000, 2000), size(2000, 1));
        assert_eq!(fitted(size(2, 6000), 2000, 2000), size(1, 2000));
    }

    #[test]
    fn rounds_half_up_as_javascript_does() {
        // 3 * (1 / 2) = 1.5 rounds to 2, as Math.round(1.5) does.
        assert_eq!(fitted(size(4, 3), 2, 2000), size(2, 2));
    }

    #[test]
    fn turns_with_the_orientation() {
        assert_eq!(size(4, 3).oriented(1), size(4, 3));
        assert_eq!(size(4, 3).oriented(4), size(4, 3));
        assert_eq!(size(4, 3).oriented(5), size(3, 4));
        assert_eq!(size(4, 3).oriented(8), size(3, 4));
        // Out of range: upright, as the area filter places pixels for it.
        assert_eq!(size(4, 3).oriented(9), size(4, 3));
        assert_eq!(size(4, 3).oriented(255), size(4, 3));
    }

    #[test]
    fn counts_bytes_without_overflow() {
        assert_eq!(size(3, 2).bytes(4), Some(24));
        assert_eq!(size(u32::MAX, u32::MAX).bytes(4), None);
    }

    #[test]
    fn drops_alpha_only_when_every_pixel_is_opaque() {
        let opaque = Image { size: size(2, 1), channels: 4, pixels: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        let dropped = opaque.without_opaque_alpha();
        assert_eq!((dropped.channels, dropped.pixels), (3, vec![1, 2, 3, 4, 5, 6]));
        let translucent = Image { size: size(2, 1), channels: 4, pixels: vec![1, 2, 3, 255, 4, 5, 6, 0] };
        assert_eq!(translucent.without_opaque_alpha().channels, 4);
    }
}
