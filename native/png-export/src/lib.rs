//! Lossless serialization of a final, already-painted Cairo ARGB32 surface.
//! No image input is parsed here. The renderer is still the sole source of pixels.
use std::io::{self, Write};
use std::{panic, ptr, slice};

const MAX_DIM: usize = 16_384;
// Above this limit the caller uses the existing streaming Cairo exporter.
const MAX_PIXELS: usize = 16_777_216;
const WHITE_BACKGROUND: &[u8] = &[0, 255, 0, 255, 0, 255];

#[repr(C)]
pub struct Buffer {
    data: *mut u8,
    len: usize,
}

impl Default for Buffer {
    fn default() -> Self {
        Self {
            data: ptr::null_mut(),
            len: 0,
        }
    }
}

fn bounds(w: usize, h: usize, stride: usize, len: usize) -> Option<usize> {
    if !(1..=MAX_DIM).contains(&w) || !(1..=MAX_DIM).contains(&h) || w * h > MAX_PIXELS {
        return None;
    }
    let row = w * 4;
    if stride < row || stride > MAX_DIM * 4 || stride % 4 != 0 {
        return None;
    }
    let bytes = (h - 1).checked_mul(stride)?.checked_add(row)?;
    (bytes <= len).then_some(bytes)
}

struct Bounded {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.bytes.len() {
            return Err(io::Error::other("encoded PNG too large"));
        }
        self.bytes
            .try_reserve(data.len())
            .map_err(io::Error::other)?;
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn straight(v: u8, a: u8) -> u8 {
    match a {
        255 => v,
        0 => 0,
        // Cairo/libpng's rounded straight-alpha value, not Qt's fast reciprocal.
        _ => ((u16::from(v.min(a)) * 255 + u16::from(a) / 2) / u16::from(a)) as u8,
    }
}

fn encode(src: &[u8], w: usize, h: usize, stride: usize) -> io::Result<Vec<u8>> {
    // Cairo writes RGB (not RGBA) for opaque images, even from ARGB32.
    const A: usize = if cfg!(target_endian = "little") { 3 } else { 0 };
    let opaque = src
        .chunks(stride)
        .all(|row| row[A..w * 4].iter().step_by(4).all(|a| *a == 255));
    let channels = if opaque { 3 } else { 4 };
    let mut dst = Bounded {
        bytes: Vec::new(),
        limit: (w * channels + 1) * h * 2 + 65_536,
    };
    let mut row = vec![0; w * channels];
    let mut encoder = png::Encoder::new(&mut dst, w as u32, h as u32);
    encoder.set_color(if opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_deflate_compression(png::DeflateCompression::Level(4));
    encoder.set_filter(png::Filter::Adaptive);
    let mut png = encoder.write_header().map_err(io::Error::other)?;
    png.write_chunk(png::chunk::bKGD, WHITE_BACKGROUND)
        .map_err(io::Error::other)?;
    let mut stream = png
        .stream_writer_with_size(64 * 1024)
        .map_err(io::Error::other)?;
    for input in src.chunks(stride) {
        if opaque {
            for (px, out) in input[..w * 4].chunks_exact(4).zip(row.chunks_exact_mut(3)) {
                let [_, r, g, b] = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]).to_be_bytes();
                out.copy_from_slice(&[r, g, b]);
            }
        } else {
            for (px, out) in input[..w * 4].chunks_exact(4).zip(row.chunks_exact_mut(4)) {
                let [a, r, g, b] = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]).to_be_bytes();
                out.copy_from_slice(&[straight(r, a), straight(g, a), straight(b, a), a]);
            }
        }
        stream.write_all(&row)?;
    }
    stream.finish().map_err(io::Error::other)?;
    png.finish().map_err(io::Error::other)?;
    Ok(dst.bytes)
}

/// Returns 1 on success. On failure returns 0 with no result to release.
/// # Safety
/// `data` references `len` readable bytes; `out` is a distinct, writable Buffer.
#[no_mangle]
pub unsafe extern "C" fn pentad_png_encode_v1(
    data: *const u8,
    len: usize,
    w: u32,
    h: u32,
    stride: usize,
    out: *mut Buffer,
) -> i32 {
    if out.is_null() || (out as usize) % std::mem::align_of::<Buffer>() != 0 {
        return 0;
    }
    unsafe {
        ptr::write(out, Buffer::default());
    }
    let Some(n) = bounds(w as usize, h as usize, stride, len) else {
        return 0;
    };
    if data.is_null() || (data as usize).checked_add(n).is_none() {
        return 0;
    }
    let result = panic::catch_unwind(|| {
        let source = unsafe { slice::from_raw_parts(data, n) };
        encode(source, w as usize, h as usize, stride)
    });
    match result {
        Ok(Ok(bytes)) if !bytes.is_empty() => {
            let buf = bytes.into_boxed_slice();
            let len = buf.len();
            let data = Box::into_raw(buf).cast::<u8>();
            unsafe {
                ptr::write(out, Buffer { data, len });
            }
            1
        }
        _ => 0,
    }
}

/// # Safety
/// Release exactly one Buffer returned by `pentad_png_encode_v1`; do not copy it.
#[no_mangle]
pub unsafe extern "C" fn pentad_png_release_v1(out: *mut Buffer) {
    if out.is_null() {
        return;
    }
    let value = unsafe { ptr::replace(out, Buffer::default()) };
    if !value.data.is_null() {
        unsafe {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(
                value.data, value.len,
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_reject_before_read_and_accept_row_padding() {
        assert_eq!(bounds(3, 2, 20, 32), Some(32));
        for (w, h, stride, len) in [
            (0, 1, 4, 4),
            (1, 0, 4, 4),
            (3, 2, 20, 31),
            (3, 2, 8, 32),
            (1, 1, 5, 5),
            (16385, 1, 65540, 65540),
            (8192, 8192, 32768, usize::MAX),
            (1, 2, usize::MAX, usize::MAX),
        ] {
            assert_eq!(bounds(w, h, stride, len), None);
        }
        let mut out = Buffer::default();
        assert_eq!(
            unsafe { pentad_png_encode_v1(ptr::null(), 4, 1, 1, 4, &mut out) },
            0
        );
        assert!(out.data.is_null());
    }

    #[test]
    fn straight_alpha_extremes_and_integer_ties() {
        assert_eq!(straight(0, 0), 0);
        assert_eq!(straight(128, 255), 128);
        assert_eq!(straight(1, 2), 128);
        assert_eq!(straight(127, 254), 128);
        assert_eq!(straight(1, 254), 1);
    }

    #[test]
    fn padded_rows_and_buffer_lifetime() {
        let mut src = vec![0x5a; 32];
        for offset in [0, 4, 8, 20, 24, 28] {
            src[offset..offset + 4].copy_from_slice(&0xff804020u32.to_ne_bytes());
        }
        let mut out = Buffer::default();
        assert_eq!(
            unsafe { pentad_png_encode_v1(src.as_ptr(), src.len(), 3, 2, 20, &mut out) },
            1
        );
        let png = unsafe { slice::from_raw_parts(out.data, out.len) };
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(png[25], 2); // RGB, padding's 0x5a is not an alpha sample.
        unsafe {
            pentad_png_release_v1(&mut out);
            pentad_png_release_v1(&mut out);
        }
        assert!(out.data.is_null());
        assert_eq!(out.len, 0);
    }
}
