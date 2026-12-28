//! Worker for `tests/benchmark_document.py`. No UI or clipboard is initialized.
use pentad_capture_iced::document::{Document, PixelRect};
use std::{env, fs, path::Path, time::Instant};

#[test]
#[ignore = "use tests/benchmark_document.py for same-input Rust/Qt-Cairo comparisons"]
fn bench_document_4k() {
    let input = env::var_os("PENTAD_BENCH_INPUT").expect("PENTAD_BENCH_INPUT");
    let result = env::var_os("PENTAD_BENCH_OUTPUT").expect("PENTAD_BENCH_OUTPUT");
    let repeats: usize = env::var("PENTAD_BENCH_SAMPLES").unwrap().parse().unwrap();
    for i in 0..repeats {
        let t = Instant::now();
        let mut d = Document::open_png(Path::new(&input)).unwrap();
        let open = t.elapsed();
        assert_eq!(d.original_size(), (3840, 2160));
        let t = Instant::now();
        assert!(d.crop(PixelRect {
            x: 96,
            y: 54,
            width: 3648,
            height: 2052
        }));
        assert!(d.redact(PixelRect {
            x: 384,
            y: 216,
            width: 1920,
            height: 1080
        }));
        let edit = t.elapsed();
        let t = Instant::now();
        let png = d.encode_png().unwrap();
        let encode = t.elapsed();
        println!(
            "PENTAD_BENCH {{\"open_ms\":{:.4},\"edit_ms\":{:.4},\"render_png_ms\":{:.4},\"bytes\":{}}}",
            open.as_secs_f64() * 1000.,
            edit.as_secs_f64() * 1000.,
            encode.as_secs_f64() * 1000.,
            png.len()
        );
        if i + 1 == repeats {
            fs::write(&result, png).unwrap();
        }
    }
}
