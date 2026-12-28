use pentad_capture_iced::annotation::{AnnotationKind as K, Cap, Geometry as G, Style};
use pentad_capture_iced::document::{Document, PixelRect};
use std::sync::Arc;
fn rect(x: u32, y: u32, w: u32, h: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width: w,
        height: h,
    }
}
fn style(color: [u8; 4], stroke: f32) -> Style {
    Style {
        color,
        stroke,
        ..Default::default()
    }
}
fn doc() -> Document {
    Document::from_rgba(128, 96, [245, 245, 245, 255].repeat(128 * 96)).unwrap()
}
fn pixel(frame: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 4] {
    let p = (y * frame.0 + x) as usize * 4;
    frame.2[p..p + 4].try_into().unwrap()
}
#[test]
fn real_layer_order_lock_visibility_selection_and_undo_redo() {
    let mut d = doc();
    let original = d.original_rgba();
    let rev = d.visual_revision();
    let red = d
        .add_layer(
            K::Line,
            G::Path(vec![(5., 20.), (100., 20.)]),
            style([255, 20, 20, 255], 10.),
        )
        .unwrap();
    let black = d
        .add_layer(K::Redact, G::Box(rect(25, 10, 40, 25)), Style::default())
        .unwrap();
    assert!(d.visual_revision() > rev);
    assert_eq!(d.hit_layer((30., 20.)), Some(black));
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [17, 17, 17, 255]);
    assert!(d.move_layer(red, 1));
    assert_eq!(d.layers()[1].id, red);
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [255, 20, 20, 255]);
    assert!(d.undo());
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [17, 17, 17, 255]);
    assert!(d.set_layer_locked(black, true));
    assert_eq!(d.hit_layer((30., 20.)), Some(red));
    assert!(!d.delete_layer(black));
    assert!(!d.move_layer(black, 0));
    assert!(!d.set_layer_geometry(black, G::Box(rect(0, 0, 10, 10))));
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [17, 17, 17, 255]);
    assert!(d.set_layer_visible(black, false));
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [255, 20, 20, 255]);
    assert!(d.set_layer_name(red, "Important"));
    assert_eq!(d.layer(red).unwrap().label(), "Important");
    assert!(!d.set_layer_name(red, "Important"));
    assert!(d.set_layer_geometry(red, G::Path(vec![(5., 45.), (100., 45.)])));
    assert_eq!(
        pixel(&d.render_rgba().unwrap(), 30, 20),
        [245, 245, 245, 255]
    );
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 45), [255, 20, 20, 255]);
    assert!(d.undo());
    assert_eq!(pixel(&d.render_rgba().unwrap(), 30, 20), [255, 20, 20, 255]);
    assert!(d.redo());
    assert!(d.delete_layer(red));
    assert!(d.layer(red).is_none());
    assert!(d.undo());
    assert!(d.layer(red).is_some());
    assert!(Arc::ptr_eq(&original, &d.original_rgba()));
    let earlier = d
        .add_layer(
            K::Step,
            G::Step {
                position: (90., 70.),
                number: 0,
            },
            Style::default(),
        )
        .unwrap();
    assert!(d.undo());
    let later = d
        .add_layer(
            K::Step,
            G::Step {
                position: (90., 70.),
                number: 0,
            },
            Style::default(),
        )
        .unwrap();
    assert!(later > earlier && !d.can_redo());
}
#[test]
fn each_mark_is_drawn_in_export_and_roi_preview_from_the_same_layers() {
    let mut d = doc();
    let col = [0, 80, 240, 255];
    let s = style(col, 6.);
    d.add_layer(K::Brush, G::Path(vec![(7., 9.), (15., 10.), (22., 16.)]), s)
        .unwrap();
    d.add_layer(
        K::Highlight,
        G::Box(rect(34, 5, 16, 16)),
        style([240, 220, 10, 255], 3.),
    )
    .unwrap();
    d.add_layer(K::Rectangle, G::Box(rect(70, 5, 28, 21)), s)
        .unwrap();
    d.add_layer(K::Ellipse, G::Box(rect(72, 40, 32, 24)), s)
        .unwrap();
    d.add_layer(
        K::Arrow,
        G::Path(vec![(5., 54.), (54., 54.)]),
        Style {
            end: Cap::Arrow,
            stroke: 3.,
            color: col,
            ..Default::default()
        },
    )
    .unwrap();
    d.add_layer(
        K::Text,
        G::Text {
            position: (3., 68.),
            value: "Pentad".into(),
        },
        Style {
            color: col,
            font_size: 17.,
            ..Default::default()
        },
    )
    .unwrap();
    let step = d
        .add_layer(
            K::Step,
            G::Step {
                position: (110., 78.),
                number: 0,
            },
            Style {
                color: [80, 30, 30, 255],
                font_size: 22.,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(
        d.layer(step).unwrap().geometry,
        G::Step { number: 1, .. }
    ));
    let frame = d.render_rgba().unwrap();
    assert_eq!(pixel(&frame, 10, 10), col);
    let h = pixel(&frame, 40, 10);
    assert_ne!(h, [245, 245, 245, 255]);
    assert!(h[2] < 245 && h[2] > 100);
    assert_eq!(pixel(&frame, 70, 15), col);
    assert_eq!(pixel(&frame, 84, 15), [245, 245, 245, 255]);
    assert_eq!(pixel(&frame, 88, 40), col);
    assert_eq!(pixel(&frame, 20, 54), col);
    let ink_count = (3..65)
        .flat_map(|x| (68..93).map(move |y| (x, y)))
        .filter(|&(x, y)| pixel(&frame, x, y)[0] < 100)
        .count();
    assert!(ink_count > 25, "text glyphs missing: {ink_count}");
    assert_ne!(pixel(&frame, 104, 78), [245, 245, 245, 255]);
    assert!(d.set_crop(rect(10, 8, 90, 78)));
    let cropped = d.render_rgba().unwrap();
    assert_eq!(
        cropped.2,
        d.render_region_preview(d.crop_bounds(), 90, 78).unwrap()
    );
    // Integral crop redraw must match the full rendered pixels for geometry sufficiently
    // far from the crop boundary, including the actual centered redaction or line.
    for (x, y) in [(12, 12), (40, 11), (70, 15), (88, 40), (20, 54)] {
        assert_eq!(pixel(&cropped, x - 10, y - 8), pixel(&frame, x, y));
    }
}
#[test]
fn pixelate_and_union_spotlights_only_sample_frozen_source_and_do_not_weaken_redaction() {
    let mut data = [200, 200, 200, 255].repeat(32 * 32);
    for y in 0..8 {
        for x in 0..8 {
            let i = (y * 32 + x) * 4;
            data[i..i + 4].copy_from_slice(if (x + y) % 2 == 0 {
                &[240, 0, 0, 255]
            } else {
                &[0, 240, 0, 255]
            });
        }
    }
    let mut d = Document::from_rgba(32, 32, data).unwrap();
    let s = Style {
        block: 4,
        ..Default::default()
    };
    d.add_layer(K::Redact, G::Box(rect(2, 2, 2, 2)), s).unwrap();
    d.add_layer(K::Blur, G::Box(rect(0, 0, 8, 8)), s).unwrap();
    d.add_layer(K::Spotlight, G::Box(rect(0, 0, 8, 8)), s)
        .unwrap();
    d.add_layer(K::Spotlight, G::Box(rect(16, 16, 8, 8)), s)
        .unwrap();
    let f = d.render_rgba().unwrap();
    assert_eq!(pixel(&f, 1, 1), [94, 94, 4, 255]);
    assert_eq!(pixel(&f, 2, 2), [17, 17, 17, 255]);
    assert_eq!(pixel(&f, 18, 18), [200, 200, 200, 255]);
    assert!(pixel(&f, 12, 12)[0] < 100);
    assert!(pixel(&f, 12, 12)[0] > 80);
}
#[test]
fn invalid_style_geometry_and_names_leave_history_unmodified() {
    let mut d = doc();
    let rev = d.visual_revision();
    assert!(
        d.add_layer(K::Line, G::Path(vec![(1., 1.)]), Style::default())
            .is_err()
    );
    assert!(
        d.add_layer(K::Rectangle, G::Box(rect(128, 0, 8, 8)), Style::default())
            .is_err()
    );
    assert!(
        d.add_layer(K::Brush, G::Path(vec![(1., f32::NAN)]), Style::default())
            .is_err()
    );
    assert!(
        d.add_layer(
            K::Ellipse,
            G::Box(rect(1, 1, 8, 8)),
            style([255, 1, 2, 255], f32::INFINITY)
        )
        .is_err()
    );
    assert_eq!(d.visual_revision(), rev);
    assert!(!d.can_undo());
    let i = d
        .add_layer(K::Rectangle, G::Box(rect(1, 1, 8, 8)), Style::default())
        .unwrap();
    assert!(d.set_layer_name(i, &"字".repeat(100)));
    assert_eq!(d.layer(i).unwrap().name.chars().count(), 64);
    assert!(!d.set_layer_name(i, "bad\0name"));
}

#[test]
fn history_is_bounded_and_stable_layer_ids_share_prior_geometry() {
    let mut d = doc();
    let i = d
        .add_layer(K::Brush, G::Path(vec![(1., 1.); 60_000]), Style::default())
        .unwrap();
    let prior = d.layers()[0].clone();
    assert!(
        d.add_layer(K::Brush, G::Path(vec![(2., 2.); 40_001]), Style::default())
            .is_err()
    );
    let r = d
        .add_layer(K::Redact, G::Box(rect(8, 8, 2, 2)), Style::default())
        .unwrap();
    for n in 0..180 {
        assert!(d.set_layer_name(r, &format!("Mask {n}")));
        assert!(Arc::ptr_eq(&prior, &d.layers()[0]));
    }
    let mut undo = 0;
    while d.undo() {
        undo += 1;
    }
    assert_eq!(undo, 128);
    assert!(d.layer(i).is_some());
    assert!(Arc::ptr_eq(&prior, &d.layers()[0]));
}

#[test]
fn pixelation_cannot_leak_rgb_from_pixels_excluded_or_solid_redacted() {
    for mask in [false, true] {
        let outputs: Vec<_> = [[255, 40, 130, 255], [3, 239, 12, 100]]
            .into_iter()
            .map(|secret| {
                let mut px = [60, 80, 100, 255].repeat(8 * 2);
                px[..4].copy_from_slice(&secret);
                let mut d = Document::from_rgba(8, 2, px).unwrap();
                // Effect precedes or follows mask in layer list; either must protect the source sample.
                if mask {
                    d.add_layer(K::Redact, G::Box(rect(0, 0, 1, 1)), Style::default())
                        .unwrap();
                }
                d.add_layer(
                    K::Blur,
                    G::Box(rect(0, 0, 8, 2)),
                    Style {
                        block: 8,
                        ..Default::default()
                    },
                )
                .unwrap();
                if !mask {
                    d.set_crop(rect(1, 0, 7, 2));
                }
                let r = d.crop_bounds();
                let raster = d.render_rgba().unwrap();
                assert_eq!(
                    raster.2,
                    d.render_region_preview(r, r.width, r.height).unwrap()
                );
                raster.2
            })
            .collect();
        assert_eq!(
            outputs[0], outputs[1],
            "secret must not influence edited output pixels, mask={mask}"
        );
    }
}
#[test]
fn dash_and_line_caps_are_painted_not_just_metadata() {
    let mut d = doc();
    let s = Style {
        color: [5, 55, 195, 255],
        stroke: 4.,
        start: Cap::Dot,
        end: Cap::Bar,
        dashed: true,
        ..Default::default()
    };
    let id = d
        .add_layer(K::Line, G::Path(vec![(20., 35.), (104., 35.)]), s)
        .unwrap();
    let dashed = d.render_rgba().unwrap();
    assert_eq!(pixel(&dashed, 20, 30), s.color);
    assert_eq!(pixel(&dashed, 104, 28), s.color);
    assert!(
        (30..90).any(|x| pixel(&dashed, x, 35) == [245, 245, 245, 255]),
        "dash gap missing"
    );
    assert!(d.set_layer_style(
        id,
        Style {
            start: Cap::None,
            end: Cap::None,
            dashed: false,
            ..s
        }
    ));
    let solid = d.render_rgba().unwrap();
    assert_eq!(pixel(&solid, 20, 30), [245, 245, 245, 255]);
    assert!((30..90).all(|x| pixel(&solid, x, 35) == s.color));
}
