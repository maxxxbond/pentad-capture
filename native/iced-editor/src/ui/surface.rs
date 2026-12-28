//! The original image handle never changes during an edit. One canvas caches committed
//! geometry; the small, transient gesture layer never touches the export renderer.
use super::{Message, Tool, appearance::tokens};
use crate::document::{Document, PixelRect};
use iced::widget::canvas::{self, Action, Cache, Frame, Geometry, Path, Stroke};
use iced::{Color, Event, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse, window};

#[derive(Clone, Copy, Debug)]
struct Fit {
    screen: Rectangle,
    pixels: PixelRect,
}
impl Fit {
    fn new(view: Size, pixels: PixelRect) -> Option<Self> {
        if pixels.width == 0 || pixels.height == 0 || view.width <= 0. || view.height <= 0. {
            return None;
        }
        // Same contain + centering as the Image widget; both use logical points, not
        // physical monitor pixels. Multiplying by the output scale here would double it.
        let size = iced::ContentFit::Contain
            .fit(Size::new(pixels.width as f32, pixels.height as f32), view);
        Some(Self {
            screen: Rectangle::new(
                Point::new(
                    (view.width - size.width) / 2.,
                    (view.height - size.height) / 2.,
                ),
                size,
            ),
            pixels,
        })
    }
    fn near(&self, pos: Point) -> bool {
        let r = self.screen;
        pos.x >= r.x - 0.51
            && pos.x <= r.x + r.width + 0.51
            && pos.y >= r.y - 0.51
            && pos.y <= r.y + r.height + 0.51
    }
    fn pixel(&self, p: Point) -> (f64, f64) {
        let r = self.screen;
        let x = ((f64::from(p.x) - f64::from(r.x)) / f64::from(r.width)).clamp(0., 1.);
        let y = ((f64::from(p.y) - f64::from(r.y)) / f64::from(r.height)).clamp(0., 1.);
        (
            f64::from(self.pixels.x) + x * f64::from(self.pixels.width),
            f64::from(self.pixels.y) + y * f64::from(self.pixels.height),
        )
    }
    fn project(&self, p: PixelRect) -> Option<Rectangle> {
        let p = p.intersection(self.pixels)?;
        let r = self.screen;
        let sx = r.width / self.pixels.width as f32;
        let sy = r.height / self.pixels.height as f32;
        Some(Rectangle {
            x: r.x + (p.x - self.pixels.x) as f32 * sx,
            y: r.y + (p.y - self.pixels.y) as f32 * sy,
            width: p.width as f32 * sx,
            height: p.height as f32 * sy,
        })
    }
}
fn original(doc: &Document) -> PixelRect {
    let (w, h) = doc.original_size();
    PixelRect {
        x: 0,
        y: 0,
        width: w,
        height: h,
    }
}
pub(super) fn selection(size: Size, doc: &Document) -> Rectangle {
    Fit::new(size, original(doc))
        .and_then(|f| f.project(doc.crop_bounds()))
        .unwrap_or_default()
}
/// A source-only, bounded sampling of the selected rectangle. No outside texels are present,
/// even if a backend rounds its raster placement. Never rebuild it during a pointer drag.
pub(super) struct CropPatch {
    pub rect: PixelRect,
    handle: iced::widget::image::Handle,
}
impl CropPatch {
    pub fn new(doc: &Document) -> Option<Self> {
        let c = doc.crop_bounds();
        let orig = original(doc);
        if c == orig {
            return None;
        }
        // Magnified icons need a dense preview: tiny-skia rounds the raster's origin
        // in texture pixels. Single-pixel quads leave antialias seams at fractional DPI.
        let longest = c.width.max(c.height);
        let bound = if tiny(orig) {
            longest.max(1024)
        } else {
            longest.min(2048)
        };
        Some(Self {
            rect: c,
            handle: sample_texture(doc, c, bound),
        })
    }
}

fn tiny(r: PixelRect) -> bool {
    u64::from(r.width) * u64::from(r.height) <= 4096
}
pub(super) fn magnified_source(doc: &Document) -> Option<iced::widget::image::Handle> {
    let o = original(doc);
    tiny(o).then(|| sample_texture(doc, o, o.width.max(o.height).max(1024)))
}
// Nearest source-pixel samples with a half-open ROI. Built at import/crop commit,
// never from a drag, and never presented as the full-resolution export result.
fn sample_texture(doc: &Document, c: PixelRect, bound: u32) -> iced::widget::image::Handle {
    let orig = original(doc);
    let max = c.width.max(c.height);
    let pw = ((u64::from(c.width) * u64::from(bound)) / u64::from(max)).max(1) as u32;
    let ph = ((u64::from(c.height) * u64::from(bound)) / u64::from(max)).max(1) as u32;
    let src = doc.original_rgba();
    let mut px = vec![0u8; pw as usize * ph as usize * 4];
    let mut previous = None;
    for dy in 0..ph as usize {
        let sy = c.y + (((dy as u64 * 2 + 1) * u64::from(c.height)) / (u64::from(ph) * 2)) as u32;
        let width_bytes = pw as usize * 4;
        let row_start = dy * width_bytes;
        if previous == Some(sy) {
            px.copy_within(row_start - width_bytes..row_start, row_start);
            continue;
        }
        previous = Some(sy);
        let start = (sy as usize * orig.width as usize + c.x as usize) * 4;
        let row = &mut px[row_start..row_start + width_bytes];
        if pw == c.width {
            row.copy_from_slice(&src[start..start + width_bytes]);
            continue;
        }
        for (dx, v) in row.chunks_exact_mut(4).enumerate() {
            let off = start
                + ((((2 * dx as u64 + 1) * u64::from(c.width)) / (2 * u64::from(pw))) as usize) * 4;
            v.copy_from_slice(&src[off..off + 4]);
        }
    }
    iced::widget::image::Handle::from_rgba(pw, ph, px)
}
/// Retain a fit-size sampling of the immutable image between frames. The renderer
/// otherwise repeatedly downsamples the full 4K pixmap on the CPU. Cache one view,
/// not a sequence of resize states, and use the exact source on unbounded views.
#[derive(Default)]
struct PreviewCache(std::cell::RefCell<Option<Preview>>);
struct Preview {
    source: iced::advanced::image::Id,
    width: u32,
    height: u32,
    handle: iced::widget::image::Handle,
}

/// One bilinear reduction, rather than a full-source filtered raster pass on every
/// pointer event. Interpolate premultiplied samples (so invisible RGB cannot tint
/// transparent edges), and convert back to the straight-alpha texture Iced expects.
fn filtered_preview(doc: &Document, width: u32, height: u32) -> iced::widget::image::Handle {
    let (sw, sh) = doc.original_size();
    let src = doc.original_rgba();
    let weights = |i: u32, dst: u32, source: u32| {
        let x = ((f64::from(i) + 0.5) * f64::from(source) / f64::from(dst) - 0.5)
            .clamp(0., f64::from(source - 1));
        let a = x.floor() as usize;
        (
            a,
            (a + 1).min(source as usize - 1),
            ((x - a as f64) * 256.).round() as u32,
        )
    };
    let xs: Vec<_> = (0..width).map(|i| weights(i, width, sw)).collect();
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let stride = sw as usize * 4;
    for (dy, row) in rgba.chunks_exact_mut(width as usize * 4).enumerate() {
        let (y0, y1, fy) = weights(dy as u32, height, sh);
        for (dst, (x0, x1, fx)) in row.chunks_exact_mut(4).zip(xs.iter().copied()) {
            let p = [
                &src[y0 * stride + x0 * 4..][..4],
                &src[y0 * stride + x1 * 4..][..4],
                &src[y1 * stride + x0 * 4..][..4],
                &src[y1 * stride + x1 * 4..][..4],
            ];
            let w = [
                (256 - fx) * (256 - fy),
                fx * (256 - fy),
                (256 - fx) * fy,
                fx * fy,
            ];
            if p.iter().all(|v| v[3] == 255) {
                for c in 0..3 {
                    dst[c] = ((w[0] * u32::from(p[0][c])
                        + w[1] * u32::from(p[1][c])
                        + w[2] * u32::from(p[2][c])
                        + w[3] * u32::from(p[3][c])
                        + 32768)
                        >> 16) as u8;
                }
                dst[3] = 255;
            } else {
                let a: u32 = p.iter().zip(w).map(|(v, f)| u32::from(v[3]) * f).sum();
                dst[3] = ((a + 32768) >> 16) as u8;
                if a > 0 && dst[3] > 0 {
                    for c in 0..3 {
                        let sum: u32 = p
                            .iter()
                            .zip(w)
                            .map(|(v, f)| u32::from(v[3]) * u32::from(v[c]) * f)
                            .sum();
                        dst[c] = ((u64::from(sum) + u64::from(a) / 2) / u64::from(a)) as u8;
                    }
                }
            }
        }
    }
    iced::widget::image::Handle::from_rgba(width, height, rgba)
}

impl PreviewCache {
    fn texture(
        &self,
        doc: &Document,
        source: &iced::widget::image::Handle,
        bounds: Rectangle,
    ) -> Option<iced::widget::image::Handle> {
        let width = bounds.width.round().max(1.) as u32;
        let height = bounds.height.round().max(1.) as u32;
        let (sw, sh) = doc.original_size();
        // Magnified/1:1/small images retain exact source sampling. Bound cached
        // image data independently of window dimensions and source size.
        if tiny(original(doc))
            || width >= sw
            || height >= sh
            || u64::from(width) * u64::from(height) > 4_194_304
        {
            self.0.borrow_mut().take();
            return None;
        }
        let mut slot = self.0.borrow_mut();
        if !slot
            .as_ref()
            .is_some_and(|p| p.source == source.id() && p.width == width && p.height == height)
        {
            *slot = Some(Preview {
                source: source.id(),
                width,
                height,
                handle: filtered_preview(doc, width, height),
            });
        }
        slot.as_ref().map(|p| p.handle.clone())
    }
}

/// Stable full-source fit like ScreenshotCanvas.qml. Keep outside context for editing;
/// the next layer dims it. The selected raster is independently clipped and never samples
/// it. Using just Image::crop is unsafe on tiny-skia 0.14.1 (per-image clipping ignored).
pub(super) struct Raster<'a> {
    pub doc: &'a Document,
    pub handle: &'a iced::widget::image::Handle,
    pub patch: Option<&'a CropPatch>,
    pub scale: f32,
}
impl iced::advanced::Widget<Message, Theme, Renderer> for Raster<'_> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<PreviewCache>()
    }
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(PreviewCache::default())
    }
    fn size(&self) -> Size<iced::Length> {
        Size::new(iced::Length::Fill, iced::Length::Fill)
    }
    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::atomic(limits, iced::Length::Fill, iced::Length::Fill)
    }
    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        r: &mut Renderer,
        t: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::{
            Renderer as _,
            image::{FilterMethod, Image, Renderer as _},
            renderer::Quad,
        };
        let b = layout.bounds();
        let orig = original(self.doc);
        let Some(fit) = Fit::new(b.size(), orig) else {
            return;
        };
        let offset = iced::Vector::new(b.x, b.y);
        let mut target = fit.screen + offset;
        let cache = tree.state.downcast_ref::<PreviewCache>();
        let preview = if self.scale == 1.0 {
            cache.texture(self.doc, self.handle, target)
        } else {
            cache.0.borrow_mut().take();
            None
        };
        if preview.is_some() {
            // Avoid an expensive filtered or fractional-translation raster pass on the
            // common 1× CPU surface; align to the closest logical pixel. Gesture and
            // crop projection remain tied to the exact original-image coordinate map.
            target.x = target.x.round();
            target.y = target.y.round();
            target.width = target.width.round().max(1.);
            target.height = target.height.round().max(1.);
        }
        let Some(clip) = target.intersection(viewport) else {
            return;
        };
        r.with_layer(clip, |r| {
            let prepared = preview.is_some();
            let image = Image::new(preview.unwrap_or_else(|| self.handle.clone()));
            let image = if prepared || tiny(orig) {
                image.filter_method(FilterMethod::Nearest)
            } else {
                image
            };
            r.draw_image(image, target, clip)
        });
        if let Some(patch) = self.patch {
            let Some(rect) = fit.project(patch.rect).map(|p| p + offset) else {
                return;
            };
            let Some(c) = rect.intersection(viewport) else {
                return;
            };
            r.with_layer(c, |r| {
                r.fill_quad(
                    Quad {
                        bounds: rect,
                        ..Default::default()
                    },
                    tokens(t).matte,
                );
                r.draw_image(
                    Image::new(patch.handle.clone()).filter_method(FilterMethod::Nearest),
                    rect,
                    c,
                );
            });
        }
    }
}
#[derive(Clone, Copy)]
struct Drag {
    epoch: u64,
    origin: Point,
    end: Point,
    handle: Option<(i8, i8)>,
}
#[derive(Default)]
pub(super) struct Gesture {
    drag: Option<Drag>,
}
pub(super) struct Marks<'a> {
    pub doc: &'a Document,
    pub cache: &'a Cache,
    pub epoch: u64,
    pub tool: Tool,
    pub enabled: bool,
}
const REDACT: Color = Color::from_rgb8(17, 17, 17);
fn handles(r: Rectangle) -> impl Iterator<Item = ((i8, i8), Point)> {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .map(move |(x, y)| {
        (
            (x, y),
            Point::new(
                r.x + (x + 1) as f32 / 2. * r.width,
                r.y + (y + 1) as f32 / 2. * r.height,
            ),
        )
    })
}
fn grip_size((x, y): (i8, i8)) -> (f32, f32) {
    if x != 0 && y != 0 {
        (10., 10.)
    } else if x == 0 {
        (16., 5.)
    } else {
        (5., 16.)
    }
}
fn handle_at(r: Rectangle, p: Point) -> Option<(i8, i8)> {
    handles(r)
        .filter(|(h, q)| {
            let (w, h) = grip_size(*h);
            (p.x - q.x).abs() <= w / 2. + 2. && (p.y - q.y).abs() <= h / 2. + 2.
        })
        .min_by(|(_, a), (_, b)| p.distance(*a).total_cmp(&p.distance(*b)))
        .map(|(h, _)| h)
}
fn dragged(fit: Fit, drag: Drag, c: PixelRect, tool: Tool) -> Option<PixelRect> {
    let (a, b) = (fit.pixel(drag.origin), fit.pixel(drag.end));
    if tool == Tool::Select && drag.handle.is_none() {
        let x = (f64::from(c.x) + b.0 - a.0)
            .round()
            .clamp(0., f64::from(fit.pixels.width - c.width)) as u32;
        let y = (f64::from(c.y) + b.1 - a.1)
            .round()
            .clamp(0., f64::from(fit.pixels.height - c.height)) as u32;
        return Some(PixelRect { x, y, ..c });
    }
    if let Some((hx, hy)) = drag.handle {
        let orig = fit.pixels;
        let (mut l, mut r, mut t, mut e) = (
            f64::from(c.x),
            f64::from(c.x + c.width),
            f64::from(c.y),
            f64::from(c.y + c.height),
        );
        match hx {
            -1 => l = (l + b.0 - a.0).clamp(0., r - 1.),
            1 => r = (r + b.0 - a.0).clamp(l + 1., f64::from(orig.width)),
            _ => (),
        };
        match hy {
            -1 => t = (t + b.1 - a.1).clamp(0., e - 1.),
            1 => e = (e + b.1 - a.1).clamp(t + 1., f64::from(orig.height)),
            _ => (),
        };
        PixelRect::from_drag((l, t), (r, e), orig)
    } else {
        PixelRect::from_drag(a, b, if tool == Tool::Redact { c } else { fit.pixels })
    }
}
fn shade(f: &mut Frame, b: Size, r: Rectangle) {
    let shade = Color::from_rgba8(8, 12, 10, 0.56);
    for (x, y, w, h) in [
        (0., 0., b.width, r.y),
        (0., r.y + r.height, b.width, b.height - r.y - r.height),
        (0., r.y, r.x, r.height),
        (r.x + r.width, r.y, b.width - r.x - r.width, r.height),
    ] {
        if w > 0. && h > 0. {
            f.fill_rectangle(Point::new(x, y), Size::new(w, h), shade);
        }
    }
}
fn outline(f: &mut Frame, r: Rectangle, grips: bool) {
    let p = Path::rectangle(r.position(), r.size());
    f.stroke(
        &p,
        Stroke::default()
            .with_width(2.5)
            .with_color(Color::BLACK.scale_alpha(0.65)),
    );
    f.stroke(
        &p,
        Stroke::default().with_width(1.).with_color(Color::WHITE),
    );
    if grips {
        for ((x, y), q) in handles(r) {
            let (w, h) = grip_size((x, y));
            let shape = Path::rounded_rectangle(
                Point::new(q.x - w / 2., q.y - h / 2.),
                Size::new(w, h),
                iced::border::Radius::from(w.min(h) / 2.),
            );
            f.fill(&shape, Color::WHITE);
            f.stroke(
                &shape,
                Stroke::default()
                    .with_width(0.8)
                    .with_color(Color::BLACK.scale_alpha(0.72)),
            );
        }
    }
}
impl canvas::Program<Message> for Marks<'_> {
    type State = Gesture;
    fn update(
        &self,
        s: &mut Gesture,
        e: &Event,
        b: Rectangle,
        cur: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if s.drag
            .is_some_and(|d| d.epoch != self.epoch || !self.enabled)
        {
            s.drag = None;
        }
        let fit = Fit::new(b.size(), original(self.doc))?;
        let c = self.doc.crop_bounds();
        match e {
            Event::Window(
                window::Event::Unfocused | window::Event::Resized(_) | window::Event::Rescaled(_),
            )
            | Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => s.drag.take().map(|_| Action::request_redraw()),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if self.enabled => {
                let p = cur.position_in(b)?;
                let active = fit.project(c)?;
                let h = handle_at(active, p);
                if h.is_none() && (!fit.near(p) || (self.tool != Tool::Crop && !active.contains(p)))
                {
                    return None;
                }
                s.drag = Some(Drag {
                    epoch: self.epoch,
                    origin: p,
                    end: p,
                    handle: h,
                });
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if s.drag.is_some() => {
                s.drag.as_mut()?.end = Point::new(position.x - b.x, position.y - b.y);
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let mut d = s.drag.take()?;
                d.end = cur.position_from(b.position()).unwrap_or(d.end);
                Some(
                    dragged(fit, d, c, self.tool)
                        .map_or_else(Action::request_redraw, |rect| {
                            Action::publish(if d.handle.is_some() {
                                Message::ResizeFrame(self.epoch, rect)
                            } else {
                                Message::Apply(self.epoch, self.tool, rect)
                            })
                        })
                        .and_capture(),
                )
            }
            _ => None,
        }
    }
    fn draw(
        &self,
        s: &Gesture,
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Some(fit) = Fit::new(b.size(), original(self.doc)) else {
            return vec![];
        };
        let crop = self.doc.crop_bounds();
        let marks = self.cache.draw(r, b.size(), |f| {
            for p in self.doc.redactions() {
                if let Some(z) = fit.project(p) {
                    f.fill_rectangle(z.position(), z.size(), REDACT);
                }
            }
        });
        let drag = s.drag.filter(|d| d.epoch == self.epoch && self.enabled);
        let selection = drag.and_then(|d| dragged(fit, d, crop, self.tool));
        let drawing_mark = self.tool == Tool::Redact && !drag.is_some_and(|d| d.handle.is_some());
        let active = if !drawing_mark {
            selection.unwrap_or(crop)
        } else {
            crop
        };
        let mut frame = Frame::new(r, b.size());
        if let Some(z) = fit.project(active) {
            shade(&mut frame, b.size(), z);
            outline(&mut frame, z, true);
        }
        if drawing_mark && let Some(z) = selection.and_then(|a| fit.project(a)) {
            frame.fill_rectangle(z.position(), z.size(), REDACT);
            outline(&mut frame, z, false);
        }
        vec![marks, frame.into_geometry()]
    }
    fn mouse_interaction(
        &self,
        _: &Gesture,
        b: Rectangle,
        cur: mouse::Cursor,
    ) -> mouse::Interaction {
        let Some(p) = cur.position_in(b) else {
            return Default::default();
        };
        let Some(f) = Fit::new(b.size(), original(self.doc)) else {
            return Default::default();
        };
        if !self.enabled {
            return Default::default();
        };
        if let Some(h) = f
            .project(self.doc.crop_bounds())
            .and_then(|z| handle_at(z, p))
        {
            return match h {
                (0, _) => mouse::Interaction::ResizingVertically,
                (_, 0) => mouse::Interaction::ResizingHorizontally,
                (a, b) if a == b => mouse::Interaction::ResizingDiagonallyDown,
                _ => mouse::Interaction::ResizingDiagonallyUp,
            };
        }
        let active = f
            .project(self.doc.crop_bounds())
            .is_some_and(|r| r.contains(p));
        if self.tool == Tool::Select && active {
            mouse::Interaction::Move
        } else if (self.tool == Tool::Crop && f.near(p)) || (self.tool == Tool::Redact && active) {
            mouse::Interaction::Crosshair
        } else {
            Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_cache_matches_source_identity_and_fit_size_and_interpolates_alpha() {
        use iced::widget::image::Handle;
        let doc = Document::from_rgba(128, 128, vec![255; 128 * 128 * 4]).unwrap();
        let source = Handle::from_rgba(128, 128, doc.original_rgba().as_ref().clone());
        let cache = PreviewCache::default();
        let bounds = Rectangle::with_size(Size::new(64., 64.));
        let first = cache.texture(&doc, &source, bounds).unwrap();
        assert_eq!(
            cache.texture(&doc, &source, bounds).unwrap().id(),
            first.id()
        );
        let second = cache
            .texture(&doc, &source, Rectangle::with_size(Size::new(65., 65.)))
            .unwrap();
        assert_ne!(second.id(), first.id());
        let other = Handle::from_rgba(128, 128, doc.original_rgba().as_ref().clone());
        assert_ne!(
            cache.texture(&doc, &other, bounds).unwrap().id(),
            first.id()
        );
        assert!(
            cache
                .texture(&doc, &source, Rectangle::with_size(Size::new(256., 256.)))
                .is_none()
        );
        assert!(cache.0.borrow().is_none());
        let transparent = Document::from_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 255, 0, 255, 0, 0, 255, 0, 255, 255, 0,
            ],
        )
        .unwrap();
        let Handle::Rgba { pixels, .. } = filtered_preview(&transparent, 1, 1) else {
            panic!("expected raster");
        };
        assert_eq!(pixels.as_ref(), &[255, 0, 0, 128]);
    }
    #[test]
    fn hit_target_matches_grip_shape_including_ends_and_resolves_overlap() {
        let r = Rectangle::new(Point::new(100., 100.), Size::new(180., 120.));
        assert_eq!(handle_at(r, Point::new(197.5, 100.)), Some((0, -1)));
        assert_eq!(handle_at(r, Point::new(100., 167.5)), Some((-1, 0)));
        assert_eq!(handle_at(r, Point::new(190., 105.)), None);
        let tiny = Rectangle::new(Point::new(100., 100.), Size::new(8., 8.));
        assert_eq!(handle_at(tiny, Point::new(108., 108.)), Some((1, 1)));
    }
    #[test]
    fn fractional_fit_uses_logical_points_and_absolute_source_origin() {
        let crop = PixelRect {
            x: 120,
            y: 80,
            width: 2880,
            height: 1620,
        };
        for scale in [1., 1.25, 1.5, 2.] {
            let fit = Fit::new(Size::new(1173. / scale, 787. / scale), crop).unwrap();
            let s = fit.screen;
            assert_eq!(fit.pixel(s.position()), (120., 80.));
            let end = Point::new(s.x + s.width + 0.5, s.y + s.height + 0.5);
            assert_eq!(
                PixelRect::from_drag(fit.pixel(end), fit.pixel(s.position()), crop),
                Some(crop)
            );
            assert!(!fit.near(Point::new(s.center_x(), s.y - 4.)));
            let sub = PixelRect {
                x: 570,
                y: 320,
                width: 50,
                height: 35,
            };
            let rect = fit.project(sub).unwrap();
            let (x, y) = fit.pixel(rect.position());
            assert!((x - 570.).abs() < 0.001 && (y - 320.).abs() < 0.001);
        }
    }
    #[test]
    fn previous_redactions_are_clipped_to_current_crop() {
        let f = Fit::new(
            Size::new(40., 40.),
            PixelRect {
                x: 10,
                y: 15,
                width: 20,
                height: 10,
            },
        )
        .unwrap();
        let overlap = f
            .project(PixelRect {
                x: 4,
                y: 19,
                width: 8,
                height: 16,
            })
            .unwrap();
        assert_eq!(
            (overlap.x, overlap.y, overlap.width, overlap.height),
            (0., 18., 4., 12.)
        );
        assert!(
            f.project(PixelRect {
                x: 0,
                y: 0,
                width: 4,
                height: 3
            })
            .is_none()
        );
    }
}
