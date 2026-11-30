// pi-images: decode an image, fit it into a size turned upright by its EXIF orientation, and encode it as PNG or JPEG,
// in WebAssembly without imports. One instance holds one job's state; its memory only grows, so a host drops the
// instance when it is done and the memory goes with it. The module's memory is capped at 512 MiB (see
// `.cargo/config.toml`): an 8192x8192 image decoded whole takes 256 MiB of RGBA plus buffers and fits, anything that
// needs more traps, so a decompression bomb fails its job instead of growing a phone's process toward 4 GiB.
//
// The exports, called by the TypeScript wrapper (`js/index.ts`):
// - `alloc(len)` and `dealloc(ptr, len)`: the input bytes' buffer;
// - `check(ptr, len)` and `fit(ptr, len, max_width, max_height, orientation)`: 0 when the bytes decode, -1 when not;
// - `shrink(width, height)`: the kept image, smaller;
// - `encode_png()` and `encode_jpeg(quality)`: the output's length, -1 when it cannot be encoded; `output_ptr()`;
// - `source_width()`, `source_height()`, `image_width()`, `image_height()`.
// A trap (out of memory, a panic) aborts the call; the host drops the instance then.

mod area;
mod decode;
mod encode;
mod pixels;
mod sniff;

use std::alloc::Layout;
use std::cell::RefCell;
use std::ptr::NonNull;

use decode::{decode, Request};
use pixels::{Image, Size};

/// The state of the instance's job.
struct Job {
    /// The last decoded image's size: upright after a fit, as stored after a check.
    source: Size,
    /// The fitted image `shrink` and the encoders work on.
    image: Option<Image>,
    /// The last encoding.
    output: Vec<u8>,
}

thread_local! {
    static JOB: RefCell<Job> = const {
        RefCell::new(Job { source: Size { width: 0, height: 0 }, image: None, output: Vec::new() })
    };
}

/// A buffer of `len` bytes for the input; the host frees it with `dealloc`.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    match Layout::array::<u8>(len) {
        // An empty buffer is never read or freed.
        Ok(layout) if len > 0 => {
            // SAFETY: the layout's size is not zero.
            let pointer = unsafe { std::alloc::alloc(layout) };
            if pointer.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            pointer
        }
        _ => NonNull::dangling().as_ptr(),
    }
}

/// Frees a buffer `alloc` made.
///
/// # Safety
/// `pointer` and `len` are those of one `alloc` call, freed once.
#[no_mangle]
pub unsafe extern "C" fn dealloc(pointer: *mut u8, len: usize) {
    if len > 0 {
        std::alloc::dealloc(pointer, Layout::array::<u8>(len).expect("alloc made this layout"));
    }
}

/// Decodes the bytes to check them and keeps nothing: 0 when they decode (the size as stored is then the source's),
/// -1 when not.
///
/// # Safety
/// `pointer` and `len` are an `alloc` buffer the host filled.
#[no_mangle]
pub unsafe extern "C" fn check(pointer: *const u8, len: usize) -> i32 {
    run(std::slice::from_raw_parts(pointer, len), Request::Check)
}

/// Decodes the bytes into the largest size within `max_width` x `max_height` once turned upright by `orientation`
/// (EXIF, 1 to 8), never larger, and keeps it: 0 when they decode, -1 when not.
///
/// # Safety
/// `pointer` and `len` are an `alloc` buffer the host filled.
#[no_mangle]
pub unsafe extern "C" fn fit(pointer: *const u8, len: usize, max_width: u32, max_height: u32, orientation: u32) -> i32 {
    run(std::slice::from_raw_parts(pointer, len), Request::Fit { max_width, max_height, orientation })
}

fn run(bytes: &[u8], request: Request) -> i32 {
    JOB.with_borrow_mut(|job| {
        // The previous image and output go first, so this decode reuses their memory.
        job.image = None;
        job.output = Vec::new();
        match decode(bytes, request) {
            Ok(decoded) => {
                job.source = decoded.source;
                job.image = decoded.image;
                0
            }
            Err(_) => -1,
        }
    })
}

/// Scales the kept image down to `width` x `height` (at most its size) with the area filter.
#[no_mangle]
pub extern "C" fn shrink(width: u32, height: u32) {
    JOB.with_borrow_mut(|job| {
        let image = job.image.take().expect("shrink needs a fitted image");
        job.output = Vec::new();
        let smaller = decode::shrink(&image, Size { width, height }).expect("a smaller image fits in memory");
        drop(image);
        job.image = Some(smaller);
    })
}

/// Encodes the kept image as PNG: the output's length, or -1.
#[no_mangle]
pub extern "C" fn encode_png() -> i32 {
    store(encode::png)
}

/// Encodes the kept image as JPEG at `quality` (1 to 100): the output's length, or -1.
#[no_mangle]
pub extern "C" fn encode_jpeg(quality: u32) -> i32 {
    store(|image| encode::jpeg(image, quality.clamp(1, 100) as u8))
}

fn store(encode: impl FnOnce(&Image) -> Option<Vec<u8>>) -> i32 {
    JOB.with_borrow_mut(|job| {
        job.output = Vec::new();
        match encode(job.image.as_ref().expect("encoding needs a fitted image")) {
            Some(output) => {
                job.output = output;
                job.output.len() as i32
            }
            None => -1,
        }
    })
}

/// Where the last encoding's bytes start.
#[no_mangle]
pub extern "C" fn output_ptr() -> *const u8 {
    JOB.with_borrow(|job| job.output.as_ptr())
}

/// The last decoded image's width: upright after a fit, as stored after a check.
#[no_mangle]
pub extern "C" fn source_width() -> u32 {
    JOB.with_borrow(|job| job.source.width)
}

/// The last decoded image's height: upright after a fit, as stored after a check.
#[no_mangle]
pub extern "C" fn source_height() -> u32 {
    JOB.with_borrow(|job| job.source.height)
}

/// The kept image's width.
#[no_mangle]
pub extern "C" fn image_width() -> u32 {
    JOB.with_borrow(|job| job.image.as_ref().map_or(0, |image| image.size.width))
}

/// The kept image's height.
#[no_mangle]
pub extern "C" fn image_height() -> u32 {
    JOB.with_borrow(|job| job.image.as_ref().map_or(0, |image| image.size.height))
}
