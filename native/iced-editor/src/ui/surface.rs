//! Frozen source plus a bounded, revision-keyed composition of the visible crop.
//! Pointer gestures draw cheap transient geometry; only completed edits rebuild the
//! committed preview. Export uses the same document layer compositor.
use super::{Message, Tool, appearance::tokens};
use crate::{
    annotation::{AnnotationKind, Cap, Geometry as LayerGeometry, Layer, LayerId, Style},
    document::{Document, PixelRect},
};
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
    fn point(&self, p: (f32, f32)) -> Point {
        let r = self.screen;
        Point::new(
            r.x + (p.0 - self.pixels.x as f32) * r.width / self.pixels.width as f32,
            r.y + (p.1 - self.pixels.y as f32) * r.height / self.pixels.height as f32,
        )
    }
    fn logical_scale(&self) -> f32 {
        self.screen.width / self.pixels.width as f32
    }
    fn source_point(&self, p: Point, bounds: PixelRect) -> (f32, f32) {
        let (x, y) = self.pixel(p);
        (
            x.clamp(bounds.x as f64, (bounds.x + bounds.width) as f64) as f32,
            y.clamp(bounds.y as f64, (bounds.y + bounds.height) as f64) as f32,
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
    iced::widget::image::Handle::from_rgba(width, height, resample(doc, width, height))
}
pub(super) fn resample(doc: &Document, width: u32, height: u32) -> Vec<u8> {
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
    rgba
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

/// A visible-layer composite of the current crop, rendered with the export engine.
/// No excluded source texels can be sampled at fractional output scale. Keeping only
/// one bounded texture makes a drag independent of source size and prior layer count.
#[derive(Default)]
struct RasterState {
    original: PreviewCache,
    composite: std::cell::RefCell<Option<Composite>>,
}
struct Composite {
    source: iced::advanced::image::Id,
    revision: u64,
    rect: PixelRect,
    width: u32,
    height: u32,
    handle: Option<iced::widget::image::Handle>,
}
fn composition_size(rect: PixelRect, target: Rectangle, scale: f32, small: bool) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    let longest = rect.width.max(rect.height);
    // Retain every texel on tiny magnified icons, where nearest sampling of a
    // crop-only raster is important to avoid neighbouring excluded colours.
    let desired = (target.width.max(target.height) * scale).ceil().max(1.) as u32;
    let bound = if small {
        desired.max(1024).min(2048)
    } else {
        desired.min(longest).min(2048)
    };
    let w = ((u64::from(rect.width) * u64::from(bound)) / u64::from(longest)).max(1) as u32;
    let h = ((u64::from(rect.height) * u64::from(bound)) / u64::from(longest)).max(1) as u32;
    (w, h)
}
impl RasterState {
    fn composed(
        &self,
        doc: &Document,
        source: &iced::widget::image::Handle,
        rect: PixelRect,
        target: Rectangle,
        scale: f32,
    ) -> Option<iced::widget::image::Handle> {
        let (width, height) = composition_size(rect, target, scale, tiny(original(doc)));
        let revision = doc.visual_revision();
        let mut slot = self.composite.borrow_mut();
        if !slot.as_ref().is_some_and(|p| {
            p.source == source.id()
                && p.revision == revision
                && p.rect == rect
                && p.width == width
                && p.height == height
        }) {
            let handle = doc
                .render_region_preview(rect, width, height)
                .ok()
                .and_then(|pixels| {
                    (pixels.len() == width as usize * height as usize * 4)
                        .then(|| iced::widget::image::Handle::from_rgba(width, height, pixels))
                });
            *slot = Some(Composite {
                source: source.id(),
                revision,
                rect,
                width,
                height,
                handle,
            });
        }
        slot.as_ref().and_then(|p| p.handle.clone())
    }
}

fn unavailable_preview(r: &mut Renderer, b: Rectangle, t: &Theme, clip: Rectangle) {
    use iced::advanced::text::{Renderer as _, Text};
    let size = Size::new((b.width - 20.).max(1.), (b.height - 20.).max(1.));
    let text = Text {
        content: "Preview unavailable".into(),
        bounds: size,
        size: iced::Pixels(15.),
        line_height: iced::advanced::text::LineHeight::default(),
        font: r.default_font(),
        align_x: iced::advanced::text::Alignment::Center,
        align_y: iced::alignment::Vertical::Center,
        shaping: iced::advanced::text::Shaping::Advanced,
        wrapping: iced::advanced::text::Wrapping::Word,
    };
    r.fill_text(
        text,
        Point::new(b.center_x(), b.center_y()),
        tokens(t).text,
        clip,
    );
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
        iced::advanced::widget::tree::Tag::of::<RasterState>()
    }
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(RasterState::default())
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
        let state = tree.state.downcast_ref::<RasterState>();
        let crop = self.doc.crop_bounds();
        let layers = self.doc.layers().iter().any(|l| l.visible);
        let composed = if layers {
            let crop_screen = fit.project(crop).map(|p| p + offset).unwrap_or(target);
            state.composed(self.doc, self.handle, crop, crop_screen, self.scale)
        } else {
            state.composite.borrow_mut().take();
            None
        };
        let crop_screen = fit.project(crop).map(|p| p + offset).unwrap_or(target);
        // A whole-source composition fills the base directly: no duplicate draw.
        if layers && crop == orig {
            if let Some(clip) = target.intersection(viewport) {
                r.with_layer(clip, |r| {
                    r.fill_quad(
                        Quad {
                            bounds: target,
                            ..Default::default()
                        },
                        tokens(t).matte,
                    );
                    if let Some(h) = composed {
                        r.draw_image(
                            Image::new(h).filter_method(FilterMethod::Nearest),
                            target,
                            clip,
                        );
                    } else {
                        unavailable_preview(r, target, t, clip);
                    }
                });
            }
            // Fail closed on preview allocation/render error. Never present an
            // unredacted source underneath a failed redaction composition.
            return;
        }
        let cache = &state.original;
        // Scale-aware, physical-size cache. Previously every fractional/HiDPI
        // frame re-filtered the full 4K pixmap. Keep only the current bounded
        // texture; retain the exact source for unknown scale, magnification and
        // oversized physical surfaces. The document's coordinate map is unchanged.
        let preview = if self.scale.is_finite() && self.scale > 0. {
            cache.texture(
                self.doc,
                self.handle,
                Rectangle::with_size(target.size() * self.scale),
            )
        } else {
            cache.0.borrow_mut().take();
            None
        };
        if preview.is_some() {
            // The tiny-skia raster origin is truncated in texture coordinates.
            // Snap the actual draw (not the document/crop) to a physical pixel.
            let scale = self.scale;
            let snap = |n: f32| (n * scale).round() / scale;
            target.x = snap(target.x);
            target.y = snap(target.y);
            target.width = snap(target.width).max(1. / scale);
            target.height = snap(target.height).max(1. / scale);
        }
        let Some(clip) = target.intersection(viewport) else {
            return;
        };
        let prepared = preview.is_some();
        let image = Image::new(preview.unwrap_or_else(|| self.handle.clone()));
        let image = if prepared || tiny(orig) {
            image.filter_method(FilterMethod::Nearest)
        } else {
            image
        };
        if prepared && clip == target {
            // The prepared image lies entirely within the viewport, so a separate
            // layer/mask is redundant. Keep explicit clipping for unprepared
            // rasters and crop-only/redacted overlays below (privacy boundaries).
            r.draw_image(image, target, clip);
        } else {
            r.with_layer(clip, |r| r.draw_image(image, target, clip));
        }
        if layers {
            if let Some(clip) = crop_screen.intersection(viewport) {
                r.with_layer(clip, |r| {
                    // A composite has straight alpha; overlaying it on the original
                    // directly would double-blend semitransparent source pixels.
                    r.fill_quad(
                        Quad {
                            bounds: crop_screen,
                            ..Default::default()
                        },
                        tokens(t).matte,
                    );
                    if let Some(h) = composed {
                        r.draw_image(
                            Image::new(h).filter_method(FilterMethod::Nearest),
                            crop_screen,
                            clip,
                        );
                    } else {
                        unavailable_preview(r, crop_screen, t, clip);
                    }
                });
            }
        } else if let Some(patch) = self.patch {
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
enum Mode {
    Frame(Option<(i8, i8)>),
    Draw,
    Pick(Option<LayerId>),
    Move(LayerId),
    PathPoint(LayerId, usize, bool),
}
struct Drag {
    epoch: u64,
    origin: Point,
    end: Point,
    mode: Mode,
    points: Vec<(f32, f32)>,
}
impl Drag {
    fn moved(&self) -> bool {
        self.origin.distance(self.end) >= 1.5
    }
}
#[derive(Default)]
pub(super) struct Gesture {
    drag: Option<Drag>,
    // During crop gestures tiny-skia's damage detector sees multiple overlapping
    // old/new shade rectangles. A single conservative cache bounds them to one
    // repaint; unchanged source-pixel bounds keep the same cached geometry.
    motion_frame: Cache,
    motion_rect: std::cell::Cell<Option<(u64, PixelRect)>>,
    // Local geometry has conservative padded damage, unlike an uncached stroke
    // whose framework damage is based on the unexpanded path bounds.
    transient: Cache,
}
pub(super) struct Marks<'a> {
    pub doc: &'a Document,
    pub cache: &'a Cache,
    pub epoch: u64,
    pub tool: Tool,
    pub enabled: bool,
    pub selected_layer: Option<LayerId>,
    pub style: Style,
}
const REDACT: Color = Color::from_rgb8(17, 17, 17);
const MAX_STROKE_POINTS: usize = 32_768;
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
fn frame_geometry(fit: Fit, drag: &Drag, c: PixelRect, tool: Tool) -> Option<PixelRect> {
    let (a, b) = (fit.pixel(drag.origin), fit.pixel(drag.end));
    let Mode::Frame(handle) = drag.mode else {
        return None;
    };
    if tool == Tool::Select && handle.is_none() {
        let x = (f64::from(c.x) + b.0 - a.0)
            .round()
            .clamp(0., f64::from(fit.pixels.width - c.width)) as u32;
        let y = (f64::from(c.y) + b.1 - a.1)
            .round()
            .clamp(0., f64::from(fit.pixels.height - c.height)) as u32;
        return Some(PixelRect { x, y, ..c });
    }
    if let Some((hx, hy)) = handle {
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
        PixelRect::from_drag(a, b, fit.pixels)
    }
}
fn annotation_geometry(
    fit: Fit,
    drag: &Drag,
    crop: PixelRect,
    tool: Tool,
) -> Option<LayerGeometry> {
    match tool {
        Tool::Brush => {
            let mut points = drag.points.clone();
            // Preserve a tap as a visible round dot; preserve the last endpoint if
            // the bounded stroke buffer filled during a long uninterrupted drag.
            let p = fit.source_point(drag.end, crop);
            if points.last() != Some(&p) {
                if points.len() >= MAX_STROKE_POINTS {
                    *points.last_mut()? = p;
                } else {
                    points.push(p);
                }
            }
            (!points.is_empty()).then_some(LayerGeometry::Path(points))
        }
        Tool::Line | Tool::Arrow => {
            let a = fit.source_point(drag.origin, crop);
            let b = fit.source_point(drag.end, crop);
            ((a.0 - b.0).hypot(a.1 - b.1) >= 0.5).then_some(LayerGeometry::Path(vec![a, b]))
        }
        Tool::Step => Some(LayerGeometry::Step {
            position: fit.source_point(drag.origin, crop),
            number: 0,
        }),
        Tool::Text | Tool::Select | Tool::Crop => None,
        _ => PixelRect::from_drag(fit.pixel(drag.origin), fit.pixel(drag.end), crop)
            .map(LayerGeometry::Box),
    }
}
fn layer_geometry(fit: Fit, drag: &Drag, layer: &Layer) -> Option<LayerGeometry> {
    if layer.locked || !layer.visible || !drag.moved() {
        return None;
    }
    if let Mode::PathPoint(_, index, insert) = drag.mode {
        let LayerGeometry::Path(mut points) = layer.geometry.clone() else {
            return None;
        };
        let p = fit.source_point(drag.end, fit.pixels);
        if insert {
            if points.len() >= 18 || index >= points.len() {
                return None;
            }
            points.insert(index + 1, p);
        } else {
            *points.get_mut(index)? = p;
        }
        return Some(LayerGeometry::Path(points));
    }
    let (a, b) = (fit.pixel(drag.origin), fit.pixel(drag.end));
    let (mut dx, mut dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
    // Move the entire geometry as one layer, clamping the translation rather than
    // individual vertices. A path must not deform when it reaches an image edge.
    let (x, y, w, h) = layer.bounds();
    let max_x = fit.pixels.width as f32;
    let max_y = fit.pixels.height as f32;
    if w <= max_x {
        dx = dx.clamp(-x, max_x - x - w);
    } else {
        dx = dx.clamp(-x.max(0.), (max_x - x).max(0.));
    }
    if h <= max_y {
        dy = dy.clamp(-y, max_y - y - h);
    } else {
        dy = dy.clamp(-y.max(0.), (max_y - y).max(0.));
    }
    Some(match &layer.geometry {
        LayerGeometry::Box(r) => LayerGeometry::Box(PixelRect {
            x: (r.x as f32 + dx).round().clamp(0., max_x - r.width as f32) as u32,
            y: (r.y as f32 + dy).round().clamp(0., max_y - r.height as f32) as u32,
            ..*r
        }),
        LayerGeometry::Path(points) => {
            LayerGeometry::Path(points.iter().map(|&(x, y)| (x + dx, y + dy)).collect())
        }
        LayerGeometry::Text {
            position: (x, y),
            value,
        } => LayerGeometry::Text {
            position: (x + dx, y + dy),
            value: value.clone(),
        },
        LayerGeometry::Step {
            position: (x, y),
            number,
        } => LayerGeometry::Step {
            position: (x + dx, y + dy),
            number: *number,
        },
    })
}
fn path_control_points(fit: Fit, layer: &Layer) -> Vec<(Point, usize, bool)> {
    if !matches!(layer.kind, AnnotationKind::Line | AnnotationKind::Arrow)
        || layer.locked
        || !layer.visible
    {
        return vec![];
    }
    let LayerGeometry::Path(points) = &layer.geometry else {
        return vec![];
    };
    let mut result = points
        .iter()
        .enumerate()
        .map(|(i, &p)| (fit.point(p), i, false))
        .collect::<Vec<_>>();
    if points.len() < 18 {
        result.extend(points.windows(2).enumerate().map(|(i, w)| {
            let (a, b) = (w[0], w[1]);
            (fit.point(((a.0 + b.0) / 2., (a.1 + b.1) / 2.)), i, true)
        }));
    }
    result
}
fn path_handle_at(fit: Fit, layer: &Layer, p: Point) -> Option<(usize, bool)> {
    path_control_points(fit, layer)
        .into_iter()
        .filter(|(q, _, middle)| p.distance(*q) <= if *middle { 5. } else { 8. })
        .min_by(|(a, _, _), (b, _, _)| p.distance(*a).total_cmp(&p.distance(*b)))
        .map(|(_, i, m)| (i, m))
}
fn selected_layer_outline(f: &mut Frame, fit: Fit, layer: &Layer, color: Color) {
    if !layer.visible {
        return;
    }
    let (x, y, w, h) = layer.bounds();
    let a = fit.point((x, y));
    let b = fit.point((x + w, y + h));
    let rect = Rectangle::new(
        Point::new(a.x - 3., a.y - 3.),
        Size::new((b.x - a.x + 6.).max(6.), (b.y - a.y + 6.).max(6.)),
    );
    if matches!(layer.kind, AnnotationKind::Line | AnnotationKind::Arrow) && !layer.locked {
        for (q, index, middle) in path_control_points(fit, layer) {
            let shape = if middle {
                Path::circle(q, 3.5)
            } else if index == 0
                || matches!(&layer.geometry,LayerGeometry::Path(p) if index+1==p.len())
            {
                Path::circle(q, 5.)
            } else {
                Path::new(|p| {
                    p.move_to(Point::new(q.x, q.y - 6.));
                    p.line_to(Point::new(q.x + 6., q.y));
                    p.line_to(Point::new(q.x, q.y + 6.));
                    p.line_to(Point::new(q.x - 6., q.y));
                    p.close();
                })
            };
            f.fill(
                &shape,
                if middle {
                    Color::WHITE.scale_alpha(0.7)
                } else {
                    color
                },
            );
            f.stroke(
                &shape,
                Stroke::default().with_width(1.).with_color(Color::WHITE),
            );
        }
    } else {
        f.stroke(
            &Path::rectangle(rect.position(), rect.size()),
            Stroke {
                line_dash: canvas::LineDash {
                    segments: &[5., 4.],
                    offset: 0,
                },
                ..Stroke::default().with_width(1.2).with_color(color)
            },
        );
    }
}
fn paint_arrow_cap(
    f: &mut Frame,
    at: Point,
    from: Point,
    cap: Cap,
    stroke_width: f32,
    color: Color,
) {
    let dx = at.x - from.x;
    let dy = at.y - from.y;
    let length = dx.hypot(dy);
    if length <= 0.01 {
        return;
    }
    let (ux, uy) = (dx / length, dy / length);
    let line = Stroke::default()
        .with_color(color)
        .with_width(stroke_width)
        .with_line_cap(canvas::LineCap::Round)
        .with_line_join(canvas::LineJoin::Round);
    match cap {
        Cap::None => {}
        Cap::Dot => f.fill(&Path::circle(at, (stroke_width * 1.5).max(2.)), color),
        Cap::Bar => {
            let half = (stroke_width * 2.).max(4.);
            f.stroke(
                &Path::line(
                    Point::new(at.x - uy * half, at.y + ux * half),
                    Point::new(at.x + uy * half, at.y - ux * half),
                ),
                line,
            );
        }
        Cap::Arrow => {
            let length = (stroke_width * 4.).max(8.);
            let spread = length * 0.5;
            let back = length * 0.866;
            f.stroke(
                &Path::new(|p| {
                    p.move_to(Point::new(
                        at.x - ux * back - uy * spread,
                        at.y - uy * back + ux * spread,
                    ));
                    p.line_to(at);
                    p.line_to(Point::new(
                        at.x - ux * back + uy * spread,
                        at.y - uy * back - ux * spread,
                    ));
                }),
                line,
            );
        }
    }
}
fn transient(
    f: &mut Frame,
    fit: Fit,
    geom: &LayerGeometry,
    kind: AnnotationKind,
    style: Style,
    active: Rectangle,
) {
    let [red, green, blue, alpha] = style.color;
    let color = Color::from_rgba8(red, green, blue, alpha as f32 / 255.);
    let sw = (style.stroke * fit.logical_scale()).max(0.65);
    match geom {
        LayerGeometry::Path(points) => {
            let points = points.iter().map(|&p| fit.point(p)).collect::<Vec<_>>();
            let Some(&first) = points.first() else {
                return;
            };
            if points.len() == 1 {
                f.fill(&Path::circle(first, sw / 2.), color);
                return;
            }
            let path = Path::new(|p| {
                p.move_to(first);
                for &q in &points[1..] {
                    p.line_to(q);
                }
            });
            let dash = [sw * 2., sw * 3.];
            let line = Stroke {
                line_dash: canvas::LineDash {
                    segments: if style.dashed { &dash } else { &[] },
                    offset: 0,
                },
                ..Stroke::default()
                    .with_color(color)
                    .with_width(sw)
                    .with_line_cap(canvas::LineCap::Round)
                    .with_line_join(canvas::LineJoin::Round)
            };
            f.stroke(&path, line);
            if matches!(kind, AnnotationKind::Line | AnnotationKind::Arrow) {
                paint_arrow_cap(f, first, points[1], style.start, sw, color);
                let end = if kind == AnnotationKind::Arrow && style.end == Cap::None {
                    Cap::Arrow
                } else {
                    style.end
                };
                paint_arrow_cap(
                    f,
                    *points.last().unwrap(),
                    points[points.len() - 2],
                    end,
                    sw,
                    color,
                );
            }
        }
        LayerGeometry::Box(r) => {
            let Some(z) = fit.project(*r) else {
                return;
            };
            match kind {
                AnnotationKind::Redact => f.fill_rectangle(z.position(), z.size(), REDACT),
                AnnotationKind::Highlight => {
                    f.fill_rectangle(z.position(), z.size(), color.scale_alpha(0.3))
                }
                AnnotationKind::Rectangle => f.stroke(
                    &Path::rectangle(z.position(), z.size()),
                    Stroke::default().with_color(color).with_width(sw),
                ),
                AnnotationKind::Ellipse => {
                    let path = Path::new(|p| {
                        for n in 0..=64 {
                            let angle = n as f32 * std::f32::consts::TAU / 64.;
                            let q = Point::new(
                                z.center_x() + z.width / 2. * angle.cos(),
                                z.center_y() + z.height / 2. * angle.sin(),
                            );
                            if n == 0 {
                                p.move_to(q);
                            } else {
                                p.line_to(q);
                            }
                        }
                        p.close();
                    });
                    f.stroke(&path, Stroke::default().with_color(color).with_width(sw));
                }
                AnnotationKind::Spotlight => {
                    let shade = Color::BLACK.scale_alpha(0.55);
                    for rect in [
                        Rectangle::new(
                            active.position(),
                            Size::new(active.width, (z.y - active.y).max(0.)),
                        ),
                        Rectangle::new(
                            Point::new(active.x, z.y + z.height),
                            Size::new(
                                active.width,
                                (active.y + active.height - z.y - z.height).max(0.),
                            ),
                        ),
                        Rectangle::new(
                            Point::new(active.x, z.y),
                            Size::new((z.x - active.x).max(0.), z.height),
                        ),
                        Rectangle::new(
                            Point::new(z.x + z.width, z.y),
                            Size::new((active.x + active.width - z.x - z.width).max(0.), z.height),
                        ),
                    ] {
                        if rect.width > 0. && rect.height > 0. {
                            f.fill_rectangle(rect.position(), rect.size(), shade);
                        }
                    }
                }
                _ => {} // Pixelation is committed by the shared compositor on release.
            }
            if matches!(
                kind,
                AnnotationKind::Blur | AnnotationKind::Redact | AnnotationKind::Spotlight
            ) {
                outline(f, z, false);
            }
        }
        LayerGeometry::Text { .. } | LayerGeometry::Step { .. } => {}
    }
}
/// Conservative local damage for transient annotation geometry; includes a
/// stroke's complete width, cap, and antialias fringe. Spotlight affects the
/// entire crop. Clip at the active ROI, not the original source or viewport.
fn transient_bounds(
    fit: Fit,
    geom: &LayerGeometry,
    kind: AnnotationKind,
    style: Style,
    active: Rectangle,
) -> Option<Rectangle> {
    if kind == AnnotationKind::Spotlight {
        return Some(active);
    }
    let region = match geom {
        LayerGeometry::Box(rect) => fit.project(*rect)?,
        LayerGeometry::Path(points) => {
            let mut points = points.iter().map(|&p| fit.point(p));
            let a = points.next()?;
            let (mut l, mut r, mut t, mut b) = (a.x, a.x, a.y, a.y);
            for p in points {
                l = l.min(p.x);
                r = r.max(p.x);
                t = t.min(p.y);
                b = b.max(p.y);
            }
            Rectangle::new(
                Point::new(l, t),
                Size::new((r - l).max(1.), (b - t).max(1.)),
            )
        }
        LayerGeometry::Text { .. } | LayerGeometry::Step { .. } => return None,
    };
    let padding = (style.stroke * fit.logical_scale()).max(0.65) * 5. + 10.;
    region.expand(padding).intersection(&active)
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
            .as_ref()
            .is_some_and(|d| d.epoch != self.epoch || !self.enabled)
        {
            s.drag = None;
        }
        let fit = Fit::new(b.size(), original(self.doc))?;
        let crop = self.doc.crop_bounds();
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
                let active = fit.project(crop)?;
                let h = handle_at(active, p);
                if h.is_none() && (!fit.near(p) || (self.tool != Tool::Crop && !active.contains(p)))
                {
                    return None;
                }
                let mode = if let Some(h) = h {
                    Mode::Frame(Some(h))
                } else if self.tool == Tool::Crop {
                    Mode::Frame(None)
                } else if self.tool == Tool::Select {
                    if let Some((id, i, m)) = self.selected_layer.and_then(|id| {
                        self.doc
                            .layer(id)
                            .and_then(|l| path_handle_at(fit, l, p).map(|(i, m)| (id, i, m)))
                    }) {
                        Mode::PathPoint(id, i, m)
                    } else if let Some(id) = self.doc.hit_layer(fit.source_point(p, crop)) {
                        if self.doc.layer(id).is_some_and(|l| !l.locked && l.visible) {
                            Mode::Move(id)
                        } else {
                            Mode::Pick(Some(id))
                        }
                    } else {
                        Mode::Frame(None)
                    }
                } else {
                    Mode::Draw
                };
                let points = if self.tool == Tool::Brush && matches!(mode, Mode::Draw) {
                    vec![fit.source_point(p, crop)]
                } else {
                    Vec::new()
                };
                s.drag = Some(Drag {
                    epoch: self.epoch,
                    origin: p,
                    end: p,
                    mode,
                    points,
                });
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if s.drag.is_some() => {
                let d = s.drag.as_mut()?;
                d.end = Point::new(position.x - b.x, position.y - b.y);
                if self.tool == Tool::Brush
                    && matches!(d.mode, Mode::Draw)
                    && d.points.len() < MAX_STROKE_POINTS
                {
                    let p = fit.source_point(d.end, crop);
                    // Event positions can repeat under high-rate mice. Coalesce only
                    // exact duplicates; the committed path still contains each sample.
                    if d.points.last() != Some(&p) {
                        d.points.push(p);
                    }
                }
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let mut d = s.drag.take()?;
                d.end = cur.position_from(b.position()).unwrap_or(d.end);
                let message = match d.mode {
                    Mode::Frame(Some(_)) => frame_geometry(fit, &d, crop, self.tool)
                        .map(|r| Message::ResizeFrame(self.epoch, r)),
                    Mode::Frame(None) if self.tool == Tool::Select && !d.moved() => {
                        Some(Message::PickLayer(self.epoch, None))
                    }
                    Mode::Frame(None) => frame_geometry(fit, &d, crop, self.tool)
                        .map(|r| Message::Apply(self.epoch, self.tool, r)),
                    Mode::Pick(id) => Some(Message::PickLayer(self.epoch, id)),
                    Mode::Move(id) | Mode::PathPoint(id, _, _) => self
                        .doc
                        .layer(id)
                        .and_then(|l| layer_geometry(fit, &d, l))
                        .map(|g| Message::MoveLayerGeometry(self.epoch, id, g))
                        .or_else(|| Some(Message::PickLayer(self.epoch, Some(id)))),
                    Mode::Draw if self.tool == Tool::Text => Some(Message::TextAt(
                        self.epoch,
                        fit.source_point(d.origin, crop),
                    )),
                    Mode::Draw if self.tool == Tool::Redact => {
                        annotation_geometry(fit, &d, crop, self.tool).and_then(|g| {
                            if let LayerGeometry::Box(r) = g {
                                Some(Message::Apply(self.epoch, self.tool, r))
                            } else {
                                None
                            }
                        })
                    }
                    Mode::Draw => annotation_geometry(fit, &d, crop, self.tool)
                        .map(|g| Message::Annotate(self.epoch, self.tool, g)),
                };
                Some(
                    message
                        .map_or_else(Action::request_redraw, Action::publish)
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
        theme: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Some(fit) = Fit::new(b.size(), original(self.doc)) else {
            return vec![];
        };
        let crop = self.doc.crop_bounds();
        let drag = s
            .drag
            .as_ref()
            .filter(|d| d.epoch == self.epoch && self.enabled);
        let active = drag
            .and_then(|d| frame_geometry(fit, d, crop, self.tool))
            .unwrap_or(crop);
        // Static committed pixels are composed by RasterState. Keep the static
        // crop mask/frame in an independent cache as well, so moving a small
        // annotation does not mark its entire dimmed surroundings dirty.
        if active != crop {
            if s.motion_rect.replace(Some((self.epoch, active))) != Some((self.epoch, active)) {
                s.motion_frame.clear();
            }
            return vec![s.motion_frame.draw(r, b.size(), |frame| {
                if let Some(z) = fit.project(active) {
                    shade(frame, b.size(), z);
                    outline(frame, z, true);
                }
            })];
        }
        let mut frames = Vec::with_capacity(3);
        s.transient.clear();
        if let Some(z) = fit.project(crop) {
            if let Some(d) = drag
                && matches!(d.mode, Mode::Draw)
            {
                if let (Some(kind), Some(geom)) = (
                    self.tool.kind(),
                    annotation_geometry(fit, d, crop, self.tool),
                ) {
                    if let Some(dirty) = transient_bounds(fit, &geom, kind, self.style, z) {
                        frames.push(s.transient.draw_with_bounds(r, dirty, |f| {
                            transient(f, fit, &geom, kind, self.style, z)
                        }));
                    }
                }
            }
        }
        frames.push(self.cache.draw(r, b.size(), |frame| {
            if let Some(z) = fit.project(crop) {
                shade(frame, b.size(), z);
                outline(frame, z, true);
            }
        }));
        let candidate = drag.and_then(|d| {
            let (Mode::Move(id) | Mode::PathPoint(id, _, _)) = d.mode else {
                return None;
            };
            let layer = self.doc.layer(id)?;
            let mut candidate = layer.clone();
            candidate.geometry = layer_geometry(fit, d, layer)?;
            Some(candidate)
        });
        let selected = if self.tool == Tool::Select
            && !drag.is_some_and(|d| matches!(d.mode, Mode::Frame(_)))
        {
            self.selected_layer.and_then(|id| self.doc.layer(id))
        } else {
            None
        };
        if let Some(layer) = candidate.as_ref().or(selected) {
            // Old committed pixels, including redaction, stay visible until
            // release. Only an outline/handles at the proposed position move.
            let (x, y, w, h) = layer.bounds();
            let a = fit.point((x, y));
            let c = fit.point((x + w, y + h));
            let dirty =
                Rectangle::new(a, Size::new((c.x - a.x).max(1.), (c.y - a.y).max(1.))).expand(9.);
            if let Some(dirty) = dirty.intersection(&Rectangle::with_size(b.size())) {
                frames.push(s.transient.draw_with_bounds(r, dirty, |f| {
                    selected_layer_outline(f, fit, layer, tokens(theme).accent)
                }));
            }
        }
        frames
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
        }
        let Some(active) = f.project(self.doc.crop_bounds()) else {
            return Default::default();
        };
        if let Some(h) = handle_at(active, p) {
            return match h {
                (0, _) => mouse::Interaction::ResizingVertically,
                (_, 0) => mouse::Interaction::ResizingHorizontally,
                (a, b) if a == b => mouse::Interaction::ResizingDiagonallyDown,
                _ => mouse::Interaction::ResizingDiagonallyUp,
            };
        }
        if self.tool == Tool::Select && active.contains(p) {
            if self
                .selected_layer
                .and_then(|id| self.doc.layer(id))
                .is_some_and(|l| path_handle_at(f, l, p).is_some())
            {
                return mouse::Interaction::Move;
            }
            return if self
                .doc
                .hit_layer(f.source_point(p, self.doc.crop_bounds()))
                .and_then(|id| self.doc.layer(id))
                .is_some_and(|l| l.locked)
            {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::Move
            };
        }
        if self.tool == Tool::Text && active.contains(p) {
            mouse::Interaction::Text
        } else if (self.tool == Tool::Crop && f.near(p))
            || (self.tool != Tool::Select && active.contains(p))
        {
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
