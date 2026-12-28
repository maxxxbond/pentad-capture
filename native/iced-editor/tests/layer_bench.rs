//! Opt-in layered 4K core benchmark; does not initialize a display or clipboard.
use pentad_capture_iced::annotation::{AnnotationKind as K, Cap, Geometry as G, Style};
use pentad_capture_iced::document::{Document, PixelRect};
use std::{env, hint::black_box, path::Path, time::Instant};

fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}
fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}

#[test]
#[ignore = "opt-in: synthetic same-input 4K layered benchmark"]
fn layered_4k() {
    let input = env::var_os("PENTAD_BENCH_INPUT").expect("PENTAD_BENCH_INPUT");
    let start = Instant::now();
    let mut doc = Document::open_png(Path::new(&input)).unwrap();
    assert_eq!(doc.original_size(), (3840, 2160));
    let open = ms(start);
    let crop = rect(96, 54, 3648, 2052);
    assert!(doc.crop(crop));
    let base = Style {
        color: [236, 90, 100, 255],
        stroke: 12.,
        font_size: 56.,
        block: 18,
        ..Style::default()
    };
    let start = Instant::now();
    for (kind, geometry, style) in [
        (
            K::Brush,
            G::Path(vec![(260., 250.), (420., 360.), (670., 260.), (730., 360.)]),
            base,
        ),
        (
            K::Highlight,
            G::Box(rect(1050, 250, 460, 100)),
            Style {
                color: [255, 230, 60, 255],
                ..base
            },
        ),
        (
            K::Line,
            G::Path(vec![(300., 600.), (650., 750.), (920., 680.)]),
            Style {
                dashed: true,
                ..base
            },
        ),
        (
            K::Arrow,
            G::Path(vec![(1300., 600.), (1650., 825.)]),
            Style {
                end: Cap::Arrow,
                ..base
            },
        ),
        (K::Rectangle, G::Box(rect(1900, 400, 560, 400)), base),
        (K::Ellipse, G::Box(rect(2700, 420, 460, 330)), base),
        (
            K::Text,
            G::Text {
                position: (360., 1020.),
                value: "Pentad Capture • 4K".into(),
            },
            base,
        ),
        (
            K::Step,
            G::Step {
                position: (1100., 1080.),
                number: 1,
            },
            base,
        ),
        (K::Blur, G::Box(rect(1500, 1000, 500, 380)), base),
        (K::Spotlight, G::Box(rect(2100, 950, 850, 500)), base),
        (K::Redact, G::Box(rect(2000, 1540, 400, 170)), base),
    ] {
        assert!(doc.add_layer(kind, geometry, style).is_ok());
    }
    let edits = ms(start);
    let start = Instant::now();
    black_box(doc.render_region_preview(crop, 1080, 608).unwrap());
    let first_preview = ms(start);
    let mut preview_samples = vec![];
    for _ in 0..7 {
        let t = Instant::now();
        black_box(doc.render_region_preview(crop, 1080, 608).unwrap());
        preview_samples.push(ms(t));
    }
    let mut render_samples = vec![];
    for _ in 0..3 {
        let t = Instant::now();
        let (w, h, p) = doc.render_rgba().unwrap();
        assert_eq!((w, h, p.len()), (3648, 2052, 3648 * 2052 * 4));
        black_box(p);
        render_samples.push(ms(t));
    }
    let t = Instant::now();
    let png = doc.encode_png().unwrap();
    let encode = ms(t);
    let peak = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|line| line.starts_with("VmHWM:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse::<u64>().ok())
        });
    println!(
        "layered4k count={} open_ms={open:.3} edit_ms={edits:.3} first_preview_ms={first_preview:.3} warm_preview_p50_ms={:.3} full_rgba_p50_ms={:.3} png_ms={encode:.3} png_bytes={} peak_kib={peak:?}",
        doc.layers().len(),
        median(preview_samples),
        median(render_samples),
        png.len()
    );
}
