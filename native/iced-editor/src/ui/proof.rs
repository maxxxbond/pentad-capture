//! Native-view qualification. No window server, clipboard, dialog, or screenshot
//! service is contacted. The only image used by ordinary tests is a synthetic
//! fixture (the same geometric sample as the existing Qt editor screenshots).
//!
//! Like iced_test's Simulator, this builds a real UserInterface, operates on its
//! real widget tree, and sends pointer events to it. We use its public low-level
//! APIs because Simulator::snapshot fixes the scale at 2 and hides the RGBA bytes.
use super::{Editor, Message, Tool, appearance};
use crate::{
    annotation::{AnnotationKind, Cap, Geometry, LayerId},
    document::{Document, PixelRect},
};
use iced::{
    Event, Pixels, Point, Rectangle, Renderer, Size, Theme, event, keyboard, mouse, window,
};
use iced_test::core::{
    clipboard,
    renderer::{Headless, Style},
    theme::Base,
    widget::{self, Operation},
};
use iced_test::{Selector, futures::futures::executor::block_on, runtime::UserInterface, selector};
use std::{borrow::Cow, fs, hint::black_box, path::PathBuf, sync::Arc, time::Instant};

const SAMPLE: &[u8] = include_bytes!("../../tests/ui_fixtures/neutral.png");
const FULL_ACTIONS: &[&str] = &[
    "open",
    "capture",
    "more",
    "select",
    "crop",
    "brush",
    "highlight",
    "line",
    "arrow",
    "rectangle",
    "ellipse",
    "text",
    "step",
    "redact",
    "blur",
    "spotlight",
    "layers",
    "undo",
    "redo",
    "save",
    "copy",
    "close",
];
const COMPACT_ACTIONS: &[&str] = &[
    "select", "crop", "redact", "more", "layers", "undo", "redo", "save", "copy", "close",
];

/// The fitted image in logical window coordinates, independently of Canvas::Program.
fn picture(v: Rectangle, crop: PixelRect) -> Rectangle {
    let k = (v.width as f64 / crop.width as f64).min(v.height as f64 / crop.height as f64);
    let w = (k * crop.width as f64) as f32;
    let h = (k * crop.height as f64) as f32;
    Rectangle {
        x: v.center_x() - w / 2.,
        y: v.center_y() - h / 2.,
        width: w,
        height: h,
    }
}
fn original_rect(d: &Document) -> PixelRect {
    let (width, height) = d.original_size();
    PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }
}
fn selection_box(fit: Rectangle, image: PixelRect, crop: PixelRect) -> Rectangle {
    let a = project(fit, image, crop.x as f32, crop.y as f32);
    let b = project(
        fit,
        image,
        (crop.x + crop.width) as f32,
        (crop.y + crop.height) as f32,
    );
    Rectangle::new(a, Size::new(b.x - a.x, b.y - a.y))
}
fn project(bounds: Rectangle, crop: PixelRect, x: f32, y: f32) -> Point {
    Point::new(
        bounds.x + bounds.width * (x - crop.x as f32) / crop.width as f32,
        bounds.y + bounds.height * (y - crop.y as f32) / crop.height as f32,
    )
}
fn editor_with_sample(width: f32, height: f32) -> Editor {
    let mut e = Editor::new();
    let _ = e.update(Message::Resize(Size::new(width, height)));
    e.install(
        Document::from_png_bytes(SAMPLE).unwrap(),
        "Sample.png".into(),
    );
    click(&mut e, "crop");
    e
}
struct Screen<'a> {
    tree: UserInterface<'a, Message, Theme, Renderer>,
    renderer: Renderer,
    cursor: mouse::Cursor,
    interaction: mouse::Interaction,
    messages: Vec<Message>,
    size: Size,
}
impl<'a> Screen<'a> {
    fn new(e: &'a Editor) -> Self {
        Self::with_backend(e, "tiny-skia")
    }
    fn with_backend(e: &'a Editor, backend: &str) -> Self {
        iced_test::renderer::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(Cow::Borrowed(appearance::GEIST));
        let mut renderer = block_on(<Renderer as Headless>::new(
            appearance::FAMILY,
            Pixels(16.),
            Some(backend),
        ))
        .unwrap_or_else(|| panic!("requested {backend} renderer unavailable"));
        assert_eq!(renderer.name(), backend, "backend selection fell back");
        let tree = UserInterface::build(e.view(), e.size, Default::default(), &mut renderer);
        Self {
            tree,
            renderer,
            size: e.size,
            messages: Vec::new(),
            cursor: mouse::Cursor::Unavailable,
            interaction: mouse::Interaction::None,
        }
    }
    fn finish(
        self,
    ) -> (
        iced_test::runtime::user_interface::Cache,
        Renderer,
        Vec<Message>,
    ) {
        (self.tree.into_cache(), self.renderer, self.messages)
    }
    fn reused(
        e: &'a Editor,
        cache: iced_test::runtime::user_interface::Cache,
        mut renderer: Renderer,
    ) -> Self {
        let tree = UserInterface::build(e.view(), e.size, cache, &mut renderer);
        Self {
            tree,
            renderer,
            messages: Vec::new(),
            cursor: mouse::Cursor::Unavailable,
            interaction: mouse::Interaction::None,
            size: e.size,
        }
    }
    fn maybe_bounds(&mut self, id: String) -> Option<Rectangle> {
        let mut op = selector::id(widget::Id::from(id.clone())).find();
        self.tree
            .operate(&self.renderer, &mut widget::operation::black_box(&mut op));
        let widget::operation::Outcome::Some(Some(target)) = op.finish() else {
            return None;
        };
        let visible = target.visible_bounds().expect("target visible");
        let actual = target.bounds();
        assert!(
            [
                visible.x - actual.x,
                visible.y - actual.y,
                visible.width - actual.width,
                visible.height - actual.height
            ]
            .into_iter()
            .all(|d| d.abs() < 0.02),
            "{id} clipped: visible {visible:?}, full {actual:?}"
        );
        Some(visible)
    }
    fn bounds(&mut self, id: String) -> Rectangle {
        self.maybe_bounds(id.clone())
            .unwrap_or_else(|| panic!("missing {id}"))
    }
    /// Scrolled children have a translated screen position even when entirely
    /// visible. Width/height must still match; a translation is not clipping.
    fn scrolled_bounds(&mut self, id: String) -> Rectangle {
        let mut op = selector::id(widget::Id::from(id.clone())).find();
        self.tree
            .operate(&self.renderer, &mut widget::operation::black_box(&mut op));
        let widget::operation::Outcome::Some(Some(target)) = op.finish() else {
            panic!("missing {id}");
        };
        let actual = target.bounds();
        let visible = target
            .visible_bounds()
            .expect("target visible after scrolling");
        assert!(
            (actual.width - visible.width).abs() < 0.02
                && (actual.height - visible.height).abs() < 0.02,
            "scrolled {id} clipped: visible {visible:?}, full {actual:?}"
        );
        visible
    }
    fn viewport(&mut self) -> Rectangle {
        self.bounds("capture-viewport".into())
    }
    fn action(&mut self, id: &str) -> Rectangle {
        self.bounds(format!("capture-action-{id}"))
    }
    fn send(&mut self, e: Event) -> event::Status {
        let (state, status) = self.tree.update(
            &[e],
            self.cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut self.messages,
        );
        if let iced_test::runtime::user_interface::State::Updated {
            mouse_interaction, ..
        } = state
        {
            self.interaction = mouse_interaction;
        }
        status[0]
    }
    fn point(&mut self, p: Point) -> event::Status {
        self.cursor = mouse::Cursor::Available(p);
        self.send(Event::Mouse(mouse::Event::CursorMoved { position: p }))
    }
    fn press(&mut self) -> event::Status {
        self.send(Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        )))
    }
    fn release(&mut self) -> event::Status {
        self.send(Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        )))
    }
    fn click(&mut self, id: &str) {
        let p = self.action(id).center();
        self.click_at(p);
    }
    fn click_control(&mut self, id: &str) {
        let p = self.bounds(id.to_owned()).center();
        self.click_at(p);
    }
    fn click_at(&mut self, p: Point) {
        self.point(p);
        self.press();
        self.release();
    }
    fn frame(&mut self, theme: &Theme, scale: f32) -> window::Screenshot {
        self.send(Event::Window(window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
        let base = theme.base();
        self.tree.draw(
            &mut self.renderer,
            theme,
            &Style {
                text_color: base.text_color,
            },
            self.cursor,
        );
        let physical = Size::new(
            (self.size.width * scale).round() as u32,
            (self.size.height * scale).round() as u32,
        );
        let rgba = self
            .renderer
            .screenshot(physical, scale, base.background_color);
        assert_eq!(rgba.len(), (physical.width * physical.height * 4) as usize);
        window::Screenshot::new(rgba, physical, scale)
    }
}
fn sample(f: &window::Screenshot, p: Point) -> [u8; 4] {
    let x = (p.x * f.scale_factor).floor() as u32;
    let y = (p.y * f.scale_factor).floor() as u32;
    assert!(x < f.size.width && y < f.size.height);
    let i = (4 * (y * f.size.width + x)) as usize;
    f.rgba[i..i + 4].try_into().unwrap()
}
fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.into_iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}
fn source_pixel(d: &Document, x: u32, y: u32) -> [u8; 4] {
    let i = 4 * (y * d.original_size().0 + x) as usize;
    d.original_rgba()[i..i + 4].try_into().unwrap()
}
fn apply(e: &mut Editor, ms: Vec<Message>) {
    assert_eq!(
        ms.len(),
        1,
        "one user gesture must emit exactly one command: {ms:?}"
    );
    let m = ms.into_iter().next().unwrap();
    // Never poll an async platform task as a side effect of a proof.
    assert!(matches!(
        m,
        Message::Apply(..)
            | Message::ResizeFrame(..)
            | Message::Annotate(..)
            | Message::MoveLayerGeometry(..)
            | Message::PickLayer(..)
            | Message::Select(_)
            | Message::Undo
            | Message::Redo
    ));
    let _ = e.update(m);
}

fn rail_actions(view: &mut Screen<'_>) -> &'static [&'static str] {
    if view.maybe_bounds("capture-action-brush".into()).is_some() {
        FULL_ACTIONS
    } else {
        COMPACT_ACTIONS
    }
}
fn click(e: &mut Editor, id: &str) {
    let mut frame = Screen::new(e);
    frame.click(id);
    let ms = std::mem::take(&mut frame.messages);
    drop(frame);
    apply(e, ms);
}

/// Local UI command: dispatch the real button but deliberately do not execute any
/// returned Task (clipboard, OS dialogs and native services are not qualified here).
fn control(e: &mut Editor, id: &str) {
    let mut view = Screen::new(e);
    view.click_control(id);
    let (_, _, mut messages) = view.finish();
    assert_eq!(messages.len(), 1, "control {id} emitted {messages:?}");
    drop(e.update(messages.pop().unwrap()));
}
fn choose_tool(e: &mut Editor, name: &str) {
    let id = format!("capture-action-{name}");
    if Screen::new(e).maybe_bounds(id.clone()).is_none() {
        control(e, "capture-action-more");
    }
    control(e, &id);
}

fn layers(e: &Editor) -> Vec<LayerId> {
    e.doc
        .as_ref()
        .unwrap()
        .layers()
        .iter()
        .map(|l| l.id)
        .collect()
}
fn layer_control(e: &mut Editor, id: LayerId, suffix: &str) {
    control(e, &format!("capture-layer-{id}{suffix}"));
}
fn out_pixel(e: &Editor, x: u32, y: u32) -> [u8; 4] {
    let d = e.doc.as_ref().unwrap();
    let crop = d.crop_bounds();
    let (w, h, rgba) = d.render_rgba().unwrap();
    assert_eq!((w, h), (crop.width, crop.height));
    let i = (4 * ((y - crop.y) * w + (x - crop.x))) as usize;
    rgba[i..i + 4].try_into().unwrap()
}

/// Use the actual focused editor/input-method event path, preserving its widget
/// tree across updates. No host IME/clipboard is involved, and the text value is
/// entirely synthetic. Ctrl+A selects the entry's existing value; the input
/// method event inserts non-ASCII text as real desktop composition would.
fn replace_text(e: &mut Editor, id: &str, value: &str) {
    let mut view = Screen::new(e);
    view.click_control(id);
    view.send(Event::Keyboard(keyboard::Event::ModifiersChanged(
        keyboard::Modifiers::COMMAND,
    )));
    view.send(keyboard_press(
        keyboard::Key::Character("a".into()),
        keyboard::Modifiers::COMMAND,
    ));
    view.send(Event::Keyboard(keyboard::Event::ModifiersChanged(
        keyboard::Modifiers::NONE,
    )));
    let status = view.send(Event::InputMethod(
        iced::advanced::input_method::Event::Commit(value.to_owned()),
    ));
    assert_eq!(
        status,
        event::Status::Captured,
        "editor input did not accept composed text"
    );
    let (_, _, messages) = view.finish();
    assert!(!messages.is_empty(), "input event never updated the draft");
    for msg in messages {
        drop(e.update(msg));
    }
}

/// Real pointer gesture with a sequence of source-space points. Different from
/// the legacy crop helper: the resulting layer/count is asserted by callers,
/// allowing both click-to-create tools and arbitrary-length freehand strokes.
fn mark(e: &mut Editor, points: &[(f32, f32)]) {
    assert!(!points.is_empty());
    let source = original_rect(e.doc.as_ref().unwrap());
    let mut view = Screen::new(e);
    let fit = picture(view.viewport(), source);
    let p = |&(x, y)| project(fit, source, x, y);
    view.point(p(&points[0]));
    let press = view.press();
    for q in &points[1..] {
        view.point(p(q));
    }
    let release = view.release();
    assert!(press == event::Status::Captured || release == event::Status::Captured);
    let (_, _, messages) = view.finish();
    assert_eq!(
        messages.len(),
        1,
        "gesture must produce exactly one local command: {messages:?}"
    );
    for msg in messages {
        drop(e.update(msg));
    }
}
fn drag(e: &mut Editor, start: (f32, f32), end: (f32, f32), interest: Option<(&Theme, f32, &str)>) {
    let c = original_rect(e.doc.as_ref().unwrap());
    let mut screen = Screen::new(e);
    let fit = picture(screen.viewport(), c);
    let from = project(fit, c, start.0, start.1);
    let to = project(fit, c, end.0, end.1);
    screen.point(from);
    assert_eq!(screen.press(), event::Status::Captured);
    assert_eq!(screen.point(to), event::Status::Captured);
    assert!(
        screen.messages.is_empty(),
        "dragging should not commit an edit on every move"
    );
    if let Some((theme, scale, name)) = interest {
        let f = screen.frame(theme, scale);
        write_if_requested(&f, name);
    }
    assert_eq!(screen.release(), event::Status::Captured);
    let ms = std::mem::take(&mut screen.messages);
    drop(screen);
    apply(e, ms);
}
fn write_if_requested(s: &window::Screenshot, name: &str) {
    let Some(dir) = std::env::var_os("PENTAD_CAPTURE_PROOF_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    let mut png = png::Encoder::new(
        std::io::BufWriter::new(fs::File::create(path).unwrap()),
        s.size.width,
        s.size.height,
    );
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut out = png.write_header().unwrap();
    out.write_image_data(&s.rgba).unwrap();
    out.finish().unwrap();
}

/// Measure visible symbol ink in the fixed SVG slot, not the full button. The slot is inside the styled
/// button. Intersect the slot with the known round button's interior: the last
/// control at 320px sits at a curved dock end, and the exposed desktop pixels
/// in its rectangular corners are not symbol ink. The slot centroid target
/// stays fixed, and the optical tolerance is unchanged.
fn rendered_ink_center(
    frame: &window::Screenshot,
    bounds: Rectangle,
    button_bounds: Rectangle,
    theme: &Theme,
    role: appearance::Role,
    enabled: bool,
) -> (f64, f64) {
    use iced::widget::button::Status;
    let style = appearance::action_style(
        theme,
        if enabled {
            Status::Active
        } else {
            Status::Disabled
        },
        role,
        bounds.width / 2.,
    );
    let base = appearance::tokens(theme).surface;
    let bg = match style.background {
        Some(iced::Background::Color(c)) => appearance::mix(base, c, c.a),
        _ => base,
    };
    let rgb = |c: iced::Color| [c.r as f64 * 255., c.g as f64 * 255., c.b as f64 * 255.];
    let bg = rgb(bg);
    let ink = rgb(style.text_color);
    let delta = std::array::from_fn::<_, 3, _>(|i| ink[i] - bg[i]);
    let norm = delta.iter().map(|d| d * d).sum::<f64>();
    let cx = f64::from(bounds.x + bounds.width / 2.);
    let cy = f64::from(bounds.y + bounds.height / 2.);
    let scale = f64::from(frame.scale_factor);
    let half_w = f64::from(bounds.width / 2.);
    let half_h = f64::from(bounds.height / 2.);
    let button_radius = f64::from(button_bounds.width.min(button_bounds.height) / 2. - 1.25);
    let mut total = 0.;
    let mut mx = 0.;
    let mut my = 0.;
    for y in ((cy - half_h) * scale).floor().max(0.) as u32
        ..((cy + half_h) * scale)
            .ceil()
            .min(f64::from(frame.size.height)) as u32
    {
        for x in ((cx - half_w) * scale).floor().max(0.) as u32
            ..((cx + half_w) * scale)
                .ceil()
                .min(f64::from(frame.size.width)) as u32
        {
            let dx = (f64::from(x) + 0.5) / scale - cx;
            let dy = (f64::from(y) + 0.5) / scale - cy;
            if dx.abs() >= half_w
                || dy.abs() >= half_h
                || dx * dx + dy * dy > button_radius * button_radius
            {
                continue;
            }
            let i = (4 * (y * frame.size.width + x)) as usize;
            let weight = (0..3)
                .map(|j| (f64::from(frame.rgba[i + j]) - bg[j]) * delta[j])
                .sum::<f64>()
                / norm;
            let weight = weight.clamp(0., 1.);
            if weight < 0.08 {
                continue;
            }
            total += weight;
            mx += dx * weight;
            my += dy * weight;
        }
    }
    assert!(
        total > 15.,
        "icon ink is missing or not distinguishable: {total}"
    );
    (mx / total, my / total)
}

fn fully_inside(inner: Rectangle, outer: Rectangle) -> bool {
    inner.x >= outer.x - 0.02
        && inner.y >= outer.y - 0.02
        && inner.x + inner.width <= outer.x + outer.width + 0.02
        && inner.y + inner.height <= outer.y + outer.height + 0.02
}
fn key_label(view: &mut Screen<'_>, frame: &window::Screenshot, name: &str, key: &str) {
    let action = view.action(name);
    let glyph = view.bounds(format!("capture-glyph-{name}"));
    let label = view.bounds(format!("capture-shortcut-{name}"));
    assert!(
        fully_inside(glyph, action),
        "{name} glyph outside hit target"
    );
    assert!(
        fully_inside(label, action),
        "{name}/{key} label outside hit target"
    );
    assert!(
        glyph.intersection(&label).is_none(),
        "{name}/{key} symbol overlaps its key label"
    );
    let mut op = (|candidate: selector::Candidate<'_>| match candidate {
        selector::Candidate::Text {
            content,
            visible_bounds: Some(b),
            ..
        } if content == key && fully_inside(b, label) => Some(b),
        _ => None,
    })
    .find();
    view.tree
        .operate(&view.renderer, &mut widget::operation::black_box(&mut op));
    let widget::operation::Outcome::Some(Some(b)) = op.finish() else {
        panic!("no real visible {key:?} text in {name} caption {label:?}");
    };
    let scale = frame.scale_factor;
    let mut min = 255.0_f32;
    let mut max = 0.0_f32;
    let mut count = 0;
    for y in ((b.y * scale).ceil() as u32)..(((b.y + b.height) * scale).floor() as u32) {
        for x in ((b.x * scale).ceil() as u32)..(((b.x + b.width) * scale).floor() as u32) {
            let i = (4 * (y * frame.size.width + x)) as usize;
            let l = 0.2126 * f32::from(frame.rgba[i])
                + 0.7152 * f32::from(frame.rgba[i + 1])
                + 0.0722 * f32::from(frame.rgba[i + 2]);
            min = min.min(l);
            max = max.max(l);
            count += 1;
        }
    }
    assert!(
        count >= 6 && max - min >= 18.,
        "{name}/{key} text is visually missing: {count} pixels, Δluma {}",
        max - min
    );
}

#[test]
fn actual_rail_glyph_ink_is_optically_centered_across_themes_and_dpi() {
    use appearance::Role;
    let mut failures = Vec::new();
    for (width, height) in [(1080, 740), (620, 480), (380, 480), (320, 360)] {
        let mut e = editor_with_sample(width as f32, height as f32);
        drag(&mut e, (180.25, 100.25), (1050.75, 590.75), None);
        click(&mut e, "redact");
        drag(&mut e, (643.25, 386.25), (764.75, 537.75), None);
        click(&mut e, "undo");
        click(&mut e, "select");
        for theme in [Theme::Dark, Theme::Light] {
            for scale in [1., 1.25, 1.5, 2.] {
                e.preview_scale = scale;
                let mut view = Screen::new(&e);
                let frame = view.frame(&theme, scale);
                for &name in rail_actions(&mut view) {
                    let role = match name {
                        "select" => Role::Selected,
                        "copy" => Role::Primary,
                        _ => Role::Plain,
                    };
                    let button = view.action(name);
                    let bounds = view.bounds(format!("capture-glyph-{name}"));
                    assert!(
                        fully_inside(bounds, button),
                        "{name} shape slot outside button"
                    );
                    let (x, y) = rendered_ink_center(&frame, bounds, button, &theme, role, true);
                    println!("{width}px {theme:?} {scale}× {name}: ({x:.3}, {y:.3})");
                    if x.abs() > 0.78 || y.abs() > 0.78 {
                        failures.push(format!(
                            "{name} ({x:.2},{y:.2}) {width}px {theme:?} {scale}×"
                        ));
                    }
                }
                drop(view);
                e.busy = Some(super::Busy::Copying);
                let mut view = Screen::new(&e);
                let frame = view.frame(&theme, scale);
                let bounds = view.bounds("capture-glyph-copy".into());
                let button = view.action("copy");
                let (x, y) =
                    rendered_ink_center(&frame, bounds, button, &theme, Role::Working, false);
                println!("{width}px {theme:?} {scale}× pending: ({x:.3}, {y:.3})");
                if x.abs() > 0.78 || y.abs() > 0.78 {
                    failures.push(format!(
                        "pending ({x:.2},{y:.2}) {width}px {theme:?} {scale}×"
                    ));
                }
                drop(view);
                e.busy = None;
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn editor_renders_in_both_themes_at_four_widths_no_clipped_controls() {
    for (width, height) in [(1080, 740), (620, 480), (380, 480), (320, 360)] {
        let mut e = editor_with_sample(width as f32, height as f32);
        drag(&mut e, (180.25, 100.25), (1050.75, 590.75), None);
        click(&mut e, "redact");
        assert_eq!(e.tool, Tool::Redact);
        drag(&mut e, (643.25, 386.25), (764.75, 537.75), None);
        click(&mut e, "select"); // render the actual handles of the active region
        for (name, theme) in [("dark", Theme::Dark), ("light", Theme::Light)] {
            let mut view = Screen::new(&e);
            let dock = view.bounds("capture-dock".into());
            let mut hits = Vec::new();
            let actions = rail_actions(&mut view);
            if width <= 380 {
                assert_eq!(actions, COMPACT_ACTIONS);
            }
            if width >= 1080 {
                assert_eq!(actions, FULL_ACTIONS);
            }
            for &action in actions {
                let b = view.action(action);
                assert!(
                    b.width >= 24. && b.height >= 24.,
                    "{action}: unusable target {b:?}"
                );
                assert!(
                    b.x >= 0.
                        && b.y >= 0.
                        && b.x + b.width <= width as f32 + 0.01
                        && b.y + b.height <= height as f32 + 0.01,
                    "{action} outside {width}x{height}: {b:?}"
                );
                assert!(
                    dock.contains(b.center()),
                    "{action} not in attached dock: {b:?}, dock {dock:?}"
                );
                for (other, q) in &hits {
                    assert!(
                        b.intersection(q).is_none(),
                        "{action} overlaps {other} at {width} px"
                    );
                }
                hits.push((action, b));
            }
            let d = e.doc.as_ref().unwrap();
            let c = original_rect(d);
            let v = view.viewport();
            let fit = picture(v, c);
            let region = selection_box(fit, c, d.crop_bounds());
            // This middle-of-frame selection leaves room below in every sample.
            let gap = dock.y - (region.y + region.height);
            assert!(
                (1.0..=18.0).contains(&gap),
                "toolbar not docked just below crop at {width}px: gap={gap}, crop {region:?}, dock {dock:?}"
            );
            assert!(
                fit.height > 100. && fit.width > 200.,
                "canvas collapsed at {width}"
            );
            let f = view.frame(&theme, 1.);
            assert_eq!(f.size, Size::new(width, height));
            // Non-selected ORIGINAL content is intentionally visible but dimmed in
            // the Shell editor; the selected image must retain its source colors.
            let p = project(fit, c, 1100., 110.);
            let context = sample(&f, p);
            let original = source_pixel(d, 1100, 110);
            assert!(
                u16::from(context[0]) + 8 < u16::from(original[0]),
                "no dimmed crop context at {width}/{name}: {context:?}"
            );
            let red = sample(&f, project(fit, c, 704., 450.));
            assert!(
                near(red, [17, 17, 17, 255]),
                "redaction missing in {name}/{width}: {red:?}"
            );
            for (x, y) in [(300, 370), (205, 155), (940, 450), (1010, 560)] {
                let got = sample(&f, project(fit, c, x as f32, y as f32));
                let want = source_pixel(d, x, y);
                assert!(
                    near(got, want),
                    "{name}/{width}: ({x},{y}) in preview {got:?}, original {want:?}"
                );
            }
            write_if_requested(&f, &format!("capture-iced-{name}-{width}"));
        }
    }
}

/// An inactive control still occupies toolbar space: pressing it must never start
/// a selection on the image underneath, even if the pointer leaves the toolbar.
#[test]
fn disabled_dock_control_does_not_start_a_canvas_gesture() {
    let e = editor_with_sample(620., 382.);
    assert!(!e.doc.as_ref().unwrap().can_undo());
    let mut view = Screen::new(&e);
    let b = view.action("undo");
    let source = original_rect(e.doc.as_ref().unwrap());
    let fitted = picture(view.viewport(), source);
    assert!(
        fitted.contains(b.center()),
        "test requires an over-image dock"
    );
    view.point(b.center());
    assert!(matches!(
        view.interaction,
        mouse::Interaction::Idle | mouse::Interaction::None
    ));
    view.press();
    view.point(fitted.center());
    view.release();
    assert!(
        view.messages.is_empty(),
        "disabled tool clicked through to image: {:?}",
        view.messages
    );
}

/// A control must respond across its visible footprint, not just its central
/// hit radius. In Redact mode the resize grips are still drawn and draggable.
/// Outside the selection, redaction and move cursors must not promise a gesture.
#[test]
fn edge_handle_endpoints_resize_and_cursors_match_actions() {
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (180.25, 100.25), (940.75, 590.75), None);
    click(&mut e, "redact");
    let before = e.doc.as_ref().unwrap().crop_bounds();
    // At 1080px the scene has a 0.9 logical-points/source-pixel scale.
    // 7.5 logical px from each grip's center is visibly within its 16px length.
    let mut view = Screen::new(&e);
    let source = original_rect(e.doc.as_ref().unwrap());
    let fitted = picture(view.viewport(), source);
    let r = selection_box(fitted, source, before);
    let outside = project(fitted, source, 80., 90.);
    view.point(outside);
    assert!(
        matches!(
            view.interaction,
            mouse::Interaction::Idle | mouse::Interaction::None
        ),
        "redaction promises a gesture outside crop"
    );
    view.point(r.center());
    assert_eq!(view.interaction, mouse::Interaction::Crosshair);
    let copy = view.action("copy").center();
    view.point(copy);
    assert_eq!(view.interaction, mouse::Interaction::Pointer);
    let grip = view.bounds("capture-dock-grip".into()).center();
    view.point(grip);
    assert_eq!(view.interaction, mouse::Interaction::Grab);
    let start = Point::new(r.center_x() + 7.5, r.y);
    view.point(start);
    assert_eq!(view.interaction, mouse::Interaction::ResizingVertically);
    assert_eq!(view.press(), event::Status::Captured);
    view.point(Point::new(start.x, start.y + 45.25));
    assert_eq!(view.release(), event::Status::Captured);
    let (_, _, messages) = view.finish();
    assert!(matches!(messages.as_slice(), [Message::ResizeFrame(..)]));
    apply(&mut e, messages);
    let top = e.doc.as_ref().unwrap().crop_bounds();
    assert_eq!(
        (top.x, top.y, top.width, top.height),
        (before.x, before.y + 50, before.width, before.height - 50)
    );

    let mut view = Screen::new(&e);
    let r = selection_box(picture(view.viewport(), source), source, top);
    let start = Point::new(r.x, r.center_y() + 7.5);
    view.point(start);
    assert_eq!(view.interaction, mouse::Interaction::ResizingHorizontally);
    assert_eq!(view.press(), event::Status::Captured);
    view.point(Point::new(start.x + 36.2, start.y));
    assert_eq!(view.release(), event::Status::Captured);
    let (_, _, messages) = view.finish();
    assert!(matches!(messages.as_slice(), [Message::ResizeFrame(..)]));
    apply(&mut e, messages);
    let final_rect = e.doc.as_ref().unwrap().crop_bounds();
    assert_eq!(
        (
            final_rect.x,
            final_rect.y,
            final_rect.width,
            final_rect.height
        ),
        (top.x + 40, top.y, top.width - 40, top.height)
    );
    assert_eq!(e.doc.as_ref().unwrap().redactions().count(), 0);
    click(&mut e, "select");
    let mut view = Screen::new(&e);
    view.point(outside);
    assert!(
        matches!(
            view.interaction,
            mouse::Interaction::Idle | mouse::Interaction::None
        ),
        "move promises a gesture outside crop"
    );
    view.point(r.center());
    assert_eq!(view.interaction, mouse::Interaction::Move);
}

fn keyboard_press(key: keyboard::Key, modifiers: keyboard::Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

/// Feed the same subscription callback used in the actual event loop, not a
/// direct shortcut-to-update call. Do not poll tasks that could contact the host.
fn send_keyboard(e: &mut Editor, key: keyboard::Key, modifiers: keyboard::Modifiers) {
    let mut view = Screen::new(e);
    let event = keyboard_press(key, modifiers);
    let status = view.send(event.clone());
    let (_, _, mut messages) = view.finish();
    messages.extend(if e.dragging_dock {
        super::routed_event(event, status, window::Id::unique())
    } else {
        super::core_event(event, status, window::Id::unique())
    });
    for msg in messages {
        drop(e.update(msg));
    }
}

const TOOL_KEYS: &[(&str, Tool, &str)] = &[
    ("select", Tool::Select, "V"),
    ("crop", Tool::Crop, "C"),
    ("brush", Tool::Brush, "B"),
    ("highlight", Tool::Highlight, "H"),
    ("line", Tool::Line, "L"),
    ("arrow", Tool::Arrow, "A"),
    ("rectangle", Tool::Rectangle, "R"),
    ("ellipse", Tool::Ellipse, "O"),
    ("text", Tool::Text, "T"),
    ("step", Tool::Step, "N"),
    ("redact", Tool::Redact, "X"),
    ("blur", Tool::Blur, "P"),
    ("spotlight", Tool::Spotlight, "F"),
];

#[test]
fn tool_and_panel_shortcuts_dispatch_through_real_keyboard_events() {
    for (w, h) in [(1080., 740.), (320., 360.)] {
        let mut e = editor_with_sample(w, h);
        let original = e.doc.as_ref().unwrap().original_rgba();
        let crop = e.doc.as_ref().unwrap().crop_bounds();
        for &(_, tool, key) in TOOL_KEYS {
            assert_eq!(tool.shortcut(), key);
            send_keyboard(
                &mut e,
                keyboard::Key::Character(key.to_ascii_lowercase().into()),
                keyboard::Modifiers::NONE,
            );
            assert_eq!(e.tool, tool, "{key} did not select {tool:?} at {w}×{h}");
            assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
            assert!(layers(&e).is_empty());
            assert!(Arc::ptr_eq(
                &original,
                &e.doc.as_ref().unwrap().original_rgba()
            ));
        }
        for (key, expected) in [("K", true), ("k", false)] {
            send_keyboard(
                &mut e,
                keyboard::Key::Character(key.into()),
                keyboard::Modifiers::NONE,
            );
            assert_eq!(e.layers_open, expected, "layers shortcut");
        }
        send_keyboard(
            &mut e,
            keyboard::Key::Character("m".into()),
            keyboard::Modifiers::NONE,
        );
        assert!(e.tools_open, "M did not open More");
        send_keyboard(
            &mut e,
            keyboard::Key::Character("M".into()),
            keyboard::Modifiers::NONE,
        );
        assert!(!e.tools_open, "M did not close More");
        send_keyboard(
            &mut e,
            keyboard::Key::Character("m".into()),
            keyboard::Modifiers::NONE,
        );
        assert!(e.tools_open);
        send_keyboard(
            &mut e,
            keyboard::Key::Character("X".into()),
            keyboard::Modifiers::NONE,
        );
        assert_eq!(e.tool, Tool::Redact);
        assert!(!e.tools_open, "the tool accelerator must dismiss More");
    }
}

#[test]
fn capture_menu_blocks_edit_shortcuts_until_dismissed() {
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (180.25, 100.25), (940.75, 590.75), None);
    click(&mut e, "redact");
    let before = e.doc.as_ref().unwrap().crop_bounds();
    let mut view = Screen::new(&e);
    view.click("capture");
    let (_, _, mut messages) = view.finish();
    assert!(matches!(messages.as_slice(), [Message::ToggleCapture]));
    drop(e.update(messages.pop().unwrap()));
    assert!(e.capture_menu);

    for (key, modifiers) in [
        ("z", keyboard::Modifiers::COMMAND),
        ("y", keyboard::Modifiers::COMMAND),
        ("c", keyboard::Modifiers::COMMAND),
        ("s", keyboard::Modifiers::COMMAND),
        ("o", keyboard::Modifiers::COMMAND),
        ("v", keyboard::Modifiers::NONE),
        ("c", keyboard::Modifiers::NONE),
        ("b", keyboard::Modifiers::NONE),
        ("h", keyboard::Modifiers::NONE),
        ("l", keyboard::Modifiers::NONE),
        ("a", keyboard::Modifiers::NONE),
        ("r", keyboard::Modifiers::NONE),
        ("o", keyboard::Modifiers::NONE),
        ("t", keyboard::Modifiers::NONE),
        ("n", keyboard::Modifiers::NONE),
        ("x", keyboard::Modifiers::NONE),
        ("p", keyboard::Modifiers::NONE),
        ("f", keyboard::Modifiers::NONE),
        ("k", keyboard::Modifiers::NONE),
        ("m", keyboard::Modifiers::NONE),
    ] {
        send_keyboard(&mut e, keyboard::Key::Character(key.into()), modifiers);
        assert!(
            e.capture_menu,
            "{key} unexpectedly dismissed modal capture picker"
        );
        assert_eq!(
            e.doc.as_ref().unwrap().crop_bounds(),
            before,
            "hidden edit from {key}"
        );
        assert_eq!(e.tool, Tool::Redact);
        assert!(!e.layers_open && !e.tools_open);
        assert!(
            e.busy.is_none(),
            "{key} launched background operation through modal"
        );
        assert!(e.doc.as_ref().unwrap().can_undo());
    }
    send_keyboard(
        &mut e,
        keyboard::Key::Named(keyboard::key::Named::Escape),
        keyboard::Modifiers::NONE,
    );
    assert!(!e.capture_menu);
    send_keyboard(
        &mut e,
        keyboard::Key::Character("z".into()),
        keyboard::Modifiers::COMMAND,
    );
    assert_eq!(
        e.doc.as_ref().unwrap().crop_bounds(),
        original_rect(e.doc.as_ref().unwrap())
    );
    send_keyboard(
        &mut e,
        keyboard::Key::Character("z".into()),
        keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT,
    );
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), before);
}

#[test]
fn escape_or_focus_loss_cancels_canvas_drags_and_escape_releases_dock() {
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (180.25, 100.25), (940.75, 590.75), None);
    let crop = e.doc.as_ref().unwrap().crop_bounds();
    let source = original_rect(e.doc.as_ref().unwrap());
    for cancel in [
        keyboard_press(
            keyboard::Key::Named(keyboard::key::Named::Escape),
            keyboard::Modifiers::NONE,
        ),
        Event::Window(window::Event::Unfocused),
    ] {
        let mut view = Screen::new(&e);
        let fit = picture(view.viewport(), source);
        view.point(project(fit, source, 350., 150.));
        assert_eq!(view.press(), event::Status::Captured);
        view.point(project(fit, source, 690., 400.));
        let status = view.send(cancel.clone());
        let (cache, renderer, mut messages) = view.finish();
        messages.extend(super::core_event(cancel, status, window::Id::unique()));
        for msg in messages {
            drop(e.update(msg));
        }
        assert!(
            e.pending.is_none(),
            "cancelling the gesture should not ask to discard the document"
        );
        let mut view = Screen::reused(&e, cache, renderer);
        view.point(project(fit, source, 720., 430.));
        view.release();
        assert!(view.messages.is_empty(), "cancelled drag emitted an edit");
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
    }
    let mut view = Screen::new(&e);
    let before_dock = view.bounds("capture-dock".into());
    let active = selection_box(picture(view.viewport(), source), source, crop);
    let grip = view.bounds("capture-dock-grip".into()).center();
    view.point(grip);
    assert_eq!(view.press(), event::Status::Captured);
    let (_, _, mut messages) = view.finish();
    assert!(matches!(messages.as_slice(), [Message::GrabDock]));
    drop(e.update(messages.pop().unwrap()));
    assert!(e.dragging_dock);
    let pos = Point::new(active.x - 20., active.center_y());
    let mut view = Screen::new(&e);
    let event = Event::Mouse(mouse::Event::CursorMoved { position: pos });
    view.cursor = mouse::Cursor::Available(pos);
    let status = view.send(event.clone());
    let (_, _, mut messages) = view.finish();
    messages.extend(super::routed_event(event, status, window::Id::unique()));
    for msg in messages {
        drop(e.update(msg));
    }
    let moved_dock = Screen::new(&e).bounds("capture-dock".into());
    assert_ne!(before_dock, moved_dock);
    send_keyboard(
        &mut e,
        keyboard::Key::Named(keyboard::key::Named::Escape),
        keyboard::Modifiers::NONE,
    );
    assert!(
        !e.dragging_dock,
        "Escape left toolbar attached to the pointer"
    );
    assert_eq!(before_dock, Screen::new(&e).bounds("capture-dock".into()));
    assert!(e.pending.is_none());
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
}
#[test]
fn moving_and_resizing_selection_repositions_its_toolbar_and_can_be_undone() {
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (210.25, 120.25), (699.75, 489.75), None);
    let initial = e.doc.as_ref().unwrap().crop_bounds();
    let dock = |e: &Editor| Screen::new(e).bounds("capture-dock".into());
    let first = dock(&e);
    click(&mut e, "select");
    drag(&mut e, (415.25, 260.25), (555.25, 315.25), None);
    let translated = PixelRect {
        x: initial.x + 140,
        y: initial.y + 55,
        ..initial
    };
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), translated);
    let moved = dock(&e);
    assert!(
        (moved.y - first.y - 49.5).abs() < 2.,
        "dock did not follow translated region: {first:?}, {moved:?}"
    );
    // Resize via the actual right-edge handle, not a second selection created by the crop tool.
    let right = (translated.x + translated.width) as f32;
    let mid = translated.y as f32 + translated.height as f32 / 2.;
    drag(&mut e, (right, mid), (right + 71.5, mid + 4.), None);
    let resized = e.doc.as_ref().unwrap().crop_bounds();
    assert_eq!(
        (resized.x, resized.y, resized.height),
        (translated.x, translated.y, translated.height)
    );
    assert_eq!(resized.width, translated.width + 72);
    click(&mut e, "undo");
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), translated);
    click(&mut e, "undo");
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), initial);
}
/// Replay the actual MouseArea press and native subscription callback. Reuse the
/// widget tree and renderer across each Elm update, as the real window loop does.
#[test]
fn grip_relocates_dock_to_all_four_edges_without_editing_image() {
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (240.25, 145.25), (930.75, 570.75), None);
    let crop = e.doc.as_ref().unwrap().crop_bounds();
    let mut saved = None;
    let win = window::Id::unique();
    for edge in ["left", "top", "right", "bottom"] {
        let mut v = Screen::new(&e);
        let source = original_rect(e.doc.as_ref().unwrap());
        let area = selection_box(picture(v.viewport(), source), source, crop);
        let a = v.bounds("capture-dock-grip".into()).center();
        drop(v);
        let b = match edge {
            "left" => Point::new(area.x - 20., area.center_y()),
            "right" => Point::new(area.x + area.width + 20., area.center_y()),
            "top" => Point::new(area.center_x(), area.y - 20.),
            _ => Point::new(area.center_x(), area.y + area.height + 20.),
        };
        for (pt, event) in [
            (a, mouse::Event::ButtonPressed(mouse::Button::Left)),
            (b, mouse::Event::CursorMoved { position: b }),
            (b, mouse::Event::ButtonReleased(mouse::Button::Left)),
        ] {
            let hooked = e.dragging_dock;
            let mut view = if let Some((cache, renderer)) = saved.take() {
                Screen::reused(&e, cache, renderer)
            } else {
                Screen::new(&e)
            };
            view.cursor = mouse::Cursor::Available(pt);
            let event = Event::Mouse(event);
            let status = view.send(event.clone());
            let (cache, r, mut messages) = view.finish();
            saved = Some((cache, r));
            let sub = if hooked {
                super::routed_event(event, status, win)
            } else {
                super::core_event(event, status, win)
            };
            messages.extend(sub);
            for m in messages {
                assert!(
                    matches!(
                        m,
                        Message::GrabDock | Message::DockPointer(_) | Message::ReleaseDock
                    ),
                    "grip emitted unrelated edit: {m:?}"
                );
                let _ = e.update(m);
            }
        }
        assert!(!e.dragging_dock);
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
        let mut v = Screen::new(&e);
        let dock = v.bounds("capture-dock".into());
        let gap = match edge {
            "left" => area.x - dock.x - dock.width,
            "right" => dock.x - area.x - area.width,
            "top" => area.y - dock.y - dock.height,
            _ => dock.y - area.y - area.height,
        };
        assert!(
            (gap - 10.).abs() < 1.,
            "{edge} gap={gap}, bounds {dock:?}, selection {area:?}"
        );
        assert_eq!(
            dock.width > dock.height,
            matches!(edge, "top" | "bottom"),
            "{edge} tool orientation"
        );
        let frame = v.frame(&Theme::Dark, 1.);
        for &name in rail_actions(&mut v) {
            let hit = v.action(name);
            assert!(dock.contains(hit.center()));
        }
        if edge == "right" {
            write_if_requested(&frame, "capture-iced-right-dock");
        }
    }
}

#[test]
fn real_crop_redact_undo_redo_and_copy_dispatch_are_source_pixel_correct() {
    for (w, h, scale) in [(1080., 740., 1.), (620., 480., 1.25), (380., 480., 1.5)] {
        let mut e = editor_with_sample(w, h);
        e.preview_scale = scale;
        let original = e.doc.as_ref().unwrap().original_rgba();
        // Non-integer source coordinates avoid ambiguous boundary snapping; backwards
        // and forwards gestures deliberately cover the same integer output pixels.
        let crop = PixelRect {
            x: 100,
            y: 56,
            width: 901,
            height: 595,
        };
        drag(
            &mut e,
            (1000.75, 650.75),
            (100.25, 56.25),
            (w == 1080.).then_some((&Theme::Dark, scale, "capture-iced-crop-gesture")),
        );
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
        click(&mut e, "redact");
        drag(&mut e, (625.25, 378.25), (772.75, 552.75), None);
        let masks: Vec<_> = e.doc.as_ref().unwrap().redactions().collect();
        assert_eq!(
            masks,
            [PixelRect {
                x: 625,
                y: 378,
                width: 148,
                height: 175
            }]
        );
        let d = e.doc.as_ref().unwrap();
        assert!(Arc::ptr_eq(&original, &d.original_rgba()));
        let mut view = Screen::new(&e);
        let v = view.viewport();
        let image = original_rect(d);
        let fit = picture(v, image);
        let frame = view.frame(&Theme::Dark, scale);
        write_if_requested(&frame, &format!("capture-iced-cropped-{}", w as u32));
        for (x, y) in [(180, 120), (310, 370), (940, 470), (985, 610), (705, 450)] {
            let rgb = sample(&frame, project(fit, image, x as f32, y as f32));
            let expected = if (x, y) == (705, 450) {
                [17, 17, 17, 255]
            } else {
                source_pixel(d, x, y)
            };
            assert!(
                near(rgb, expected),
                "cropped preview {scale}× at {x},{y}: {rgb:?} vs {expected:?}"
            );
        }
        let p = project(fit, image, 1150., 130.);
        let dimmed = sample(&frame, p);
        let normal = source_pixel(d, 1150, 130);
        assert!(
            u16::from(dimmed[0]) + 8 < u16::from(normal[0]),
            "excluded source should be dimmed on the editing stage, got {dimmed:?}, source {normal:?}"
        );
        let painted = d.render_rgba().unwrap();
        assert_eq!((painted.0, painted.1), (901, 595));
        for (x, y) in [(624, 378), (625, 378), (772, 552), (773, 552), (625, 553)] {
            let off = 4 * ((y - crop.y) * crop.width + (x - crop.x)) as usize;
            let expected = if (625..773).contains(&x) && (378..553).contains(&y) {
                [17, 17, 17, 255]
            } else {
                source_pixel(d, x, y)
            };
            assert_eq!(
                painted.2[off..off + 4],
                expected,
                "export edge ({x},{y}) at {scale}×"
            );
        }
        let decoded = Document::from_png_bytes(&d.encode_png().unwrap()).unwrap();
        assert_eq!(decoded.original_rgba().as_slice(), painted.2.as_slice());
        drop(view);
        click(&mut e, "undo");
        assert_eq!(e.doc.as_ref().unwrap().redactions().count(), 0);
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
        click(&mut e, "redo");
        assert_eq!(
            e.doc.as_ref().unwrap().redactions().collect::<Vec<_>>(),
            masks
        );
        click(&mut e, "undo");
        click(&mut e, "undo");
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds().width, 1200);
        click(&mut e, "redo");
        click(&mut e, "redo");
        let mut screen = Screen::new(&e);
        screen.click("copy");
        assert!(matches!(screen.messages.as_slice(), [Message::Copy]));
        let m = screen.messages.pop().unwrap();
        drop(screen);
        // Verifies the actual button/busy state; ownership of a desktop clipboard is a separate integration test.
        let pending_copy = e.update(m);
        assert_eq!(e.busy, Some(super::Busy::Copying));
        drop(pending_copy);
    }
}

/// A one-color crop on a contrasting sentinel detects sampling outside the source
/// rectangle inside the active selection, while allowing intentional dimmed context
/// outside. The tiny raster is displayed at a high zoom (one texel fills many screen pixels).
#[test]
fn zoomed_crop_never_displays_excluded_sentinel_pixels() {
    for dpi in [1.0, 1.25, 1.5] {
        let mut pixels = [255u8, 0, 255, 255].repeat(8 * 4);
        for y in 1..3 {
            for x in 3..5 {
                let i = 4 * (8 * y + x);
                pixels[i..i + 4].copy_from_slice(&[0, 255, 60, 255]);
            }
        }
        let mut e = Editor::new();
        let _ = e.update(Message::Resize(Size::new(380., 480.)));
        e.preview_scale = dpi;
        e.install(
            Document::from_rgba(8, 4, pixels).unwrap(),
            "Sentinel.png".into(),
        );
        click(&mut e, "crop");
        drag(&mut e, (3.125, 1.125), (4.875, 2.875), None);
        assert_eq!(
            e.doc.as_ref().unwrap().crop_bounds(),
            PixelRect {
                x: 3,
                y: 1,
                width: 2,
                height: 2
            }
        );
        let mut screen = Screen::new(&e);
        let full = original_rect(e.doc.as_ref().unwrap());
        let fit = picture(screen.viewport(), full);
        let area = selection_box(fit, full, e.doc.as_ref().unwrap().crop_bounds());
        let f = screen.frame(&Theme::Dark, dpi);
        let mut scanned = 0;
        let edge = 4.; // do not sample the deliberate one-pixel frame/three-pixel handles
        for y in (((area.y + edge) * dpi).ceil() as u32)
            ..(((area.y + area.height - edge) * dpi).floor() as u32)
        {
            for x in (((area.x + edge) * dpi).ceil() as u32)
                ..(((area.x + area.width - edge) * dpi).floor() as u32)
            {
                let idx = ((y * f.size.width + x) * 4) as usize;
                let pixel: &[u8] = &f.rgba[idx..idx + 4];
                if pixel != [0, 255, 60, 255] {
                    write_if_requested(&f, &format!("sentinel-leak-{dpi}"));
                }
                assert!(
                    !(pixel[0] > 160 && pixel[1] < 90 && pixel[2] > 160),
                    "excluded magenta painted inside crop at ({x},{y}), {dpi}×"
                );
                assert_eq!(
                    pixel,
                    [0, 255, 60, 255],
                    "solid green texel shows a seam inside crop at ({x},{y}), {dpi}×"
                );
                scanned += 1;
            }
        }
        assert!(scanned > 1000);
        let outside = sample(&f, project(fit, full, 0.5, 0.5));
        assert!(
            outside[0] > 35 && outside[0] < 247 && outside[1] < 40,
            "outside sentinel should show dimmed context, {outside:?} at {dpi}×"
        );
    }
}
/// Winit converts native physical pointer coordinates to logical positions exactly
/// once. Send those same logical values to the real widget, not idealized image-space
/// coordinates, then check the source pixels against an independent inverse transform.
#[test]
fn integer_physical_pointer_positions_at_fractional_scale() {
    for dpi in [1.25f32, 1.5] {
        let mut e = editor_with_sample(620., 480.);
        e.preview_scale = dpi;
        click(&mut e, "redact");
        let doc = e.doc.as_ref().unwrap();
        let crop = doc.crop_bounds();
        let mut view = Screen::new(&e);
        let fit = picture(view.viewport(), crop);
        let phy = |p: Point| Point::new((p.x * dpi).round(), (p.y * dpi).round());
        let logical = |p: Point| Point::new(p.x / dpi, p.y / dpi);
        let a = phy(project(fit, crop, 246.3, 188.4));
        let b = phy(project(fit, crop, 913.8, 604.2));
        let x1 = ((f64::from(a.x) / f64::from(dpi) - f64::from(fit.x)) * 1200.
            / f64::from(fit.width))
        .floor() as u32;
        let y1 = ((f64::from(a.y) / f64::from(dpi) - f64::from(fit.y)) * 740.
            / f64::from(fit.height))
        .floor() as u32;
        let x2 = ((f64::from(b.x) / f64::from(dpi) - f64::from(fit.x)) * 1200.
            / f64::from(fit.width))
        .ceil() as u32;
        let y2 = ((f64::from(b.y) / f64::from(dpi) - f64::from(fit.y)) * 740.
            / f64::from(fit.height))
        .ceil() as u32;
        view.point(logical(b));
        assert_eq!(view.press(), event::Status::Captured);
        view.point(logical(a));
        assert_eq!(view.release(), event::Status::Captured);
        let messages = std::mem::take(&mut view.messages);
        drop(view);
        apply(&mut e, messages);
        let got: Vec<_> = e.doc.as_ref().unwrap().redactions().collect();
        assert_eq!(
            got,
            [PixelRect {
                x: x1,
                y: y1,
                width: x2 - x1,
                height: y2 - y1
            }],
            "native pointer at {dpi}×"
        );
    }
}

#[test]
fn compact_tool_picker_reaches_every_hidden_editor_mode_without_clipping() {
    let hidden = [
        ("brush", AnnotationKind::Brush),
        ("highlight", AnnotationKind::Highlight),
        ("line", AnnotationKind::Line),
        ("arrow", AnnotationKind::Arrow),
        ("rectangle", AnnotationKind::Rectangle),
        ("ellipse", AnnotationKind::Ellipse),
        ("text", AnnotationKind::Text),
        ("step", AnnotationKind::Step),
        ("blur", AnnotationKind::Blur),
        ("spotlight", AnnotationKind::Spotlight),
    ];
    for (w, h) in [(320., 360.), (380., 480.), (620., 480.)] {
        let mut e = editor_with_sample(w, h);
        drag(&mut e, (160.25, 110.25), (900.75, 520.75), None);
        let expected = e.doc.as_ref().unwrap().crop_bounds();
        let mut view = Screen::new(&e);
        assert_eq!(rail_actions(&mut view), COMPACT_ACTIONS);
        drop(view);
        control(&mut e, "capture-action-more");
        let mut view = Screen::new(&e);
        let mut hits = Vec::new();
        for id in hidden
            .iter()
            .map(|(name, _)| *name)
            .chain(["open", "capture"])
        {
            let b = view.action(id);
            assert!(b.width >= 24. && b.height >= 24., "compact {id}: {b:?}");
            assert!(
                b.x >= 0. && b.y >= 0. && b.x + b.width <= w + 0.02 && b.y + b.height <= h + 0.02,
                "compact {id} outside window at {w}×{h}: {b:?}"
            );
            for other in &hits {
                assert!(
                    b.intersection(other).is_none(),
                    "overlapping compact controls {id}: {b:?} and {other:?}"
                );
            }
            hits.push(b);
        }
        let frame = view.frame(&Theme::Dark, 1.);
        for &(name, _, key) in TOOL_KEYS
            .iter()
            .filter(|(name, _, _)| hidden.iter().any(|(id, _)| id == name))
        {
            key_label(&mut view, &frame, name, key);
        }
        write_if_requested(&frame, &format!("capture-iced-tool-picker-{}", w as u32));
        drop(view);
        // A real mode choice must dismiss the picker; reopening exposes all of
        // the other tools. Only the tool changes, not document/crop/history.
        for (i, (name, kind)) in hidden.iter().enumerate() {
            if i > 0 {
                control(&mut e, "capture-action-more");
            }
            control(&mut e, &format!("capture-action-{name}"));
            assert!(
                !e.tools_open,
                "compact picker failed to dismiss after {name}"
            );
            assert_eq!(e.tool.kind(), Some(*kind));
            assert_eq!(expected, e.doc.as_ref().unwrap().crop_bounds());
            assert!(layers(&e).is_empty());
        }
    }
}

#[test]
fn full_annotation_tools_commit_real_layers_and_export_pixels() {
    let mut e = editor_with_sample(1440., 900.);
    drag(&mut e, (130.25, 90.25), (1070.75, 640.75), None);
    let original = e.doc.as_ref().unwrap().original_rgba();
    let cropped = e.doc.as_ref().unwrap().crop_bounds();
    let cases: [(&str, AnnotationKind, &[(f32, f32)]); 10] = [
        (
            "brush",
            AnnotationKind::Brush,
            &[(200., 200.), (220., 250.), (260., 210.), (280., 240.)],
        ),
        (
            "highlight",
            AnnotationKind::Highlight,
            &[(330., 190.), (465., 220.)],
        ),
        ("line", AnnotationKind::Line, &[(200., 320.), (310., 320.)]),
        (
            "arrow",
            AnnotationKind::Arrow,
            &[(340., 310.), (450., 350.)],
        ),
        (
            "rectangle",
            AnnotationKind::Rectangle,
            &[(500., 190.), (610., 250.)],
        ),
        (
            "ellipse",
            AnnotationKind::Ellipse,
            &[(650., 190.), (780., 260.)],
        ),
        ("step", AnnotationKind::Step, &[(215., 410.)]),
        (
            "redact",
            AnnotationKind::Redact,
            &[(510., 310.), (620., 350.)],
        ),
        ("blur", AnnotationKind::Blur, &[(640., 320.), (760., 400.)]),
        (
            "spotlight",
            AnnotationKind::Spotlight,
            &[(180., 130.), (980., 520.)],
        ),
    ];
    for (i, (tool, kind, points)) in cases.into_iter().enumerate() {
        choose_tool(&mut e, tool);
        mark(&mut e, points);
        let d = e.doc.as_ref().unwrap();
        assert_eq!(
            d.layers().len(),
            i + 1,
            "{tool} did not add exactly one layer"
        );
        assert_eq!(d.layers().last().unwrap().kind, kind);
        assert_eq!(d.crop_bounds(), cropped);
        assert!(Arc::ptr_eq(&original, &d.original_rgba()));
        if kind == AnnotationKind::Brush {
            assert!(matches!(&d.layers().last().unwrap().geometry,Geometry::Path(p) if p.len()>=4));
        }
        if kind == AnnotationKind::Step {
            assert!(matches!(
                &d.layers().last().unwrap().geometry,
                Geometry::Step { number: 1, .. }
            ));
        }
    }
    // Text is a real input draft: not an invented model edit. The inspector
    // may open as part of the text gesture, but must keep focus for composition.
    choose_tool(&mut e, "text");
    mark(&mut e, &[(790., 425.)]);
    replace_text(&mut e, "capture-layer-input", "Тест 42");
    control(&mut e, "capture-layer-confirm");
    let d = e.doc.as_ref().unwrap();
    assert_eq!(d.layers().len(), 11);
    assert!(
        matches!(&d.layers().last().unwrap().geometry,Geometry::Text{value,..} if value=="Тест 42")
    );
    assert_eq!(d.crop_bounds(), cropped);
    let rgba = d.render_rgba().unwrap();
    let png = Document::from_png_bytes(&d.encode_png().unwrap()).unwrap();
    assert_eq!(png.original_size(), (cropped.width, cropped.height));
    assert_eq!(png.original_rgba().as_slice(), rgba.2.as_slice());
    assert_eq!(out_pixel(&e, 550, 330), [17, 17, 17, 255]);
    assert!(!Arc::ptr_eq(&png.original_rgba(), &original));
    choose_tool(&mut e, "select");
    control(&mut e, "capture-action-layers");
    let mut view = Screen::new(&e);
    let panel = view.bounds("capture-layers-panel".into());
    // The full 11-layer scene forces vertical scrolling. The visible eye/lock
    // cells must reserve real space for the thumb (it previously hid every lock).
    let visible_ids = layers(&e);
    for id in visible_ids.iter().rev().take(8) {
        let eye = view.bounds(format!("capture-layer-{id}-visible"));
        let lock = view.bounds(format!("capture-layer-{id}-lock"));
        assert!(eye.intersection(&lock).is_none());
        assert!(
            panel.x + panel.width - lock.x - lock.width >= 10.,
            "scrollbar can obscure lock {id}: panel={panel:?}, lock={lock:?}"
        );
    }
    let frame = view.frame(&Theme::Dark, 1.);
    write_if_requested(&frame, "capture-iced-full-parity-annotations");
    // Scroll a real wheel event in the panel to access the bottom item, then
    // manipulate it via its eye; this verifies rows beyond the initial nine.
    view.point(Point::new(panel.center_x(), panel.center_y()));
    view.send(Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -1000. },
    }));
    let lock = view.scrolled_bounds(format!("capture-layer-{}-lock", visible_ids[0]));
    assert!(panel.contains(lock.center()));
    let eye = view.scrolled_bounds(format!("capture-layer-{}-visible", visible_ids[0]));
    view.click_at(eye.center());
    let (_, _, messages) = view.finish();
    assert!(matches!(messages.as_slice(),[Message::LayerVisible(id)] if *id==visible_ids[0]));
    for m in messages {
        drop(e.update(m));
    }
    assert!(
        !e.doc
            .as_ref()
            .unwrap()
            .layer(visible_ids[0])
            .unwrap()
            .visible
    );
    click(&mut e, "undo");
    assert!(
        e.doc
            .as_ref()
            .unwrap()
            .layer(visible_ids[0])
            .unwrap()
            .visible
    );
}

#[test]
fn layers_visibility_lock_order_rename_delete_and_undo_control_canonical_export() {
    let mut e = editor_with_sample(1440., 900.);
    drag(&mut e, (150.25, 90.25), (1020.75, 620.75), None);
    let original = e.doc.as_ref().unwrap().original_rgba();
    choose_tool(&mut e, "redact");
    mark(&mut e, &[(390.25, 250.25), (740.75, 380.75)]);
    let mask = layers(&e)[0];
    choose_tool(&mut e, "line");
    control(&mut e, "capture-inspector-color");
    control(&mut e, "capture-color-0");
    control(&mut e, "capture-inspector-size");
    control(&mut e, "capture-size-12");
    mark(&mut e, &[(430., 300.), (700., 300.)]);
    let line = layers(&e)[1];
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    assert_eq!(out_pixel(&e, 550, 320), [17, 17, 17, 255]);
    choose_tool(&mut e, "select");
    control(&mut e, "capture-action-layers");
    let mut view = Screen::new(&e);
    let row = |id| format!("capture-layer-{id}");
    assert!(
        view.bounds(row(line)).y < view.bounds(row(mask)).y,
        "list is not topmost-first"
    );
    drop(view);
    layer_control(&mut e, mask, "");
    layer_control(&mut e, mask, "-up");
    assert_eq!(layers(&e), vec![line, mask]);
    assert_eq!(out_pixel(&e, 550, 300), [17, 17, 17, 255]);
    click(&mut e, "undo");
    assert_eq!(layers(&e), vec![mask, line]);
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    click(&mut e, "redo");
    assert_eq!(layers(&e), vec![line, mask]);
    assert_eq!(out_pixel(&e, 550, 300), [17, 17, 17, 255]);
    // Shell's primary ordering gesture is direct row drag (buttons remain an
    // accessible alternative). Actual screen positions, one history entry.
    let mut view = Screen::new(&e);
    let a = view.bounds(row(mask)).center();
    let b = view.bounds(row(line)).center();
    view.point(a);
    assert_eq!(view.press(), event::Status::Captured);
    view.point(b);
    assert!(view.messages.is_empty());
    assert_eq!(view.release(), event::Status::Captured);
    let (_, _, messages) = view.finish();
    assert!(matches!(messages.as_slice(),[Message::LayerReorder(id,0)] if *id==mask));
    for m in messages {
        drop(e.update(m));
    }
    assert_eq!(layers(&e), vec![mask, line]);
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    click(&mut e, "undo");
    assert_eq!(layers(&e), vec![line, mask]);
    layer_control(&mut e, mask, "-visible");
    let doc = e.doc.as_ref().unwrap();
    assert!(!doc.layer(mask).unwrap().visible);
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    assert_eq!(out_pixel(&e, 550, 320), source_pixel(doc, 550, 320));
    click(&mut e, "undo");
    assert_eq!(out_pixel(&e, 550, 300), [17, 17, 17, 255]);
    click(&mut e, "redo");
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    layer_control(&mut e, mask, "-visible");
    layer_control(&mut e, mask, "");
    layer_control(&mut e, mask, "-lock");
    assert!(e.doc.as_ref().unwrap().layer(mask).unwrap().locked);
    send_keyboard(
        &mut e,
        keyboard::Key::Named(keyboard::key::Named::Delete),
        keyboard::Modifiers::NONE,
    );
    assert_eq!(
        layers(&e),
        vec![line, mask],
        "Delete removed a locked layer"
    );
    assert_eq!(
        out_pixel(&e, 550, 300),
        [17, 17, 17, 255],
        "lock changed visible pixels"
    );
    let mut view = Screen::new(&e);
    let a = view.bounds(row(mask)).center();
    let b = view.bounds(row(line)).center();
    view.point(a);
    assert_eq!(view.press(), event::Status::Captured);
    view.point(b);
    assert_eq!(view.release(), event::Status::Captured);
    assert!(
        view.messages.is_empty(),
        "locked row drag emitted reorder or unrelated command: {:?}",
        view.messages
    );
    drop(view);
    assert_eq!(layers(&e), vec![line, mask]);
    // The topmost redaction remains painted, but its locked hit target must allow
    // choosing the lower, unlocked line through the exact same canvas position.
    mark(&mut e, &[(550., 300.)]);
    assert_eq!(e.selected_layer, Some(line));
    layer_control(&mut e, mask, "-lock");
    layer_control(&mut e, mask, "");
    // Double-click the selected row while preserving widget cache across real
    // updates. This matches the native loop and validates actual rename gesture.
    let mut view = Screen::new(&e);
    view.click_control(&row(mask));
    let (cache, renderer, messages) = view.finish();
    assert!(matches!(messages.as_slice(),[Message::ChooseLayer(id)] if *id==mask));
    for m in messages {
        drop(e.update(m));
    }
    let mut view = Screen::reused(&e, cache, renderer);
    view.click_control(&row(mask));
    let (_, _, messages) = view.finish();
    assert!(matches!(messages.as_slice(),[Message::LayerRename(id)] if *id==mask));
    for m in messages {
        drop(e.update(m));
    }
    replace_text(&mut e, "capture-layer-input", "Privacy mask");
    control(&mut e, "capture-layer-confirm");
    assert_eq!(
        e.doc.as_ref().unwrap().layer(mask).unwrap().name,
        "Privacy mask"
    );
    assert_eq!(layers(&e), vec![line, mask]);
    let mut view = Screen::new(&e);
    let frame = view.frame(&Theme::Dark, 1.);
    write_if_requested(&frame, "capture-iced-layer-inspector");
    drop(view);
    layer_control(&mut e, mask, "-delete");
    assert_eq!(layers(&e), vec![line]);
    assert_eq!(out_pixel(&e, 550, 300), [255, 82, 82, 255]);
    click(&mut e, "undo");
    let doc = e.doc.as_ref().unwrap();
    assert_eq!(layers(&e), vec![line, mask]);
    assert_eq!(doc.layer(mask).unwrap().name, "Privacy mask");
    assert_eq!(out_pixel(&e, 550, 300), [17, 17, 17, 255]);
    assert!(Arc::ptr_eq(&original, &doc.original_rgba()));
    let rendered = doc.render_rgba().unwrap();
    let png = Document::from_png_bytes(&doc.encode_png().unwrap()).unwrap();
    assert_eq!(rendered.2.as_slice(), png.original_rgba().as_slice());
}

#[test]
fn line_caps_dashes_and_selected_path_handles_are_real_edit_transactions() {
    let mut e = editor_with_sample(1440., 900.);
    drag(&mut e, (130.25, 90.25), (1070.75, 640.75), None);
    choose_tool(&mut e, "line");
    control(&mut e, "capture-inspector-caps");
    control(&mut e, "capture-cap-start-dot");
    control(&mut e, "capture-cap-end-arrow");
    // The cap chooser stays open for choosing both ends; a second chip click folds it.
    if e.inspector.is_some() {
        control(&mut e, "capture-inspector-caps");
    }
    control(&mut e, "capture-inspector-dash");
    mark(&mut e, &[(300., 260.), (600., 260.)]);
    let id = layers(&e)[0];
    let style = e.doc.as_ref().unwrap().layer(id).unwrap().style;
    assert_eq!(
        (style.start, style.end, style.dashed),
        (Cap::Dot, Cap::Arrow, true)
    );
    let path = |e: &Editor| {
        let l = e.doc.as_ref().unwrap().layer(id).unwrap();
        if let Geometry::Path(p) = &l.geometry {
            p.clone()
        } else {
            panic!("line is not a path")
        }
    };
    let initial = path(&e);
    choose_tool(&mut e, "select");
    mark(&mut e, &[(400., 260.)]);
    assert_eq!(e.selected_layer, Some(id));
    // The same inspector edits the selected layer, not merely the next draft's defaults.
    control(&mut e, "capture-inspector-color");
    control(&mut e, "capture-color-4");
    let style = e.doc.as_ref().unwrap().layer(id).unwrap().style;
    assert_eq!(style.color, [100, 181, 246, 255]);
    assert_eq!(layers(&e), vec![id]);
    assert_eq!(path(&e), initial);
    mark(&mut e, &[initial[0], (290., 280.)]);
    let endpoints = path(&e);
    assert_eq!(endpoints.len(), 2);
    assert!((endpoints[0].0 - 290.).abs() < 0.1 && (endpoints[0].1 - 280.).abs() < 0.1);
    assert_eq!(endpoints[1], initial[1]);
    let midpoint = (
        (endpoints[0].0 + endpoints[1].0) / 2.,
        (endpoints[0].1 + endpoints[1].1) / 2.,
    );
    mark(&mut e, &[midpoint, (445., 320.)]);
    let bent = path(&e);
    assert_eq!(bent.len(), 3);
    assert!((bent[1].0 - 445.).abs() < 0.1 && (bent[1].1 - 320.).abs() < 0.1);
    assert_eq!(bent[0], endpoints[0]);
    assert_eq!(bent[2], endpoints[1]);
    let on_segment = (
        bent[0].0 * 0.75 + bent[1].0 * 0.25,
        bent[0].1 * 0.75 + bent[1].1 * 0.25,
    );
    mark(
        &mut e,
        &[on_segment, (on_segment.0 + 30., on_segment.1 + 40.)],
    );
    let moved = path(&e);
    assert_eq!(moved.len(), 3);
    for (a, b) in bent.iter().zip(&moved) {
        assert!((b.0 - a.0 - 30.).abs() < 0.1 && (b.1 - a.1 - 40.).abs() < 0.1);
    }
    assert_eq!(e.doc.as_ref().unwrap().layer(id).unwrap().style, style);
    click(&mut e, "undo");
    assert_eq!(path(&e), bent);
    click(&mut e, "undo");
    assert_eq!(path(&e), endpoints);
    click(&mut e, "redo");
    assert_eq!(path(&e), bent);
    assert_eq!(layers(&e), vec![id]);
    let mut view = Screen::new(&e);
    write_if_requested(&view.frame(&Theme::Dark, 1.), "capture-iced-path-handles");
}

#[test]
fn image_actions_require_capabilities_and_explicit_service_dispatch() {
    use super::services::{QrResult, ServiceAction, ServiceMessage};
    use crate::platform::{QrCode, ToolCapabilities};
    let mut e = editor_with_sample(1080., 740.);
    drag(&mut e, (160.25, 110.25), (900.75, 520.75), None);
    let crop = e.doc.as_ref().unwrap().crop_bounds();
    drop(
        e.update(Message::Service(ServiceMessage::Probed(ToolCapabilities {
            ocr: false,
            qr: false,
        }))),
    );
    control(&mut e, "capture-action-more");
    let mut view = Screen::new(&e);
    for action in ["qr", "ocr"] {
        let b = view.action(action);
        view.point(b.center());
        assert!(matches!(
            view.interaction,
            mouse::Interaction::Idle | mouse::Interaction::None
        ));
        view.click(action);
        assert!(
            view.messages.is_empty(),
            "unavailable local {action} still dispatched"
        );
    }
    let pin = view.action("pin");
    view.point(pin.center());
    assert_eq!(view.interaction, mouse::Interaction::Pointer);
    write_if_requested(
        &view.frame(&Theme::Dark, 1.),
        "capture-iced-image-actions-unavailable",
    );
    drop(view);
    drop(
        e.update(Message::Service(ServiceMessage::Probed(ToolCapabilities {
            ocr: true,
            qr: true,
        }))),
    );
    control(&mut e, "capture-action-ocr");
    assert_eq!(e.services.pending_action(), Some(ServiceAction::Ocr));
    assert!(!e.editable());
    send_keyboard(
        &mut e,
        keyboard::Key::Character("z".into()),
        keyboard::Modifiers::COMMAND,
    );
    assert_eq!(
        e.doc.as_ref().unwrap().crop_bounds(),
        crop,
        "local service must block edit shortcuts while modal"
    );
    let cancelled = e.services.ticket();
    control(&mut e, "capture-service-close");
    assert!(!e.services.modal());
    drop(e.update(Message::Service(ServiceMessage::OcrDone(
        cancelled,
        Ok("stale result".into()),
    ))));
    assert!(
        !e.services.modal(),
        "cancelled recognition populated result panel"
    );

    control(&mut e, "capture-action-more");
    control(&mut e, "capture-action-ocr");
    let ticket = e.services.ticket();
    assert_ne!(ticket, cancelled);
    drop(e.update(Message::Service(ServiceMessage::OcrDone(
        ticket,
        Ok("Synthetic OCR · Тест".into()),
    ))));
    assert!(e.services.modal());
    assert!(
        !e.services.working(),
        "recognition automatically copied text"
    );
    let mut view = Screen::new(&e);
    let panel = view.bounds("capture-service-result".into());
    assert!(panel.contains(view.bounds("capture-service-copy".into()).center()));
    write_if_requested(
        &view.frame(&Theme::Light, 1.),
        "capture-iced-ocr-result-fixture",
    );
    drop(view);
    control(&mut e, "capture-service-copy");
    assert!(e.services.working()); // only dispatch, clipboard Task deliberately never executed
    drop(e.update(Message::Service(ServiceMessage::TextCopied(ticket, Ok(())))));
    assert!(!e.services.working());
    control(&mut e, "capture-service-close");
    assert!(!e.services.modal());

    control(&mut e, "capture-action-more");
    control(&mut e, "capture-action-qr");
    let ticket = e.services.ticket();
    let fixture = QrResult::fixture(
        vec![
            QrCode {
                text: "https://example.invalid/never-open".into(),
                binary: false,
                bounds: None,
            },
            QrCode {
                text: "AP+A".into(),
                binary: true,
                bounds: None,
            },
        ],
        (crop.width, crop.height),
    );
    drop(e.update(Message::Service(ServiceMessage::QrDone(
        ticket,
        Ok(fixture),
    ))));
    assert!(e.services.modal());
    assert!(
        !e.services.working(),
        "QR detection automatically initiated another operation"
    );
    let mut view = Screen::new(&e);
    view.click_control("capture-service-qr-1");
    let (_, _, messages) = view.finish();
    assert!(matches!(
        messages.as_slice(),
        [Message::Service(ServiceMessage::SelectQr(1))]
    ));
    for m in messages {
        drop(e.update(m));
    }
    assert!(e.services.selected_binary());
    assert!(!e.services.working());
    let mut view = Screen::new(&e);
    let panel = view.bounds("capture-service-result".into());
    assert!(panel.contains(view.bounds("capture-service-copy".into()).center()));
    write_if_requested(
        &view.frame(&Theme::Dark, 1.),
        "capture-iced-qr-result-fixture",
    );
    drop(view);
    control(&mut e, "capture-service-copy");
    assert!(e.services.working()); // only dispatch; no real clipboard access
    drop(e.update(Message::Service(ServiceMessage::TextCopied(ticket, Ok(())))));
    assert!(!e.services.working());
    control(&mut e, "capture-service-close");
    assert!(!e.services.modal());

    control(&mut e, "capture-action-more");
    control(&mut e, "capture-action-pin");
    assert_eq!(e.services.pending_action(), Some(ServiceAction::Pin));
    assert!(
        !e.services.has_pins(),
        "pin appeared before snapshot worker completion"
    );
    assert_eq!(e.doc.as_ref().unwrap().crop_bounds(), crop);
    // Nothing here polled a backend, a native pin window, network, or OS clipboard.
}

#[test]
#[ignore = "opt-in: PENTAD_CAPTURE_BENCH_SCENE must point to a documented synthetic 4K or 1080p scene"]
fn headless_4k_trace() {
    let path = PathBuf::from(
        std::env::var_os("PENTAD_CAPTURE_BENCH_SCENE").expect("path to the synthetic desktop.png"),
    );
    let start = Instant::now();
    let mut e = Editor::new();
    let _ = e.update(Message::Resize(Size::new(1080., 740.)));
    let doc = Document::open_png(&path).unwrap();
    let (sw, sh) = doc.original_size();
    assert!(matches!((sw, sh), (3840, 2160) | (1920, 1080)));
    let xscale = sw as f32 / 3840.;
    let yscale = sh as f32 / 2160.;
    e.install(doc, "Synthetic.png".into());
    let mut view = Screen::new(&e);
    let theme = Theme::Dark;
    black_box(view.frame(&theme, 1.));
    let first_ms = start.elapsed().as_secs_f64() * 1000.;
    println!("PENTAD_READY");
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    // Select the real toolbar control and keep the same renderer/cache across the
    // resulting production update, as the normal window event loop does.
    view.click("crop");
    let (cache, renderer, messages) = view.finish();
    apply(&mut e, messages);
    let mut view = Screen::reused(&e, cache, renderer);
    let c = original_rect(e.doc.as_ref().unwrap());
    let fit = picture(view.viewport(), c);
    black_box(view.frame(&theme, 1.)); // warm the displayed picture
    view.point(project(fit, c, 600.25 * xscale, 420.25 * yscale));
    assert_eq!(view.press(), event::Status::Captured);
    // Both clients start timing with an already-active and rendered drag. Qt's
    // offscreen reference warms a frame immediately after its mouse press too.
    black_box(view.frame(&theme, 1.));
    let mut dispatch = Vec::new();
    let mut completed = Vec::new();
    for i in 0..30 {
        let location = project(
            fit,
            c,
            (2200.25 + (i % 5) as f32 * 24.) * xscale,
            (1320.25 + (i % 7) as f32 * 14.) * yscale,
        );
        let t = Instant::now();
        assert_eq!(view.point(location), event::Status::Captured);
        dispatch.push(t.elapsed().as_secs_f64() * 1000.);
        black_box(view.frame(&theme, 1.));
        completed.push(t.elapsed().as_secs_f64() * 1000.);
        assert!(view.messages.is_empty());
    }
    // Measure the process HWM during the drag, rather than after committing the
    // crop. The Qt offscreen reference also excludes its crop-commit cost.
    let peak = fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with("VmHWM:"))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
    });
    assert_eq!(view.release(), event::Status::Captured);
    let ms = std::mem::take(&mut view.messages);
    drop(view);
    apply(&mut e, ms);
    assert!(e.doc.as_ref().unwrap().crop_bounds().width < sw);
    dispatch.sort_by(f64::total_cmp);
    completed.sort_by(f64::total_cmp);
    // p50 = midpoint of the two central samples; p95 = nearest rank 29 of 30.
    println!(
        "iced4k mode={} viewport=1080x740@1 scene={sw}x{sh} moves=30 first_rgba_ms={first_ms:.3} dispatch_p50_ms={:.4} dispatch_p95_ms={:.4} move_to_rgba_p50_ms={:.3} move_to_rgba_p95_ms={:.3} process_peak_kib={peak:?}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        (dispatch[14] + dispatch[15]) / 2.,
        dispatch[28],
        (completed[14] + completed[15]) / 2.,
        completed[28]
    );
}

/// Opt-in CPU pipeline qualification using the same actual widget tree as the
/// historical trace. The native tiny-skia compositor maintains a reusable buffer
/// and computes damage; this reproduces the algorithm without a display server.
/// Compare the offscreen full-frame path separately from a retained buffer. No
/// benchmark-only changes are made to the production renderer.
#[cfg(not(feature = "gpu"))]
#[test]
#[ignore = "opt-in: CPU pipeline stage profiler, synthetic 4K"]
fn cpu_pipeline_4k() {
    use crate::annotation::Style as LayerStyle;
    use iced_test::renderer::graphics::{Viewport, damage};
    fn us(t: Instant) -> f64 {
        t.elapsed().as_secs_f64() * 1000.
    }
    let path = PathBuf::from(std::env::var_os("PENTAD_CAPTURE_BENCH_SCENE").unwrap());
    let scale: f32 = std::env::var("PENTAD_CAPTURE_CPU_SCALE")
        .unwrap_or("1".into())
        .parse()
        .unwrap();
    assert!([1., 1.25, 1.5, 2.].contains(&scale));
    let layered = std::env::var_os("PENTAD_CAPTURE_CPU_LAYERED").is_some();
    let mut e = Editor::new();
    let _ = e.update(Message::Resize(Size::new(1080., 740.)));
    e.preview_scale = scale;
    let mut doc = Document::open_png(&path).unwrap();
    assert_eq!(doc.original_size(), (3840, 2160));
    if layered {
        let crop = PixelRect {
            x: 96,
            y: 54,
            width: 3648,
            height: 2052,
        };
        assert!(doc.crop(crop));
        let sty = LayerStyle {
            stroke: 12.,
            font_size: 56.,
            block: 18,
            ..Default::default()
        };
        let bx = |x, y, width, height| {
            Geometry::Box(PixelRect {
                x,
                y,
                width,
                height,
            })
        };
        for (k, g) in [
            (
                AnnotationKind::Brush,
                Geometry::Path(vec![(260., 250.), (420., 360.), (670., 260.), (730., 360.)]),
            ),
            (AnnotationKind::Highlight, bx(1050, 250, 460, 100)),
            (
                AnnotationKind::Line,
                Geometry::Path(vec![(300., 600.), (650., 750.), (920., 680.)]),
            ),
            (
                AnnotationKind::Arrow,
                Geometry::Path(vec![(1300., 600.), (1650., 825.)]),
            ),
            (AnnotationKind::Rectangle, bx(1900, 400, 560, 400)),
            (AnnotationKind::Ellipse, bx(2700, 420, 460, 330)),
            (
                AnnotationKind::Text,
                Geometry::Text {
                    position: (360., 1020.),
                    value: "Pentad Capture • 4K".into(),
                },
            ),
            (
                AnnotationKind::Step,
                Geometry::Step {
                    position: (1100., 1080.),
                    number: 1,
                },
            ),
            (AnnotationKind::Blur, bx(1500, 1000, 500, 380)),
            (AnnotationKind::Spotlight, bx(2100, 950, 850, 500)),
            (AnnotationKind::Redact, bx(2000, 1540, 400, 170)),
        ] {
            doc.add_layer(k, g, sty).unwrap();
        }
    }
    e.install(doc, "Synthetic.png".into());
    let theme = Theme::Dark;
    let bg = theme.base().background_color;
    let mut view = Screen::new(&e);
    black_box(view.frame(&theme, scale));
    view.click(if layered { "rectangle" } else { "crop" });
    let (cache, renderer, messages) = view.finish();
    apply(&mut e, messages);
    let mut view = Screen::reused(&e, cache, renderer);
    let c = original_rect(e.doc.as_ref().unwrap());
    let fit = picture(view.viewport(), c);
    black_box(view.frame(&theme, scale));
    let (start, end) = if layered {
        ((1620.25, 340.25), (2080.25, 510.25))
    } else {
        ((600.25, 420.25), (2200.25, 1320.25))
    };
    view.point(project(fit, c, start.0, start.1));
    assert_eq!(view.press(), event::Status::Captured);
    black_box(view.frame(&theme, scale));
    let physical = Size::new(
        (view.size.width * scale).round() as u32,
        (view.size.height * scale).round() as u32,
    );
    let vp = Viewport::with_physical_size(physical, scale);
    let bounds = Rectangle::with_size(vp.logical_size());
    let full = [bounds];
    let mut retained = tiny_skia::Pixmap::new(physical.width, physical.height).unwrap();
    let mut retained_mask = tiny_skia::Mask::new(physical.width, physical.height).unwrap();
    view.renderer
        .draw(&mut retained.as_mut(), &mut retained_mask, &vp, &full, bg);
    let mut previous = view.renderer.layers().to_vec();
    let layer_count = previous.len();
    let n = 30;
    let mut rows: Vec<[f64; 8]> = Vec::new();
    let mut mismatch_pixels = 0usize;
    for i in 0..n {
        let t = Instant::now();
        view.point(project(
            fit,
            c,
            end.0 + (i % 5) as f32 * 24.,
            end.1 + (i % 7) as f32 * 14.,
        ));
        let dispatch = us(t);
        let t = Instant::now();
        view.send(Event::Window(window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
        view.tree.draw(
            &mut view.renderer,
            &theme,
            &Style {
                text_color: theme.base().text_color,
            },
            view.cursor,
        );
        let queue = us(t);
        let t = Instant::now();
        let mut fresh = tiny_skia::Pixmap::new(physical.width, physical.height).unwrap();
        let mut mask = tiny_skia::Mask::new(physical.width, physical.height).unwrap();
        let allocate = us(t);
        let t = Instant::now();
        view.renderer
            .draw(&mut fresh.as_mut(), &mut mask, &vp, &full, bg);
        let paint = us(t);
        // Mirror the headless renderer's RGBA channel conversion. Keep its input
        // and output separate, as in screenshot(), never inside the retained path.
        let t = Instant::now();
        let mut rgba = Vec::with_capacity(fresh.data().len());
        for p in fresh.data().chunks_exact(4) {
            rgba.extend([p[2], p[1], p[0], p[3]]);
        }
        black_box(rgba);
        let readback = us(t);
        let t = Instant::now();
        let current = view.renderer.layers();
        let dirty = damage::group(
            damage::diff(
                &previous,
                current,
                |l| vec![l.bounds],
                iced_tiny_skia::Layer::damage,
            ),
            bounds,
        );
        previous = current.to_vec();
        let diff = us(t);
        let t = Instant::now();
        view.renderer
            .draw(&mut retained.as_mut(), &mut retained_mask, &vp, &dirty, bg);
        let repaint = us(t);
        mismatch_pixels += retained
            .data()
            .chunks_exact(4)
            .zip(fresh.data().chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        let dirty_percent =
            100. * dirty.iter().map(|r| r.area() as f64).sum::<f64>() / (bounds.area() as f64);
        rows.push([
            dispatch,
            queue,
            allocate,
            paint,
            readback,
            diff,
            repaint,
            dirty_percent,
        ]);
    }
    assert!(view.messages.is_empty());
    let mut meds = Vec::new();
    let mut p95 = Vec::new();
    for j in 0..8 {
        let mut sample: Vec<_> = rows.iter().map(|r| r[j]).collect();
        sample.sort_by(f64::total_cmp);
        meds.push((sample[14] + sample[15]) / 2.);
        p95.push(sample[28]);
    }
    println!(
        "cpu_pipeline scale={scale} layered={layered} layers={layer_count} mismatch_pixel_total={mismatch_pixels} metrics=[dispatch,queue,alloc,full_paint,rgba,diff,retained_paint,dirty_pct] p50={meds:?} p95={p95:?} raw={rows:?}"
    );
}

/// The backend's real damage algorithm must produce exactly the same bytes as
/// a fresh frame, including a two-buffer age during drawable gestures. Compare
/// whole frames (not just center pixel and not just the exported document).
#[cfg(not(feature = "gpu"))]
#[test]
fn retained_software_damage_matches_fresh_frame_at_fractional_scales() {
    use iced_test::renderer::graphics::{Viewport, damage};
    use iced_tiny_skia::Layer as RenderLayer;
    struct Slot {
        pixels: tiny_skia::Pixmap,
        clip: tiny_skia::Mask,
        old: Option<Vec<RenderLayer>>,
    }
    let theme = Theme::Dark;
    let bg = theme.base().background_color;
    // Large nonuniform alpha source exercises physical-size cache at every
    // tested scale; it is generated locally rather than obtained from a desktop.
    let (w, h) = (2400u32, 1600u32);
    let pixels: Vec<u8> = (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                [
                    (x % 256) as u8,
                    (y % 256) as u8,
                    ((x + y) % 256) as u8,
                    if (x / 80 + y / 80) % 3 == 0 { 180 } else { 255 },
                ]
            })
        })
        .collect();
    for scale in [1., 1.25, 1.5, 2.] {
        for tool in [Tool::Crop, Tool::Rectangle, Tool::Line] {
            let mut doc = Document::from_rgba(w, h, pixels.clone()).unwrap();
            if tool != Tool::Crop {
                assert!(doc.crop(PixelRect {
                    x: 90,
                    y: 70,
                    width: 2200,
                    height: 1440
                }));
                doc.add_layer(
                    AnnotationKind::Redact,
                    Geometry::Box(PixelRect {
                        x: 1300,
                        y: 800,
                        width: 300,
                        height: 170,
                    }),
                    Default::default(),
                )
                .unwrap();
            }
            let mut e = Editor::new();
            let _ = e.update(Message::Resize(Size::new(1080., 740.)));
            e.preview_scale = scale;
            e.install(doc, "Synthetic alpha.png".into());
            let _ = e.update(Message::Select(tool));
            let mut view = Screen::new(&e);
            let full = original_rect(e.doc.as_ref().unwrap());
            let fit = picture(view.viewport(), full);
            let pos = |x, y| project(fit, full, x, y);
            let physical = Size::new(
                (view.size.width * scale).round() as u32,
                (view.size.height * scale).round() as u32,
            );
            let vp = Viewport::with_physical_size(physical, scale);
            let bounds = Rectangle::with_size(vp.logical_size());
            let mut buffers = [(); 2].map(|_| Slot {
                pixels: tiny_skia::Pixmap::new(physical.width, physical.height).unwrap(),
                clip: tiny_skia::Mask::new(physical.width, physical.height).unwrap(),
                old: None,
            });
            view.point(pos(600.25, 420.25));
            assert_eq!(view.press(), event::Status::Captured);
            for i in 0..8 {
                let end = if tool == Tool::Line {
                    (1120.25 + (i * 19) as f32, 420.25)
                } else {
                    (1120.25 + (i * 19) as f32, 610.25 + (i * 13) as f32)
                };
                view.point(pos(end.0, end.1));
                view.send(Event::Window(window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                )));
                view.tree.draw(
                    &mut view.renderer,
                    &theme,
                    &Style {
                        text_color: theme.base().text_color,
                    },
                    view.cursor,
                );
                let mut fresh = tiny_skia::Pixmap::new(physical.width, physical.height).unwrap();
                let mut mask = tiny_skia::Mask::new(physical.width, physical.height).unwrap();
                view.renderer
                    .draw(&mut fresh.as_mut(), &mut mask, &vp, &[bounds], bg);
                let slot = &mut buffers[i % 2];
                let current = view.renderer.layers();
                let dirty = slot
                    .old
                    .as_ref()
                    .map(|old| {
                        damage::group(
                            damage::diff(old, current, |l| vec![l.bounds], RenderLayer::damage),
                            bounds,
                        )
                    })
                    .unwrap_or_else(|| vec![bounds]);
                slot.old = Some(current.to_vec());
                view.renderer
                    .draw(&mut slot.pixels.as_mut(), &mut slot.clip, &vp, &dirty, bg);
                let different = slot
                    .pixels
                    .data()
                    .chunks_exact(4)
                    .zip(fresh.data().chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(
                    different, 0,
                    "retained software frame differs at {scale}×, {tool:?}, buffer age two, event {i}, damage {dirty:?}"
                );
                if tool != Tool::Crop && i >= 2 {
                    // A local preview should not dirty an unchanged full crop.
                    let area: f32 = dirty.iter().map(|r| r.area()).sum();
                    assert!(area < bounds.area() * 0.3, "unbounded local damage: {area}");
                }
            }
            assert_eq!(view.release(), event::Status::Captured);
            let ms = std::mem::take(&mut view.messages);
            drop(view);
            apply(&mut e, ms);
            let doc = e.doc.as_ref().unwrap();
            if tool == Tool::Crop {
                assert!(doc.crop_bounds().width < w);
            } else {
                assert_eq!(doc.layers().len(), 2);
            }
        }
    }
}

#[test]
fn cached_transient_marks_and_moving_selection_appear_at_projected_positions() {
    let theme = Theme::Dark;
    for scale in [1., 1.25, 1.5, 2.] {
        let source = (2400, 1600);
        let gray = [130, 130, 130, 255];
        let mut e = Editor::new();
        drop(e.update(Message::Resize(Size::new(1080., 740.))));
        e.preview_scale = scale;
        let mut doc = Document::from_rgba(
            source.0,
            source.1,
            gray.repeat((source.0 * source.1) as usize),
        )
        .unwrap();
        assert!(doc.crop(PixelRect {
            x: 120,
            y: 100,
            width: 2100,
            height: 1300
        }));
        let redaction = doc
            .add_layer(
                AnnotationKind::Redact,
                Geometry::Box(PixelRect {
                    x: 1600,
                    y: 900,
                    width: 340,
                    height: 220,
                }),
                Default::default(),
            )
            .unwrap();
        e.install(doc, "Synthetic.png".into());
        e.draft_style.color = [0, 255, 255, 255];
        e.draft_style.stroke = 18.;
        for tool in [Tool::Rectangle, Tool::Line] {
            drop(e.update(Message::Select(tool)));
            let mut view = Screen::new(&e);
            let full = original_rect(e.doc.as_ref().unwrap());
            let fit = picture(view.viewport(), full);
            let p = |x, y| project(fit, full, x, y);
            let start = p(490., 410.);
            let end = p(1200., if tool == Tool::Line { 410. } else { 730. });
            view.point(start);
            assert_eq!(view.press(), event::Status::Captured);
            view.point(end);
            let f = view.frame(&theme, scale);
            // Actual mark is drawn before commit at the independently projected
            // stroke center. A tight cache clip must not translate or omit it.
            let q = p(810., 410.);
            let ink = sample(&f, q);
            assert!(
                ink[0] < 10 && ink[1] > 245 && ink[2] > 245,
                "pending {tool:?} missing/shifted at {scale}×: {ink:?}"
            );
            assert!(
                near(sample(&f, p(810., 363.)), gray),
                "stroke leaked outside intended bounds"
            );
            assert_eq!(e.doc.as_ref().unwrap().layers().len(), 1);
            assert_eq!(view.release(), event::Status::Captured);
            let (_, _, messages) = view.finish();
            apply(&mut e, messages);
            assert_eq!(e.doc.as_ref().unwrap().layers().len(), 2);
            drop(e.update(Message::Undo));
            assert_eq!(e.doc.as_ref().unwrap().layers().len(), 1);
        }
        drop(e.update(Message::Select(Tool::Select)));
        let mut view = Screen::new(&e);
        let full = original_rect(e.doc.as_ref().unwrap());
        let fit = picture(view.viewport(), full);
        let p = |x, y| project(fit, full, x, y);
        view.point(p(1770., 1010.));
        assert_eq!(view.press(), event::Status::Captured);
        view.point(p(1370., 1010.));
        let f = view.frame(&theme, scale);
        // Destination preview is only a dashed outline, and the original
        // privacy mask must remain opaque until commit. Scan a conservative
        // band around the projected new rectangle for the actual accent ink.
        assert!(near(sample(&f, p(1770., 1010.)), [17, 17, 17, 255]));
        assert!(near(sample(&f, p(1370., 1010.)), gray));
        let a = p(1200., 900.);
        let b = p(1540., 1120.);
        let mut ink = 0usize;
        for yy in ((a.y - 6.) * scale).floor() as u32..((b.y + 6.) * scale).ceil() as u32 {
            for xx in ((a.x - 6.) * scale).floor() as u32..((b.x + 6.) * scale).ceil() as u32 {
                let idx = ((yy * f.size.width + xx) * 4) as usize;
                let px: [u8; 4] = f.rgba[idx..idx + 4].try_into().unwrap();
                // The dashed 1.2pt stroke is partially antialiased at 1×.
                // A neutral gray source has no green-dominant chroma; test
                // for the accent after blending rather than a fully covered
                // color sample (not guaranteed at fractional coordinates).
                if px[1] > px[0].saturating_add(5) && px[1] > px[2].saturating_add(10) {
                    ink += 1;
                }
            }
        }
        write_if_requested(&f, &format!("cpu-transient-selection-{scale}"));
        assert!(
            ink >= 10,
            "candidate outline missing/shifted at {scale}× (accent pixels {ink})"
        );
        assert_eq!(view.release(), event::Status::Captured);
        let (_, _, messages) = view.finish();
        apply(&mut e, messages);
        assert_eq!(
            e.doc.as_ref().unwrap().layer(redaction).unwrap().bounds(),
            (1200., 900., 340., 220.)
        );
        assert_eq!(out_pixel(&e, 1370, 1010), [17, 17, 17, 255]);
        assert_eq!(out_pixel(&e, 1770, 1010), gray);
    }
}

#[test]
fn cached_frame_and_raster_refresh_after_crop_resize_dpi_and_document_replacement() {
    let gray = [150, 150, 150, 255];
    let new_color = [90, 160, 210, 255];
    let theme = Theme::Dark;
    let mut e = Editor::new();
    drop(e.update(Message::Resize(Size::new(1080., 740.))));
    e.install(
        Document::from_rgba(2400, 1600, gray.repeat(2400 * 1600)).unwrap(),
        "First.png".into(),
    );
    let mut view = Screen::new(&e);
    let full = original_rect(e.doc.as_ref().unwrap());
    let fit = picture(view.viewport(), full);
    let p = |x, y| project(fit, full, x, y);
    assert!(near(sample(&view.frame(&theme, 1.), p(250., 600.)), gray));
    view.point(p(400., 300.));
    assert_eq!(view.press(), event::Status::Captured);
    view.point(p(1400., 950.));
    let f = view.frame(&theme, 1.);
    assert!(near(sample(&f, p(900., 620.)), gray));
    assert!(sample(&f, p(250., 620.))[0] < 100);
    assert_eq!(view.release(), event::Status::Captured);
    let (cache, renderer, messages) = view.finish();
    apply(&mut e, messages);
    let mut view = Screen::reused(&e, cache, renderer);
    let f = view.frame(&theme, 1.);
    assert!(near(sample(&f, p(900., 620.)), gray));
    assert!(
        sample(&f, p(250., 620.))[0] < 100,
        "committed dim frame not refreshed"
    );
    let (cache, renderer, _) = view.finish();
    drop(e.update(Message::Resize(Size::new(920., 610.))));
    let mut view = Screen::reused(&e, cache, renderer);
    let fit = picture(view.viewport(), full);
    let p = |x, y| project(fit, full, x, y);
    let f = view.frame(&theme, 1.);
    assert!(near(sample(&f, p(900., 620.)), gray));
    assert!(
        sample(&f, p(250., 620.))[0] < 100,
        "old surface-size cache remained"
    );
    let (cache, renderer, _) = view.finish();
    let win = window::Id::unique();
    e.window = Some(win);
    drop(e.update(Message::ScaleFactor(win, 1.5)));
    let mut view = Screen::reused(&e, cache, renderer);
    let f = view.frame(&theme, 1.5);
    assert!(near(sample(&f, p(900., 620.)), gray));
    assert!(
        sample(&f, p(250., 620.))[0] < 100,
        "same-size DPI change invalidated fit incorrectly"
    );
    let (cache, renderer, _) = view.finish();
    // Same view size / same nominal ROI coordinates, different source aspect.
    e.install(
        Document::from_rgba(1600, 2400, new_color.repeat(1600 * 2400)).unwrap(),
        "Second.png".into(),
    );
    let mut view = Screen::reused(&e, cache, renderer);
    let full = original_rect(e.doc.as_ref().unwrap());
    let fit = picture(view.viewport(), full);
    let p = |x, y| project(fit, full, x, y);
    let f = view.frame(&theme, 1.5);
    assert!(
        near(sample(&f, p(250., 620.)), new_color),
        "old raster or old crop mask survived document replacement"
    );
    view.point(p(400., 300.));
    assert_eq!(view.press(), event::Status::Captured);
    view.point(p(1400., 950.));
    let f = view.frame(&theme, 1.5);
    assert!(
        near(sample(&f, p(900., 620.)), new_color),
        "old crop geometry reused for replacement source"
    );
    assert!(
        sample(&f, p(250., 620.))[2] < 150,
        "replacement's active crop outside remains undimmed"
    );
    assert_eq!(view.release(), event::Status::Captured);
    let (_, _, messages) = view.finish();
    apply(&mut e, messages);
    let crop = e.doc.as_ref().unwrap().crop_bounds();
    assert!(crop.width < 1600 && crop.height < 2400);
}

// Deliberately separate from the historical CPU-only trace. Both explicit
// backends use the same production tree, fixture, events, and snapshot boundary.
// A request for an unavailable backend fails; a silent fallback cannot enter
// the comparison. The environment also determines whether wgpu is software.
fn populate_benchmark_layers(doc: &mut Document) {
    use crate::annotation::{AnnotationKind as K, Geometry as G, Style};
    let rect = |x, y, width, height| PixelRect {
        x,
        y,
        width,
        height,
    };
    let base = Style {
        color: [236, 90, 100, 255],
        stroke: 12.,
        font_size: 56.,
        block: 18,
        ..Style::default()
    };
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
}

#[test]
#[ignore = "opt-in cross-renderer 4K matrix; requires a synthetic scene and, for wgpu, a working adapter"]
fn headless_backend_trace() {
    let path =
        PathBuf::from(std::env::var_os("PENTAD_CAPTURE_BENCH_SCENE").expect("synthetic 4K PNG"));
    let backend =
        std::env::var("PENTAD_CAPTURE_BENCH_BACKEND").expect("explicit tiny-skia or wgpu");
    assert!(matches!(backend.as_str(), "tiny-skia" | "wgpu"));
    let scene = std::env::var("PENTAD_CAPTURE_BENCH_LAYERS").expect("explicit 0 or 11");
    assert!(matches!(scene.as_str(), "0" | "11"));
    let scale: f32 = std::env::var("PENTAD_CAPTURE_BENCH_SCALE")
        .expect("explicit scale")
        .parse()
        .unwrap();
    assert!([1., 1.25, 1.5, 2.].contains(&scale));
    let start = Instant::now();
    let mut e = Editor::new();
    let _ = e.update(Message::Resize(Size::new(1080., 740.)));
    // Set the scale exactly as the window-event path would before the first frame.
    e.preview_scale = scale;
    let mut doc = Document::open_png(&path).unwrap();
    assert_eq!(doc.original_size(), (3840, 2160));
    if scene == "11" {
        populate_benchmark_layers(&mut doc);
    }
    let layers = doc.layers().len();
    assert_eq!(layers, scene.parse::<usize>().unwrap());
    e.install(doc, "Synthetic.png".into());
    let mut view = Screen::with_backend(&e, &backend);
    let theme = Theme::Dark;
    let initial = view.frame(&theme, scale);
    let first_ms = start.elapsed().as_secs_f64() * 1000.;
    black_box(initial);
    println!("PENTAD_READY");
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    view.click("crop");
    let (cache, renderer, messages) = view.finish();
    apply(&mut e, messages);
    let mut view = Screen::reused(&e, cache, renderer);
    let c = original_rect(e.doc.as_ref().unwrap());
    let fit = picture(view.viewport(), c);
    black_box(view.frame(&theme, scale));
    view.point(project(fit, c, 600.25, 420.25));
    assert_eq!(view.press(), event::Status::Captured);
    black_box(view.frame(&theme, scale));
    let mut dispatch = Vec::new();
    let mut completed = Vec::new();
    let mut checksum: u64 = 0;
    let mut colors = std::collections::BTreeSet::new();
    // Capture a few samples outside timing to catch trivially blank output.
    // Full screenshot data is black-boxed; both backends have the same readback.
    for i in 0..30 {
        let location = project(
            fit,
            c,
            2200.25 + (i % 5) as f32 * 24.,
            1320.25 + (i % 7) as f32 * 14.,
        );
        let t = Instant::now();
        assert_eq!(view.point(location), event::Status::Captured);
        dispatch.push(t.elapsed().as_secs_f64() * 1000.);
        let frame = view.frame(&theme, scale);
        completed.push(t.elapsed().as_secs_f64() * 1000.);
        // Sample real rendered pixels, and assert frames are not empty or uniform.
        for p in [
            fit.center(),
            project(fit, c, 900., 700.),
            project(fit, c, 3000., 1700.),
        ] {
            let px = sample(&frame, p);
            colors.insert(px);
            checksum = checksum.wrapping_add(u32::from_le_bytes(px) as u64);
        }
        black_box(frame);
        assert!(view.messages.is_empty());
    }
    assert!(colors.len() > 1, "uniform rendered samples");
    let peak = fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with("VmHWM:"))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
    });
    assert_eq!(view.release(), event::Status::Captured);
    let messages = std::mem::take(&mut view.messages);
    drop(view);
    apply(&mut e, messages);
    let d = e.doc.as_ref().unwrap();
    assert!(d.crop_bounds().width < 3840);
    assert_eq!(d.layers().len(), layers);
    println!("raw_dispatch_ms {dispatch:?}\nraw_move_to_rgba_ms {completed:?}");
    let sorted = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        ((v[14] + v[15]) / 2., v[28])
    };
    let (dispatch50, dispatch95) = sorted(dispatch);
    let (complete50, complete95) = sorted(completed);
    // Report timings alongside all unrounded per-event samples above.
    println!(
        "backend4k backend={backend} layers={layers} scale={scale} mode={} viewport=1080x740 scene=3840x2160 moves=30 first_rgba_ms={first_ms:.3} dispatch_p50_ms={dispatch50:.4} dispatch_p95_ms={dispatch95:.4} move_to_rgba_p50_ms={complete50:.3} move_to_rgba_p95_ms={complete95:.3} process_peak_kib={peak:?} sample_checksum={checksum}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "opt-in adapter identity probe; run separately from timed process"]
fn probe_wgpu_adapter() {
    use iced::wgpu;
    // Same instance/selection settings as iced_wgpu 0.14 Headless::new.
    let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY);
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::empty(),
        ..wgpu::InstanceDescriptor::default()
    });
    let available = instance.enumerate_adapters(backends);
    for adapter in &available {
        println!("available_adapter {:?}", adapter.get_info());
    }
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
    }))
    .expect("requested wgpu adapter unavailable");
    println!("selected_adapter {:?}", adapter.get_info());
}

/// Dragging an area over a full-screen picture must stay cheap in the software renderer, which
/// is the one that ships, and the partial repaint must match a fresh frame pixel for pixel.
#[cfg(not(feature = "gpu"))]
#[test]
fn area_selection_repaints_only_its_edges() {
    use iced_test::renderer::graphics::{Viewport, damage};
    for (scale, picture) in [(1f32, (1920, 1080)), (1.5, (1920, 1080)), (1., (2560, 720))] {
        let (w, h) = picture;
        let px = (0..w * h)
            .flat_map(|i: u32| [(i % w / 8) as u8, (i / w / 5) as u8, (i % 251) as u8, 255])
            .collect();
        let mut e = Editor::new();
        let _ = e.open_picker(Document::from_rgba(w, h, px).unwrap());
        e.size = Size::new(1920. / scale, 1080. / scale);
        e.preview_scale = scale;
        e.fit_picker();
        e.picker.as_mut().unwrap().dragging = true;
        let theme = Theme::Dark;
        let bg = theme.base().background_color;
        let mut view = Screen::new(&e);
        view.point(Point::new(60., 290. / scale));
        view.press();
        let physical = Size::new(1920, 1080);
        let vp = Viewport::with_physical_size(physical, scale);
        let bounds = Rectangle::with_size(vp.logical_size());
        let mut kept = tiny_skia::Pixmap::new(1920, 1080).unwrap();
        let mut mask = tiny_skia::Mask::new(1920, 1080).unwrap();
        let mut before: Vec<iced_tiny_skia::Layer> = Vec::new();
        let (mut area, mut regions, mut times) = (0f32, 0, Vec::new());
        for i in 0..24 {
            // A quick hand: about 2000 pixels a second at 60 frames, out and back.
            let k = (12 - (i as i32 - 12).abs()) as f32 / 48. + 0.5;
            view.point(Point::new(
                (200. + 1600. * k) / scale,
                (400. + 420. * k) / scale,
            ));
            view.send(Event::Window(window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )));
            let text_color = theme.base().text_color;
            view.tree.draw(
                &mut view.renderer,
                &theme,
                &Style { text_color },
                view.cursor,
            );
            let now = view.renderer.layers().to_vec();
            let dirty = if i == 0 {
                vec![bounds]
            } else {
                let list = damage::diff(
                    &before,
                    &now,
                    |l| vec![l.bounds],
                    iced_tiny_skia::Layer::damage,
                );
                damage::group(list, bounds)
            };
            let t = Instant::now();
            view.renderer
                .draw(&mut kept.as_mut(), &mut mask, &vp, &dirty, bg);
            if i > 0 {
                times.push(t.elapsed().as_secs_f64() * 1000.);
                area = area.max(dirty.iter().map(|r| r.area()).sum::<f32>() / bounds.area());
                regions = regions.max(dirty.len());
            }
            before = now;
            if i % 6 == 5 {
                let mut fresh = tiny_skia::Pixmap::new(1920, 1080).unwrap();
                let mut mask = tiny_skia::Mask::new(1920, 1080).unwrap();
                view.renderer
                    .draw(&mut fresh.as_mut(), &mut mask, &vp, &[bounds], bg);
                // A masked fill may round one step away from an unmasked one.
                let off = (fresh.data().iter().zip(kept.data()))
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                assert!(
                    off <= Some(1),
                    "partial frame is off by {off:?} at {scale}x, step {i}"
                );
            }
        }
        assert!(area < 0.2, "too much of the screen is repainted: {area}");
        times.sort_by(f64::total_cmp);
        println!(
            "area selection {picture:?} at {scale}x: median {:.1} ms, worst {:.1} ms, {regions} regions, {:.0}% of the screen",
            times[times.len() / 2],
            times[times.len() - 1],
            area * 100.
        );
    }
}
