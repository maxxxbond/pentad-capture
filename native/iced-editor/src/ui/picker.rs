//! Area selection over a still picture of the desktop.
//!
//! GNOME and Plasma do not let an app draw over the live desktop, so the desktop
//! takes one picture and the area is chosen on it, full screen.
use super::{
    Canvas, Document, Element, Length, Message, PixelRect, Point, Size, appearance, canvas, image,
};
use iced::widget::{container, stack, text};
use iced::{Color, Rectangle, Renderer, Theme, mouse};

const LEAST: f32 = 4.;
const SHADE: Color = Color::from_rgba(0., 0., 0., 0.46);
const TINT: Color = Color::from_rgba(0., 0., 0., 0.24);

pub(super) struct Picker {
    pub doc: Document,
    handle: image::Handle,
    pub dragging: bool,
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
            dragging: false,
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

struct Area {
    size: (u32, u32),
}
#[derive(Default)]
struct Drag {
    from: Option<Point>,
    to: Point,
}
impl canvas::Program<Message> for Area {
    type State = Drag;
    fn update(
        &self,
        state: &mut Drag,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let iced::Event::Mouse(event) = event else {
            return None;
        };
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let p = cursor.position_in(bounds)?;
                *state = Drag {
                    from: Some(p),
                    to: p,
                };
                Some(canvas::Action::publish(Message::PickerDrag(true)).and_capture())
            }
            mouse::Event::CursorMoved { .. } if state.from.is_some() => {
                state.to = cursor.position_from(bounds.position())?;
                Some(canvas::Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let from = state.from.take()?;
                let to = cursor.position_from(bounds.position()).unwrap_or(state.to);
                let message = pixels(from, to, bounds.size(), self.size)
                    .map_or(Message::PickerDrag(false), Message::Picked);
                Some(canvas::Action::publish(message).and_capture())
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                Some(canvas::Action::publish(Message::PickerCancel).and_capture())
            }
            _ => None,
        }
    }
    fn draw(
        &self,
        state: &Drag,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let Some(from) = state.from else {
            f.fill_rectangle(Point::ORIGIN, bounds.size(), TINT);
            return vec![f.into_geometry()];
        };
        let screen = placed(bounds.size(), self.size);
        let s = between(inside(from, screen), inside(state.to, screen));
        let (right, bottom) = (s.x + s.width, s.y + s.height);
        for (x, y, w, h) in [
            (0., 0., w, s.y),
            (0., bottom, w, h - bottom),
            (0., s.y, s.x, s.height),
            (right, s.y, w - right, s.height),
        ] {
            if w > 0. && h > 0. {
                f.fill_rectangle(Point::new(x, y), Size::new(w, h), SHADE);
            }
        }
        f.stroke(
            &canvas::Path::rectangle(
                Point::new(s.x - 0.5, s.y - 0.5),
                Size::new(s.width + 1., s.height + 1.),
            ),
            canvas::Stroke::default()
                .with_color(Color::WHITE)
                .with_width(1.),
        );
        if let Some(r) = pixels(from, state.to, bounds.size(), self.size) {
            let p = appearance::tokens(theme);
            let label = Size::new(104., 26.);
            let x = (right - label.width).clamp(8., (w - label.width - 8.).max(8.));
            let y = if bottom + 8. + label.height <= h {
                bottom + 8.
            } else {
                (bottom - label.height - 8.).max(8.)
            };
            f.fill(
                &canvas::Path::rounded_rectangle(
                    Point::new(x, y),
                    label,
                    (label.height / 2.).into(),
                ),
                p.surface,
            );
            f.fill_text(canvas::Text {
                content: format!("{} × {}", r.width, r.height),
                position: Point::new(x + label.width / 2., y + label.height / 2.),
                color: p.text,
                size: 13.into(),
                font: appearance::MEDIUM,
                align_x: iced::widget::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }
        vec![f.into_geometry()]
    }
    fn mouse_interaction(&self, _: &Drag, _: Rectangle, _: mouse::Cursor) -> mouse::Interaction {
        mouse::Interaction::Crosshair
    }
}

pub(super) fn view(picker: &Picker) -> Element<'_, Message> {
    let picture = image(picker.handle.clone())
        .content_fit(iced::ContentFit::Contain)
        .width(Length::Fill)
        .height(Length::Fill);
    let area = Canvas::new(Area {
        size: picker.doc.original_size(),
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let mut scene = stack![picture, area];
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
    container(scene)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style::default().background(Color::BLACK))
        .into()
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
