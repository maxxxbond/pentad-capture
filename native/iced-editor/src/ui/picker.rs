//! Area selection over a still picture of the desktop.
//!
//! GNOME and Plasma do not let an app draw over the live desktop, so the desktop
//! takes one picture and the area is chosen on it, full screen.
use super::{
    Document, Element, Length, Message, PixelRect, Point, Size, appearance, image, surface,
};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, image as raster, layout,
    renderer::{Quad, Style},
    text::{LineHeight, Renderer as _, Shaping, Text, Wrapping},
    widget::{Tree, tree},
};
use iced::widget::{container, stack, text};
use iced::{Color, Rectangle, Renderer, Theme, Vector, mouse};
use std::{cell::RefCell, collections::HashMap};

/// Side of a picture tile, in screen pixels.
const TILE: usize = 32;
const LEAST: f32 = 4.;
/// How much light the part that is not chosen keeps, of 256.
const DIM: u32 = 150;

pub(super) struct Picker {
    pub doc: Document,
    handle: image::Handle,
    fitted: Option<Fitted>,
    pub dragging: bool,
}
/// The picture cut into small tiles at the screen's own pixels, bright and dimmed. Drawing
/// an image is the slow part for the software renderer, and it repaints every image that a
/// change touches from corner to corner. Small tiles keep the selection at the pointer.
struct Fitted {
    view: Size,
    scale: f32,
    /// The picture on the screen, in screen pixels.
    area: Edges,
    pixels: Vec<u8>,
    tiles: Vec<Tile>,
}
struct Tile {
    at: Edges,
    bright: image::Handle,
    dim: image::Handle,
}
/// Left, top, right and bottom in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edges(i32, i32, i32, i32);
impl Edges {
    fn grow(self, by: i32) -> Self {
        Self(self.0 - by, self.1 - by, self.2 + by, self.3 + by)
    }
    fn contains(self, o: Self) -> bool {
        self.0 <= o.0 && self.1 <= o.1 && self.2 >= o.2 && self.3 >= o.3
    }
    fn touches(self, o: Self) -> bool {
        self.0 < o.2 && o.0 < self.2 && self.1 < o.3 && o.1 < self.3
    }
    fn has(self, x: i32, y: i32) -> bool {
        (self.0..self.2).contains(&x) && (self.1..self.3).contains(&y)
    }
    /// The part of these edges that a tile can see, with a margin for the frame.
    fn seen_from(self, tile: Self) -> Self {
        let t = tile.grow(2);
        Self(
            self.0.clamp(t.0, t.2),
            self.1.clamp(t.1, t.3),
            self.2.clamp(t.0, t.2),
            self.3.clamp(t.1, t.3),
        )
    }
    /// Where the renderer draws a picture of exactly this size. It finds the first pixel by
    /// dividing and cutting off the rest, so on a fractional scale a rounding error would
    /// move the tile by one pixel and leave a line between tiles. A hair inside is safe.
    fn on_grid(self, scale: f32) -> Rectangle {
        self.logical(scale) + Vector::new(0.02 / scale, 0.02 / scale)
    }
    fn logical(self, scale: f32) -> Rectangle {
        Rectangle::new(
            Point::new(self.0 as f32 / scale, self.1 as f32 / scale),
            Size::new(
                (self.2 - self.0) as f32 / scale,
                (self.3 - self.1) as f32 / scale,
            ),
        )
    }
}
fn dimmed(c: u8) -> u8 {
    (u32::from(c) * DIM / 256) as u8
}
impl Fitted {
    fn new(doc: &Document, view: Size, scale: f32) -> Self {
        let size = doc.original_size();
        let at = placed(Size::new(view.width * scale, view.height * scale), size);
        let (w, h) = (
            (at.width.round() as i32).max(1),
            (at.height.round() as i32).max(1),
        );
        let (x, y) = (at.x.round() as i32, at.y.round() as i32);
        let mut fitted = Self {
            view,
            scale,
            area: Edges(x, y, x + w, y + h),
            pixels: if (w as u32, h as u32) == size {
                doc.original_rgba().to_vec()
            } else {
                surface::resample(doc, w as u32, h as u32)
            },
            tiles: Vec::new(),
        };
        let all = fitted.area;
        for top in (all.1..all.3).step_by(TILE) {
            for left in (all.0..all.2).step_by(TILE) {
                let at = Edges(
                    left,
                    top,
                    (left + TILE as i32).min(all.2),
                    (top + TILE as i32).min(all.3),
                );
                fitted.tiles.push(Tile {
                    at,
                    bright: fitted.paint(at, Some(at)),
                    dim: fitted.paint(at, None),
                });
            }
        }
        fitted
    }
    /// One tile: bright where chosen, a white hairline around that, dim elsewhere.
    fn paint(&self, tile: Edges, chosen: Option<Edges>) -> image::Handle {
        let (w, h) = ((tile.2 - tile.0) as u32, (tile.3 - tile.1) as u32);
        let stride = (self.area.2 - self.area.0) as usize;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in tile.1..tile.3 {
            let row = (y - self.area.1) as usize * stride;
            for x in tile.0..tile.2 {
                let i = (row + (x - self.area.0) as usize) * 4;
                let p = &self.pixels[i..i + 4];
                match chosen {
                    Some(c) if c.has(x, y) => px.extend_from_slice(p),
                    Some(c) if c.grow(1).has(x, y) => px.extend_from_slice(&[255; 4]),
                    _ => px.extend_from_slice(&[dimmed(p[0]), dimmed(p[1]), dimmed(p[2]), p[3]]),
                }
            }
        }
        image::Handle::from_rgba(w, h, px)
    }
    /// The chosen picture pixels on the screen, on whole screen pixels.
    fn project(&self, r: PixelRect, size: (u32, u32)) -> Edges {
        let all = self.area;
        let edge = |v: u32, of: u32, to: i32| {
            ((i64::from(v) * i64::from(to) + i64::from(of) / 2) / i64::from(of)) as i32
        };
        let (w, h) = (all.2 - all.0, all.3 - all.1);
        let (left, top) = (all.0 + edge(r.x, size.0, w), all.1 + edge(r.y, size.1, h));
        Edges(
            left,
            top,
            (all.0 + edge(r.x + r.width, size.0, w)).max(left + 1),
            (all.1 + edge(r.y + r.height, size.1, h)).max(top + 1),
        )
    }
}
impl Picker {
    pub(super) fn new(doc: Document) -> Self {
        let (w, h) = doc.original_size();
        let handle = image::Handle::from_rgba(
            w,
            h,
            super::Bytes::from_owner(super::PixelOwner(doc.original_rgba())),
        );
        Self {
            doc,
            handle,
            fitted: None,
            dragging: false,
        }
    }
    /// Cut the tiles once the full-screen window has told its size and scale.
    pub(super) fn fit(&mut self, view: Size, scale: f32) {
        let known = scale.is_finite() && scale > 0. && view.width >= 1. && view.height >= 1.;
        let same = |f: &Fitted| f.view == view && f.scale == scale;
        if known && !self.fitted.as_ref().is_some_and(same) {
            self.fitted = Some(Fitted::new(&self.doc, view, scale));
        }
    }
    /// Only the chosen pixels go on to the editor; the rest of the desktop is dropped.
    pub(super) fn cut(&self, r: PixelRect) -> Result<Document, String> {
        let (w, h) = self.doc.original_size();
        if r.width == 0
            || r.height == 0
            || r.x.checked_add(r.width).is_none_or(|x| x > w)
            || r.y.checked_add(r.height).is_none_or(|y| y > h)
        {
            return Err("The selected area is outside the picture".into());
        }
        let source = self.doc.original_rgba();
        let row = r.width as usize * 4;
        let mut out = Vec::with_capacity(row * r.height as usize);
        for y in r.y..r.y + r.height {
            let at = (y as usize * w as usize + r.x as usize) * 4;
            out.extend_from_slice(&source[at..at + row]);
        }
        Document::from_rgba(r.width, r.height, out)
    }
}

/// Where the whole picture sits on the screen.
fn placed(view: Size, (w, h): (u32, u32)) -> Rectangle {
    let (w, h) = (w as f32, h as f32);
    let k = (view.width / w).min(view.height / h);
    let (w, h) = (w * k, h * k);
    Rectangle::new(
        Point::new((view.width - w) / 2., (view.height - h) / 2.),
        Size::new(w, h),
    )
}
fn inside(p: Point, r: Rectangle) -> Point {
    Point::new(
        p.x.clamp(r.x, r.x + r.width),
        p.y.clamp(r.y, r.y + r.height),
    )
}
fn between(a: Point, b: Point) -> Rectangle {
    Rectangle::new(
        Point::new(a.x.min(b.x), a.y.min(b.y)),
        Size::new((a.x - b.x).abs(), (a.y - b.y).abs()),
    )
}
/// Every pixel the selection touches. `None` for a click or a slip of the hand.
fn pixels(a: Point, b: Point, view: Size, size: (u32, u32)) -> Option<PixelRect> {
    let r = placed(view, size);
    let (a, b) = (inside(a, r), inside(b, r));
    let s = between(a, b);
    if s.width < LEAST || s.height < LEAST {
        return None;
    }
    let k = r.width / size.0 as f32;
    // A hair of tolerance keeps float noise from adding a pixel column.
    let low = |v: f32| (v / k + 1e-3).floor().max(0.) as u32;
    let high = |v: f32, end: u32| ((v / k - 1e-3).ceil() as u32).min(end);
    let (x, y) = (low(s.x - r.x), low(s.y - r.y));
    Some(PixelRect {
        x,
        y,
        width: high(s.x + s.width - r.x, size.0).checked_sub(x)?.max(1),
        height: high(s.y + s.height - r.y, size.1).checked_sub(y)?.max(1),
    })
}

struct Area<'a> {
    fitted: &'a Fitted,
    size: (u32, u32),
}
#[derive(Default)]
struct Drag {
    from: Option<Point>,
    to: Point,
    /// Tiles on the edge of the selection as last drawn, by their number. Keeping them lets
    /// the renderer see that the sides which did not move are the same.
    edge: RefCell<HashMap<usize, (Edges, image::Handle)>>,
}
impl Widget<Message, Theme, Renderer> for Area<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Drag>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Drag::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let iced::Event::Mouse(event) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<Drag>();
        let bounds = layout.bounds();
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let Some(p) = cursor.position_in(bounds) else {
                    return;
                };
                *state = Drag {
                    from: Some(p),
                    to: p,
                    ..Drag::default()
                };
                shell.publish(Message::PickerDrag(true));
            }
            mouse::Event::CursorMoved { .. } if state.from.is_some() => {
                if let Some(p) = cursor.position_from(bounds.position()) {
                    state.to = p;
                    shell.request_redraw();
                }
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let Some(from) = state.from.take() else {
                    return;
                };
                let to = cursor.position_from(bounds.position()).unwrap_or(state.to);
                shell.publish(
                    pixels(from, to, bounds.size(), self.size)
                        .map_or(Message::PickerDrag(false), Message::Picked),
                );
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                shell.publish(Message::PickerCancel);
            }
            _ => return,
        }
        shell.capture_event();
    }
    fn mouse_interaction(
        &self,
        _: &Tree,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::Crosshair
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        _: &Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        use raster::Renderer as _;
        let state = tree.state.downcast_ref::<Drag>();
        let bounds = layout.bounds();
        let offset = Vector::new(bounds.x, bounds.y);
        let chosen = state
            .from
            .and_then(|from| pixels(from, state.to, bounds.size(), self.size));
        let hole = chosen.map(|c| self.fitted.project(c, self.size));
        let mut edge = state.edge.borrow_mut();
        // The renderer compares frames image by image, in order, so there is always exactly
        // one image for each tile.
        r.with_layer(bounds, |r| {
            // Bars beside a picture of another shape. Nothing may lie under the whole picture:
            // every repaint would fill all of it again.
            let all = self.fitted.area.logical(self.fitted.scale);
            let (w, h) = (bounds.width, bounds.height);
            for (x, y, w, h) in [
                (0., 0., w, all.y),
                (0., all.y + all.height, w, h - all.y - all.height),
                (0., 0., all.x, h),
                (all.x + all.width, 0., w - all.x - all.width, h),
            ] {
                if w >= 0.5 && h >= 0.5 {
                    let bar = Rectangle::new(Point::new(x, y), Size::new(w, h));
                    r.fill_quad(
                        Quad {
                            bounds: bar + offset,
                            ..Quad::default()
                        },
                        Color::BLACK,
                    );
                }
            }
            for (i, t) in self.fitted.tiles.iter().enumerate() {
                let handle = match hole {
                    Some(h) if h.contains(t.at) => t.bright.clone(),
                    Some(h) if h.grow(1).touches(t.at) => {
                        let seen = h.seen_from(t.at);
                        match edge.get(&i) {
                            Some((same, handle)) if *same == seen => handle.clone(),
                            _ => {
                                let handle = self.fitted.paint(t.at, Some(h));
                                edge.insert(i, (seen, handle.clone()));
                                handle
                            }
                        }
                    }
                    _ => t.dim.clone(),
                };
                r.draw_image(
                    raster::Image::new(handle)
                        .filter_method(image::FilterMethod::Nearest)
                        .snap(true),
                    t.at.on_grid(self.fitted.scale) + offset,
                    bounds,
                );
            }
        });
        let (Some(s), Some(chosen)) = (hole, chosen) else {
            return;
        };
        let p = appearance::tokens(theme);
        let s = s.logical(self.fitted.scale);
        let (right, bottom) = (s.x + s.width, s.y + s.height);
        let label = Size::new(104., 26.);
        let x = (right - label.width).clamp(8., (bounds.width - label.width - 8.).max(8.));
        let y = if bottom + 8. + label.height <= bounds.height {
            bottom + 8.
        } else {
            (bottom - label.height - 8.).max(8.)
        };
        let label = Rectangle::new(Point::new(x, y), label) + offset;
        r.with_layer(bounds, |r| {
            r.fill_quad(
                Quad {
                    border: iced::Border::default().rounded(label.height / 2.),
                    bounds: label,
                    ..Quad::default()
                },
                p.surface,
            );
            r.fill_text(
                Text {
                    content: format!("{} × {}", chosen.width, chosen.height),
                    bounds: label.size(),
                    size: 13.into(),
                    line_height: LineHeight::default(),
                    font: appearance::MEDIUM,
                    align_x: iced::widget::text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Center,
                    shaping: Shaping::Basic,
                    wrapping: Wrapping::None,
                },
                label.center(),
                p.text,
                label,
            );
        });
    }
}

pub(super) fn view(picker: &Picker) -> Element<'_, Message> {
    let mut scene = if let Some(fitted) = &picker.fitted {
        stack![Element::new(Area {
            fitted,
            size: picker.doc.original_size(),
        })]
    } else {
        // The first frame, before the window knows its size.
        let veil = Color::from_rgba(0., 0., 0., 1. - DIM as f32 / 256.);
        stack![
            image(picker.handle.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill),
            container("")
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style::default().background(veil))
        ]
    };
    if !picker.dragging {
        scene = scene.push(
            container(
                container(
                    text("Drag to select an area  ·  Enter for the whole screen  ·  Esc to cancel")
                        .font(appearance::MEDIUM)
                        .size(14),
                )
                .padding([9, 18])
                .style(|t| {
                    let p = appearance::tokens(t);
                    let mut s = appearance::panel(p.surface, p.text, 19.);
                    s.border = s
                        .border
                        .color(appearance::mix(p.surface, p.text, 0.16))
                        .width(1);
                    s
                }),
            )
            .center_x(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(48),
        );
    }
    scene.width(Length::Fill).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    const VIEW: Size = Size::new(960., 540.);
    fn at(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }
    #[test]
    fn selection_maps_to_picture_pixels_in_any_direction() {
        let want = PixelRect {
            x: 200,
            y: 100,
            width: 400,
            height: 300,
        };
        for (a, b) in [
            (at(100., 50.), at(300., 200.)),
            (at(300., 200.), at(100., 50.)),
            (at(300., 50.), at(100., 200.)),
        ] {
            assert_eq!(pixels(a, b, VIEW, (1920, 1080)), Some(want));
        }
    }
    #[test]
    fn selection_stays_inside_a_picture_with_bars_and_ignores_clicks() {
        // Two displays side by side arrive as one wide picture, 960 x 270 here.
        let all = pixels(at(-20., 0.), at(2000., 540.), VIEW, (3840, 1080)).unwrap();
        assert_eq!((all.x, all.y, all.width, all.height), (0, 0, 3840, 1080));
        assert_eq!(
            pixels(at(9., 200.), at(11., 400.), VIEW, (3840, 1080)),
            None
        );
        assert_eq!(pixels(at(9., 5.), at(300., 90.), VIEW, (3840, 1080)), None);
    }
    #[test]
    fn tiles_cover_the_picture_once_at_any_scale() {
        let doc = Document::from_rgba(300, 200, vec![7; 300 * 200 * 4]).unwrap();
        for (view, scale) in [
            (Size::new(300., 200.), 1.),
            (Size::new(200., 133.5), 1.5),
            (Size::new(500., 200.), 1.25),
        ] {
            let f = Fitted::new(&doc, view, scale);
            let size = |e: Edges| (e.2 - e.0) * (e.3 - e.1);
            assert_eq!(
                f.tiles.iter().map(|t| size(t.at)).sum::<i32>(),
                size(f.area)
            );
            assert!(f.tiles.iter().all(|t| f.area.contains(t.at)));
            let all = PixelRect {
                x: 0,
                y: 0,
                width: 300,
                height: 200,
            };
            assert_eq!(f.project(all, (300, 200)), f.area);
        }
    }
    #[test]
    fn tiles_meet_without_a_gap_at_fractional_scales() {
        // The software renderer's own sum for the first pixel of a picture.
        let first = |at: f32, side: f32, pixels: i32| (at / (side / pixels as f32)) as i32;
        for scale in [1., 1.1, 1.25, 1.333_333_4, 1.5, 1.75, 2., 2.25, 3.] {
            for start in (0..7680).step_by(TILE).chain((7..2160).step_by(TILE)) {
                for side in [1, 24, TILE as i32] {
                    let at = Edges(start, start, start + side, start + side);
                    let r = at.on_grid(scale);
                    assert_eq!(first(r.x, r.width, side), start, "{scale} {side}");
                    assert_eq!(first(r.y, r.height, side), start, "{scale} {side}");
                }
            }
        }
    }
    #[test]
    fn a_side_that_did_not_move_looks_the_same_to_its_tiles() {
        let tile = Edges(64, 32, 96, 64);
        let seen = |right, bottom| Edges(10, 40, right, bottom).seen_from(tile);
        assert_eq!(seen(300, 200), seen(900, 700));
        assert_ne!(seen(80, 200), seen(81, 200));
    }
    #[test]
    fn cut_keeps_only_the_chosen_pixels() {
        let rgba: Vec<u8> = (0..16u8).flat_map(|n| [n, 0, 0, 255]).collect();
        let picker = Picker::new(Document::from_rgba(4, 4, rgba).unwrap());
        let r = PixelRect {
            x: 1,
            y: 2,
            width: 2,
            height: 2,
        };
        let cut = picker.cut(r).unwrap();
        assert_eq!(cut.original_size(), (2, 2));
        let reds: Vec<u8> = cut.original_rgba().chunks(4).map(|p| p[0]).collect();
        assert_eq!(reds, [9, 10, 13, 14]);
        assert!(picker.cut(PixelRect { x: 3, ..r }).is_err());
    }
}
