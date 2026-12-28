//! CPU composition for export and view-sized previews. Effects sample the immutable
//! source and run under annotations, following the original Pentad screenshot model.
use crate::annotation::{AnnotationKind as Kind, Cap, Geometry, Layer};
use crate::document::PixelRect;
use std::sync::Arc;
use tiny_skia::{
    FillRule, IntSize, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    StrokeDash, Transform,
};

struct View {
    region: PixelRect,
    w: u32,
    h: u32,
    sx: f32,
    sy: f32,
}
impl View {
    fn new(region: PixelRect, w: u32, h: u32) -> Self {
        Self {
            region,
            w,
            h,
            sx: w as f32 / region.width as f32,
            sy: h as f32 / region.height as f32,
        }
    }
    fn map(&self, p: (f32, f32)) -> (f32, f32) {
        (
            (p.0 - self.region.x as f32) * self.sx,
            (p.1 - self.region.y as f32) * self.sy,
        )
    }
    fn transform(&self) -> Transform {
        Transform::from_row(
            self.sx,
            0.,
            0.,
            self.sy,
            -(self.region.x as f32) * self.sx,
            -(self.region.y as f32) * self.sy,
        )
    }
    fn source_pixel(&self, x: u32, y: u32) -> (u32, u32) {
        (
            self.region.x
                + (((2 * u64::from(x) + 1) * u64::from(self.region.width))
                    / (2 * u64::from(self.w))) as u32,
            self.region.y
                + (((2 * u64::from(y) + 1) * u64::from(self.region.height))
                    / (2 * u64::from(self.h))) as u32,
        )
    }
    fn clipped_bounds(&self, r: PixelRect) -> Option<(u32, u32, u32, u32)> {
        let c = r.intersection(self.region)?;
        let (x, y) = self.map((c.x as f32, c.y as f32));
        let (r, b) = self.map(((c.x + c.width) as f32, (c.y + c.height) as f32));
        Some((
            x.floor().max(0.) as u32,
            y.floor().max(0.) as u32,
            (r.ceil() as u32).min(self.w),
            (b.ceil() as u32).min(self.h),
        ))
    }
}
fn premul(pixel: &[u8]) -> [u8; 4] {
    let a = u16::from(pixel[3]);
    let f = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
    [f(pixel[0]), f(pixel[1]), f(pixel[2]), pixel[3]]
}
fn straight(px: &mut [u8]) {
    let a = u32::from(px[3]);
    if a == 0 {
        px[..3].fill(0)
    } else if a != 255 {
        for c in &mut px[..3] {
            *c = ((u32::from(*c).min(a) * 255 + a / 2) / a) as u8;
        }
    }
}
fn blend(dst: &mut [u8], src: [u8; 4]) {
    let p = premul(&src);
    let inv = 255 - u16::from(src[3]);
    for i in 0..4 {
        dst[i] = (u16::from(p[i]) + (u16::from(dst[i]) * inv + 127) / 255).min(255) as u8;
    }
}
fn paint(c: [u8; 4], aa: bool) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = aa;
    p
}
fn stroke(layer: &Layer) -> Stroke {
    let width = layer.style.stroke;
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        dash: if layer.style.dashed {
            StrokeDash::new(vec![width * 3., width * 2.], 0.)
        } else {
            None
        },
        ..Default::default()
    }
}
fn box_rect(r: PixelRect) -> Option<Rect> {
    Rect::from_xywh(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, r)
}
fn draw_cap(
    pix: &mut Pixmap,
    p: (f32, f32),
    other: (f32, f32),
    cap: Cap,
    layer: &Layer,
    view: &View,
) {
    let (x, y) = p;
    let angle = (y - other.1).atan2(x - other.0);
    let width = layer.style.stroke;
    let pen = paint(layer.style.color, true);
    let mut s = stroke(layer);
    s.dash = None;
    match cap {
        Cap::None => {}
        Cap::Dot => {
            if let Some(path) = circle(x, y, (width * 1.5).max(4.)) {
                pix.fill_path(&path, &pen, FillRule::Winding, view.transform(), None);
            }
        }
        Cap::Arrow => {
            let mut b = PathBuilder::new();
            let size = (width * 4.).max(12.);
            for sign in [-1., 1.] {
                let a = angle + sign * std::f32::consts::PI / 6.;
                b.move_to(x, y);
                b.line_to(x - size * a.cos(), y - size * a.sin());
            }
            if let Some(path) = b.finish() {
                pix.stroke_path(&path, &pen, &s, view.transform(), None);
            }
        }
        Cap::Bar => {
            let size = (width * 2.).max(6.);
            let (dx, dy) = (-angle.sin() * size, angle.cos() * size);
            let mut b = PathBuilder::new();
            b.move_to(x + dx, y + dy);
            b.line_to(x - dx, y - dy);
            if let Some(path) = b.finish() {
                pix.stroke_path(&path, &pen, &s, view.transform(), None);
            }
        }
    }
}
/// All visible redact rectangles protect the source sample, not only the final
/// paint order. Otherwise a pixelated block touching a redaction can reveal the
/// original masked pixel via its color average. Compact word runs bound memory.
struct Protected {
    region: PixelRect,
    stride: usize,
    words: Vec<u64>,
}
impl Protected {
    fn new(region: PixelRect, redactions: impl Iterator<Item = PixelRect>) -> Result<Self, String> {
        let stride = (region.width as usize).div_ceil(64);
        let count = stride * region.height as usize;
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| "Not enough memory for redacted source mask")?;
        words.resize(count, 0u64);
        for r in redactions.filter_map(|r| r.intersection(region)) {
            let start = (r.x - region.x) as usize;
            let end = start + r.width as usize;
            for y in (r.y - region.y)..(r.y - region.y + r.height) {
                let row = y as usize * stride;
                for word in start / 64..=(end - 1) / 64 {
                    let lo = start.saturating_sub(word * 64).min(64);
                    let hi = end.saturating_sub(word * 64).min(64);
                    let mask = (u64::MAX << lo) & (u64::MAX >> (64 - hi));
                    words[row + word] |= mask;
                }
            }
        }
        Ok(Self {
            region,
            stride,
            words,
        })
    }
    fn has(&self, x: u32, y: u32) -> bool {
        let ix = (x - self.region.x) as usize;
        let iy = (y - self.region.y) as usize;
        self.words[iy * self.stride + ix / 64] & (1u64 << (ix % 64)) != 0
    }
}
fn pixelate(
    pix: &mut Pixmap,
    src: &[u8],
    sw: u32,
    sh: u32,
    rect: PixelRect,
    block: u32,
    view: &View,
    protected: Option<&Protected>,
) {
    let Some(rect) = rect.intersection(PixelRect {
        x: 0,
        y: 0,
        width: sw,
        height: sh,
    }) else {
        return;
    };
    let Some((l, t, r, b)) = view.clipped_bounds(rect) else {
        return;
    };
    let data = pix.data_mut();
    // Scan blocks in row-major order instead of retaining a potentially huge
    // block map. Every pixel belongs to at most one block in the source region.
    let Some(roi) = rect.intersection(view.region) else {
        return;
    };
    let first_x = rect.x + (roi.x - rect.x) / block * block;
    let first_y = rect.y + (roi.y - rect.y) / block * block;
    for by in (first_y..roi.y + roi.height).step_by(block as usize) {
        let ey = (by + block).min(rect.y + rect.height);
        for bx in (first_x..roi.x + roi.width).step_by(block as usize) {
            let ex = (bx + block).min(rect.x + rect.width);
            let Some((bl, bt, br, bb)) = view.clipped_bounds(PixelRect {
                x: bx,
                y: by,
                width: ex - bx,
                height: ey - by,
            }) else {
                continue;
            };
            // Some blocks are narrower than a preview texel. Skip those not sampled.
            let (bl, bt, br, bb) = (bl.max(l), bt.max(t), br.min(r), bb.min(b));
            if bl >= br || bt >= bb {
                continue;
            }
            // The visible ROI is also the sample boundary. Pixels cropped away must
            // never tint an exported block, including small partial edge blocks.
            let (sl, st) = (bx.max(view.region.x), by.max(view.region.y));
            let (sr, sb) = (
                ex.min(view.region.x + view.region.width),
                ey.min(view.region.y + view.region.height),
            );
            if sl >= sr || st >= sb {
                continue;
            }
            let n = u64::from(sr - sl) * u64::from(sb - st);
            let mut sums = [0u64; 3];
            for yy in st..sb {
                for xx in sl..sr {
                    let at = (yy as usize * sw as usize + xx as usize) * 4;
                    let c = if protected.is_some_and(|p| p.has(xx, yy)) {
                        [17, 17, 17, 255]
                    } else {
                        premul(&src[at..at + 4])
                    };
                    for j in 0..3 {
                        sums[j] += u64::from(c[j]);
                    }
                }
            }
            let color = [
                ((sums[0] + n / 2) / n) as u8,
                ((sums[1] + n / 2) / n) as u8,
                ((sums[2] + n / 2) / n) as u8,
                255,
            ];
            for y in bt..bb {
                for x in bl..br {
                    let (ix, iy) = view.source_pixel(x, y);
                    if ix < bx || ix >= ex || iy < by || iy >= ey {
                        continue;
                    }
                    let offset = (y as usize * view.w as usize + x as usize) * 4;
                    data[offset..offset + 4].copy_from_slice(&color);
                }
            }
        }
    }
}
fn spotlight(pix: &mut Pixmap, holes: &[PixelRect], view: &View) {
    // Union all source-relative focus rectangles; apply one 55% veil, not a
    // stack of veils. The opaque redaction, text and drawings remain above it.
    let mut spans = Vec::with_capacity(holes.len());
    let data = pix.data_mut();
    for y in 0..view.h {
        spans.clear();
        let (_, sy) = view.source_pixel(0, y);
        for r in holes {
            if sy >= r.y && sy < r.y + r.height {
                if let Some((l, _, rr, _)) = view.clipped_bounds(*r) {
                    spans.push((l, rr));
                }
            }
        }
        spans.sort_unstable();
        let mut cursor = 0;
        let row =
            &mut data[y as usize * view.w as usize * 4..(y as usize + 1) * view.w as usize * 4];
        for &(l, r) in &spans {
            if l > cursor {
                for p in row[cursor as usize * 4..l as usize * 4].chunks_exact_mut(4) {
                    blend(p, [0, 0, 0, 140]);
                }
            }
            cursor = cursor.max(r);
        }
        for p in row[cursor as usize * 4..].chunks_exact_mut(4) {
            blend(p, [0, 0, 0, 140]);
        }
    }
}
struct TextRaster {
    fonts: cosmic_text::FontSystem,
    cache: cosmic_text::SwashCache,
}
impl TextRaster {
    fn new() -> Self {
        let mut fonts = cosmic_text::FontSystem::new();
        fonts.db_mut().load_font_data(
            include_bytes!("../../../src/pentad_capture/assets/fonts/Geist-Variable.ttf").to_vec(),
        );
        Self {
            fonts,
            cache: cosmic_text::SwashCache::new(),
        }
    }
    fn draw(
        &mut self,
        pix: &mut Pixmap,
        text: &str,
        at: (f32, f32),
        size: f32,
        color: [u8; 4],
        center: bool,
        view: &View,
    ) {
        use cosmic_text::{Attrs, Buffer, Family, Metrics, Shaping, Weight, Wrap};
        let size = (size * view.sy).clamp(1., 1024.);
        let line = size * 1.25;
        let mut buf = Buffer::new(&mut self.fonts, Metrics::new(size, line));
        buf.set_wrap(&mut self.fonts, Wrap::None);
        buf.set_size(&mut self.fonts, None, None);
        buf.set_text(
            &mut self.fonts,
            text,
            &Attrs::new()
                .family(Family::Name("Geist"))
                .weight(if center { Weight::BOLD } else { Weight::NORMAL }),
            Shaping::Advanced,
            None,
        );
        buf.shape_until_scroll(&mut self.fonts, false);
        let (mut ox, mut oy) = view.map(at);
        if center {
            let w = buf.layout_runs().map(|r| r.line_w).fold(0., f32::max);
            ox -= w / 2.;
            oy -= line / 2.;
        }
        let (ox, oy) = (ox.round() as i32, oy.round() as i32);
        let data = pix.data_mut();
        buf.draw(
            &mut self.fonts,
            &mut self.cache,
            cosmic_text::Color::rgba(color[0], color[1], color[2], color[3]),
            |x, y, _, _, c| {
                let (x, y) = (ox.saturating_add(x), oy.saturating_add(y));
                if x < 0 || y < 0 || x >= view.w as i32 || y >= view.h as i32 {
                    return;
                }
                let i = (y as usize * view.w as usize + x as usize) * 4;
                blend(&mut data[i..i + 4], [c.r(), c.g(), c.b(), c.a()]);
            },
        );
    }
}
fn draw_layer(pix: &mut Pixmap, layer: &Layer, view: &View, fonts: &mut Option<TextRaster>) {
    let p = paint(layer.style.color, true);
    let transform = view.transform();
    match (&layer.kind, &layer.geometry) {
        (Kind::Redact, Geometry::Box(r)) => {
            if let Some((l, t, r, b)) = view.clipped_bounds(*r) {
                for y in t..b {
                    for x in l..r {
                        let offset = (y as usize * view.w as usize + x as usize) * 4;
                        pix.data_mut()[offset..offset + 4].copy_from_slice(&[17, 17, 17, 255]);
                    }
                }
            }
        }
        (Kind::Highlight, Geometry::Box(r)) => {
            if let Some(r) = box_rect(*r) {
                let mut c = layer.style.color;
                c[3] = ((u16::from(c[3]) * 77 + 127) / 255) as u8;
                pix.fill_rect(r, &paint(c, false), transform, None);
            }
        }
        (Kind::Rectangle | Kind::Ellipse, Geometry::Box(r)) => {
            if let Some(r) = box_rect(*r) {
                let mut b = PathBuilder::new();
                if layer.kind == Kind::Ellipse {
                    b.push_oval(r);
                } else {
                    b.push_rect(r);
                }
                if let Some(path) = b.finish() {
                    pix.stroke_path(&path, &p, &stroke(layer), transform, None);
                }
            }
        }
        (Kind::Brush | Kind::Line | Kind::Arrow, Geometry::Path(points)) => {
            if let Some(&(x, y)) = points.first() {
                if points.len() == 1 {
                    if let Some(path) = circle(x, y, layer.style.stroke / 2.) {
                        pix.fill_path(&path, &p, FillRule::Winding, transform, None);
                    }
                } else {
                    let mut b = PathBuilder::new();
                    b.move_to(x, y);
                    for &(x, y) in &points[1..] {
                        b.line_to(x, y);
                    }
                    if let Some(path) = b.finish() {
                        pix.stroke_path(&path, &p, &stroke(layer), transform, None);
                    }
                    if layer.kind != Kind::Brush {
                        let last = points.len() - 1;
                        let a = points.iter().skip(1).find(|&&q| q != points[0]);
                        let b = points[..last].iter().rev().find(|&&q| q != points[last]);
                        if let Some(&a) = a {
                            draw_cap(pix, points[0], a, layer.style.start, layer, view);
                        }
                        if let Some(&b) = b {
                            draw_cap(pix, points[last], b, layer.style.end, layer, view);
                        }
                    }
                }
            }
        }
        (Kind::Text, Geometry::Text { position, value }) => {
            fonts.get_or_insert_with(TextRaster::new).draw(
                pix,
                value,
                *position,
                layer.style.font_size,
                layer.style.color,
                false,
                view,
            )
        }
        (
            Kind::Step,
            Geometry::Step {
                position: (x, y),
                number,
            },
        ) => {
            let radius = layer.style.font_size.max(12.) / 2.;
            if let Some(path) = circle(*x, *y, radius) {
                pix.fill_path(&path, &p, FillRule::Winding, transform, None);
            }
            let [r, g, b, _] = layer.style.color;
            let ink = if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 150_000 {
                [17, 17, 17, 255]
            } else {
                [255, 255, 255, 255]
            };
            let label = number.to_string();
            fonts.get_or_insert_with(TextRaster::new).draw(
                pix,
                &label,
                (*x, *y),
                radius * if label.len() > 2 { 0.85 } else { 1.1 },
                ink,
                true,
                view,
            );
        }
        _ => {}
    }
}
pub(crate) fn render(
    src: &[u8],
    sw: u32,
    sh: u32,
    region: PixelRect,
    w: u32,
    h: u32,
    layers: &[Arc<Layer>],
) -> Result<Vec<u8>, String> {
    let view = View::new(region, w, h);
    let size = IntSize::from_wh(w, h).ok_or("Invalid layer render dimensions")?;
    let count = w as usize * h as usize * 4;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(count)
        .map_err(|_| "Not enough memory to composite screenshot")?;
    if w == region.width && h == region.height {
        for y in region.y..region.y + region.height {
            let index = (y as usize * sw as usize + region.x as usize) * 4;
            for p in src[index..index + w as usize * 4].chunks_exact(4) {
                pixels.extend_from_slice(&premul(p));
            }
        }
    } else {
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = view.source_pixel(x, y);
                let i = (sy as usize * sw as usize + sx as usize) * 4;
                pixels.extend_from_slice(&premul(&src[i..i + 4]));
            }
        }
    }
    let mut pix = Pixmap::from_vec(pixels, size).ok_or("Invalid layer pixel storage")?;
    let has_blur = layers.iter().any(|l| l.visible && l.kind == Kind::Blur);
    let redactions = || {
        layers.iter().filter_map(|l| {
            if l.visible && l.kind == Kind::Redact {
                if let Geometry::Box(r) = l.geometry {
                    Some(r)
                } else {
                    None
                }
            } else {
                None
            }
        })
    };
    let protected = if has_blur && redactions().next().is_some() {
        Some(Protected::new(view.region, redactions())?)
    } else {
        None
    };
    for l in layers.iter().filter(|l| l.visible && l.kind == Kind::Blur) {
        if let Geometry::Box(r) = l.geometry {
            pixelate(
                &mut pix,
                src,
                sw,
                sh,
                r,
                l.style.block,
                &view,
                protected.as_ref(),
            );
        }
    }
    let holes: Vec<_> = layers
        .iter()
        .filter_map(|l| {
            if l.visible && l.kind == Kind::Spotlight {
                if let Geometry::Box(r) = l.geometry {
                    Some(r)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect();
    if !holes.is_empty() {
        spotlight(&mut pix, &holes, &view);
    }
    let mut fonts = None;
    for l in layers
        .iter()
        .filter(|l| l.visible && !matches!(l.kind, Kind::Blur | Kind::Spotlight))
    {
        draw_layer(&mut pix, l, &view, &mut fonts);
    }
    let mut pixels = pix.take();
    for p in pixels.chunks_exact_mut(4) {
        straight(p);
    }
    Ok(pixels)
}
