use pentad_capture_iced::document::{Document, PixelRect};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

const SOURCE: &[u8] = include_bytes!("cairo_goldens/source.png");
const CANONICAL: &[u8] = include_bytes!("cairo_goldens/canonical.png");
const COMPOSITE: &[u8] = include_bytes!("cairo_goldens/composite.png");
const NESTED: &[u8] = include_bytes!("cairo_goldens/nested.png");
fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

// Decode the expected and exported PNGs *without* Document's normalization, so the
// comparison can catch regressions to premultiplication and transparent-pixel RGB.
fn independent_rgba(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut dec = png::Decoder::new(Cursor::new(png_bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    let rgba = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => pixels
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => pixels.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => panic!("expected expanded palette"),
    };
    (frame.width, frame.height, rgba)
}
fn assert_pixels(got: (u32, u32, Vec<u8>), expected: &(u32, u32, Vec<u8>)) {
    assert_eq!((got.0, got.1), (expected.0, expected.1));
    assert_eq!(got.2.len(), expected.2.len());
    if let Some((i, (a, b))) = got
        .2
        .chunks_exact(4)
        .zip(expected.2.chunks_exact(4))
        .enumerate()
        .find(|(_, (a, b))| a != b)
    {
        panic!(
            "at ({},{}): {:?}, Cairo expected {:?}",
            i % got.0 as usize,
            i / got.0 as usize,
            a,
            b
        );
    }
}
fn compare(d: &Document, reference: &[u8]) {
    let expected = independent_rgba(reference);
    assert_pixels(d.render_rgba().unwrap(), &expected);
    assert_pixels(independent_rgba(&d.encode_png().unwrap()), &expected);
}

#[test]
fn actual_cairo_pixels_for_every_alpha_and_channel() {
    let d = Document::from_png_bytes(SOURCE).unwrap();
    assert_eq!(d.original_size(), (256, 256));
    compare(&d, CANONICAL);
    // Raw clipboard RGBA must follow exactly the same Cairo alpha contract.
    let (w, h, bytes) = independent_rgba(SOURCE);
    compare(&Document::from_rgba(w, h, bytes).unwrap(), CANONICAL);
}

#[test]
fn actual_cairo_operation_order_overlap_undo_redo_and_branch() {
    let mut d = Document::from_png_bytes(SOURCE).unwrap();
    let original = d.original_rgba();
    assert!(!d.can_undo() && !d.can_redo());
    assert!(d.redact(rect(107, 39, 103, 181)));
    assert!(d.crop(rect(19, 27, 221, 176)));
    assert!(d.redact(rect(19, 27, 13, 27)));
    assert!(d.redact(rect(239, 202, 1, 1)));
    compare(&d, COMPOSITE);
    let snapshot = d.clone();
    assert!(d.crop(rect(32, 40, 93, 22)));
    compare(&d, NESTED);
    compare(&snapshot, COMPOSITE);
    assert!(d.undo());
    compare(&d, COMPOSITE);
    assert!(d.redo());
    compare(&d, NESTED);
    assert!(d.undo());
    assert!(!d.crop(rect(u32::MAX, 0, 100, 100))); // no-op does not clear redo
    assert!(d.can_redo());
    assert!(d.redact(rect(45, 99, 1, 1)));
    assert!(!d.can_redo());
    while d.can_undo() {
        assert!(d.undo());
    }
    assert!(!d.undo());
    compare(&d, CANONICAL);
    assert!(Arc::ptr_eq(&original, &d.original_rgba()));
    assert!(Arc::ptr_eq(&original, &snapshot.original_rgba()));
}

#[test]
fn absolute_crop_frame_can_move_expand_or_reset_without_wiping_older_marks() {
    let mut d = Document::from_png_bytes(SOURCE).unwrap();
    assert!(d.redact(rect(107, 39, 103, 181)));
    assert!(d.crop(rect(19, 27, 221, 176)));
    assert!(d.redact(rect(19, 27, 13, 27)));
    assert!(d.redact(rect(239, 202, 1, 1)));
    assert!(d.crop(rect(32, 40, 93, 22)));
    let previous = d.crop_bounds();
    assert!(d.set_crop(rect(102, 35, 27, 31)));
    compare(&d, include_bytes!("cairo_goldens/expanded.png"));
    assert!(!d.set_crop(d.crop_bounds()));
    assert!(!d.set_crop(rect(256, 0, 1, 1)));
    assert!(d.undo());
    assert_eq!(d.crop_bounds(), previous);
    compare(&d, NESTED);
    assert!(d.redo());
    assert!(d.set_crop(rect(249, 250, u32::MAX, u32::MAX)));
    assert_eq!(d.crop_bounds(), rect(249, 250, 7, 6));
    assert!(d.set_crop(rect(0, 0, 256, 256)));
    assert_eq!(d.redactions().count(), 3);
}

#[test]
fn fractional_crop_matches_cairo_outward_rounding() {
    let mut d = Document::from_png_bytes(SOURCE).unwrap();
    let selected = PixelRect::from_drag((238.99, 204.01), (224.5, 199.9), d.crop_bounds()).unwrap();
    assert!(d.crop(selected));
    assert_eq!(d.crop_bounds(), rect(224, 199, 15, 6));
    compare(&d, include_bytes!("cairo_goldens/fractional-crop.png"));
}

#[test]
fn other_still_png_formats_match_actual_cairo() {
    for (input, expected) in [
        (
            &include_bytes!("cairo_goldens/palette.png")[..],
            &include_bytes!("cairo_goldens/palette-reference.png")[..],
        ),
        (
            &include_bytes!("cairo_goldens/gray2.png")[..],
            &include_bytes!("cairo_goldens/gray2-reference.png")[..],
        ),
        (
            &include_bytes!("cairo_goldens/rgba16.png")[..],
            &include_bytes!("cairo_goldens/rgba16-reference.png")[..],
        ),
    ] {
        compare(&Document::from_png_bytes(input).unwrap(), expected);
    }
}

#[test]
fn half_open_drag_clamps_fractions_reversal_outside_and_last_pixel() {
    let b = rect(10, 20, 7, 5);
    assert_eq!(
        PixelRect::from_drag((11.50, 20.01), (16.0, 21.99), b),
        Some(rect(11, 20, 5, 2))
    );
    assert_eq!(
        PixelRect::from_drag((48.1, 38.2), (16.90, 24.99), b),
        Some(rect(16, 24, 1, 1))
    );
    assert_eq!(
        PixelRect::from_drag((99.0, 100.0), (-500.0, -500.0), b),
        Some(b)
    );
    assert_eq!(PixelRect::from_drag((10.2, 21.1), (10.2, 23.5), b), None);
    assert_eq!(PixelRect::from_drag((7.2, 21.1), (9.99, 23.5), b), None);
    assert_eq!(
        PixelRect::from_drag((f64::NAN, 22.0), (14.0, 24.0), b),
        None
    );
    assert_eq!(
        PixelRect::from_drag((f64::INFINITY, 22.0), (14.0, 24.0), b),
        None
    );
    let mut d = Document::from_rgba(4, 3, vec![255; 4 * 3 * 4]).unwrap();
    assert!(!d.crop(rect(0, 0, u32::MAX, u32::MAX)));
    assert!(d.crop(rect(1, 1, 3, u32::MAX)));
    assert!(d.redact(rect(3, 2, u32::MAX, u32::MAX)));
    assert!(!d.redact(rect(3, 3, u32::MAX, u32::MAX)));
    let (w, h, p) = d.render_rgba().unwrap();
    assert_eq!((w, h), (3, 2));
    assert_eq!(&p[..20], &[255; 20]);
    assert_eq!(&p[20..24], &[17, 17, 17, 255]);
}

#[test]
fn malformed_truncated_or_oversized_input_is_rejected() {
    assert!(Document::from_png_bytes(b"not a PNG").is_err());
    assert!(Document::from_png_bytes(&SOURCE[..SOURCE.len() - 8]).is_err());
    let mut corrupt = SOURCE.to_vec();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 1;
    assert!(Document::from_png_bytes(&corrupt).is_err());
    assert!(Document::from_rgba(16_385, 1, vec![]).is_err());
    assert!(Document::from_rgba(8_193, 8_192, vec![]).is_err());
    assert!(Document::from_rgba(1, 0, vec![]).is_err());
    assert!(Document::from_rgba(2, 2, vec![0; 15]).is_err());
    // A real, valid opaque tiny PNG header cannot allocate huge output merely by
    // declaring enormous geometry; synthesize its CRC with the PNG encoder.
    let mut header = Vec::new();
    {
        let writer = png::Encoder::new(&mut header, 16_384, 16_384)
            .write_header()
            .unwrap();
        drop(writer);
    }
    let err = Document::from_png_bytes(&header).unwrap_err();
    assert!(err.contains("dimensions"), "{err}");
}

#[test]
fn animated_capture_is_not_silently_truncated_to_one_frame() {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_animated(2, 0).unwrap();
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 255]).unwrap();
        writer.write_image_data(&[4, 5, 6, 255]).unwrap();
        writer.finish().unwrap();
    }
    let err = Document::from_png_bytes(&bytes).unwrap_err();
    assert!(err.contains("animation"));
}

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        loop {
            let p = std::env::temp_dir().join(format!(
                "capture-document-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&p) {
                Ok(()) => return Self(p),
                Err(ref e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn local_source_is_private_immutable_data_and_never_overwritten() {
    let dir = Tmp::new();
    let source = dir.0.join("source.png");
    fs::write(&source, SOURCE).unwrap();
    let d = Document::open_png(&source).unwrap();
    assert!(d.save_png_no_overwrite(&source).is_err());
    assert_eq!(fs::read(&source).unwrap(), SOURCE);
    fs::write(&source, b"replaced outside Capture").unwrap();
    compare(&d, CANONICAL);
    let dest = dir.0.join("final.png");
    d.save_png_no_overwrite(&dest).unwrap();
    assert_pixels(
        independent_rgba(&fs::read(&dest).unwrap()),
        &independent_rgba(CANONICAL),
    );
    assert!(d.save_png_no_overwrite(&dest).is_err());
    assert!(Document::open_png(&dir.0).is_err());
    let sparse = dir.0.join("too-large.png");
    fs::File::create(&sparse)
        .unwrap()
        .set_len(400_000_001)
        .unwrap();
    assert!(Document::open_png(&sparse).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        assert_eq!(fs::metadata(&dest).unwrap().permissions().mode() & 0o077, 0);
        let link = dir.0.join("link");
        symlink(&dest, &link).unwrap();
        assert!(Document::open_png(&link).is_err());
        assert!(d.save_png_no_overwrite(&link).is_err());
        let missing = dir.0.join("missing");
        let dangling = dir.0.join("dangling");
        symlink(&missing, &dangling).unwrap();
        assert!(d.save_png_no_overwrite(&dangling).is_err());
        assert!(!missing.exists());
        assert!(Document::open_png(std::path::Path::new("/dev/null")).is_err());
    }
}

#[test]
fn simultaneous_saves_publish_only_one_complete_file_and_leave_no_temp() {
    let dir = Tmp::new();
    let dest = dir.0.join("new.png");
    let barrier = Arc::new(Barrier::new(4));
    let doc = Document::from_png_bytes(SOURCE).unwrap();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let b = barrier.clone();
            let p = dest.clone();
            let d = doc.clone();
            std::thread::spawn(move || {
                b.wait();
                d.save_png_no_overwrite(&p).is_ok()
            })
        })
        .collect();
    assert_eq!(
        workers
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|ok| *ok)
            .count(),
        1
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    assert_pixels(
        independent_rgba(&fs::read(&dest).unwrap()),
        &independent_rgba(CANONICAL),
    );
}
