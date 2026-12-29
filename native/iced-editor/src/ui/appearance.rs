//! Pentad Shell screenshot-editor glyphs and Geist typography with light/dark desktop tokens.
use super::Message;
use iced::widget::{button, container, row, svg, text, tooltip};
use iced::{Alignment, Border, Color, Element, Font, Theme, font};
use std::time::Duration;

pub(super) const GEIST: &[u8] =
    include_bytes!("../../../../src/pentad_capture/assets/fonts/Geist-Variable.ttf");
pub(super) const FAMILY: Font = Font::with_name("Geist");
pub(super) const MEDIUM: Font = Font {
    weight: font::Weight::Medium,
    ..FAMILY
};
pub(super) const SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..FAMILY
};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub surface: Color,
    pub raised: Color,
    pub overlay: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub matte: Color,
    pub accent: Color,
    pub hover: Color,
    pub focus: Color,
    pub selected: Color,
    pub selected_focus: Color,
}
const fn hex(v: u32) -> Color {
    Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub(super) fn tokens(t: &Theme) -> Palette {
    if t.extended_palette().is_dark {
        Palette {
            surface: hex(0x0d0f0d),
            raised: hex(0x191d18),
            overlay: hex(0x242a22),
            text: hex(0xf2f4f1),
            muted: hex(0xb1b9ad),
            faint: hex(0x727b6f),
            matte: hex(0x141914),
            accent: hex(0x869677),
            hover: hex(0x2d362b),
            focus: hex(0x3a4736),
            selected: hex(0x3c5037),
            selected_focus: hex(0x486343),
        }
    } else {
        Palette {
            surface: hex(0xf9faf7),
            raised: hex(0xeef0ea),
            overlay: hex(0xe2e6dd),
            text: hex(0x161a15),
            muted: hex(0x555e51),
            faint: mix(hex(0xf9faf7), hex(0x161a15), 0.35),
            matte: hex(0xe4e8de),
            accent: hex(0x3e4a37),
            hover: hex(0xd7ded2),
            focus: hex(0xcedbc8),
            selected: hex(0xd4e1cd),
            selected_focus: hex(0xbdd2b6),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Select,
    Close,
    Open,
    Capture,
    Crop,
    Redact,
    Undo,
    Redo,
    Copy,
    Save,
    Pending,
    Brush,
    Highlight,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
    Step,
    Blur,
    Spotlight,
    Layers,
    More,
    Visible,
    Hidden,
    Lock,
    Unlock,
    Rename,
    Up,
    Down,
    Delete,
    Dash,
    Caps,
    Pin,
    Ocr,
    Qr,
}
impl Icon {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Select => "capture-action-select",
            Self::Close => "capture-action-close",
            Self::Open => "capture-action-open",
            Self::Capture => "capture-action-capture",
            Self::Crop => "capture-action-crop",
            Self::Redact => "capture-action-redact",
            Self::Undo => "capture-action-undo",
            Self::Redo => "capture-action-redo",
            Self::Copy => "capture-action-copy",
            Self::Save => "capture-action-save",
            Self::Pending => "capture-action-pending",
            Self::Brush => "capture-action-brush",
            Self::Highlight => "capture-action-highlight",
            Self::Line => "capture-action-line",
            Self::Arrow => "capture-action-arrow",
            Self::Rectangle => "capture-action-rectangle",
            Self::Ellipse => "capture-action-ellipse",
            Self::Text => "capture-action-text",
            Self::Step => "capture-action-step",
            Self::Blur => "capture-action-blur",
            Self::Spotlight => "capture-action-spotlight",
            Self::Layers => "capture-action-layers",
            Self::More => "capture-action-more",
            Self::Visible => "capture-action-visible",
            Self::Hidden => "capture-action-hidden",
            Self::Lock => "capture-action-lock",
            Self::Unlock => "capture-action-unlock",
            Self::Rename => "capture-action-rename",
            Self::Up => "capture-action-up",
            Self::Down => "capture-action-down",
            Self::Delete => "capture-action-delete",
            Self::Dash => "capture-action-dash",
            Self::Caps => "capture-action-caps",
            Self::Pin => "capture-action-pin",
            Self::Ocr => "capture-action-ocr",
            Self::Qr => "capture-action-qr",
        }
    }
    pub(super) fn tool(self) -> Option<super::Tool> {
        use super::Tool;
        Some(match self {
            Self::Select => Tool::Select,
            Self::Crop => Tool::Crop,
            Self::Redact => Tool::Redact,
            Self::Brush => Tool::Brush,
            Self::Highlight => Tool::Highlight,
            Self::Line => Tool::Line,
            Self::Arrow => Tool::Arrow,
            Self::Rectangle => Tool::Rectangle,
            Self::Ellipse => Tool::Ellipse,
            Self::Text => Tool::Text,
            Self::Step => Tool::Step,
            Self::Blur => Tool::Blur,
            Self::Spotlight => Tool::Spotlight,
            _ => return None,
        })
    }
    pub(super) fn letter(self) -> Option<&'static str> {
        if let Some(t) = self.tool() {
            return Some(t.shortcut());
        }
        match self {
            Self::Layers => Some("K"),
            Self::More => Some("M"),
            _ => None,
        }
    }
    pub(super) fn shortcut_hint(self) -> Option<&'static str> {
        self.letter().or(match self {
            Self::Open => Some("Ctrl+O"),
            Self::Undo => Some("Ctrl+Z"),
            Self::Redo => Some("Ctrl+Shift+Z"),
            Self::Copy => Some("Ctrl+C"),
            Self::Save => Some("Ctrl+S"),
            Self::Delete => Some("Delete"),
            _ => None,
        })
    }
    fn suffix(self) -> &'static str {
        self.id().strip_prefix("capture-action-").unwrap()
    }
    pub(super) fn glyph_id(self) -> String {
        format!("capture-glyph-{}", self.suffix())
    }
    pub(super) fn shortcut_id(self) -> String {
        format!("capture-shortcut-{}", self.suffix())
    }
    // Offsets are measured from the ink centroid of the exact 20-point Shell
    // asset. Normalize to the target size; never rewrite or reshape the SVG path.
    fn optical(self) -> (f32, f32) {
        match self {
            Self::Select => (-0.0393, 0.0393),
            Self::Open => (0.0121, -0.0408),
            Self::Capture => (-0.043, -0.043),
            Self::Crop => (0.0023, -0.0023),
            Self::Redact => (0.0227, -0.1502),
            Self::Undo => (-0.0048, -0.0551),
            Self::Redo => (0.0047, -0.0549),
            Self::Copy => (-0.0238, 0.024),
            Self::Save => (0.0012, -0.015),
            Self::Brush | Self::Rename => (0.0146, -0.0146),
            Self::Highlight => (-0.0293, -0.0191),
            Self::Arrow => (-0.0584, 0.0584),
            Self::Text => (0.0039, 0.0456),
            Self::Step => (0.0016, -0.0025),
            Self::Layers => (0., 0.0524),
            Self::Hidden => (0.0052, -0.0064),
            Self::Lock => (0., -0.0604),
            Self::Unlock => (-0.0037, -0.0662),
            Self::Delete => (0., -0.0047),
            Self::Pin => (0., 0.0356),
            Self::Ocr => (0.008, -0.0072),
            Self::Qr => (0.004, 0.0078),
            Self::Up => (0., 0.0095),
            Self::Down => (0., -0.0095),
            _ => (0., 0.),
        }
    }
    fn rotation(self) -> iced::Radians {
        iced::Radians(match self {
            Self::Up => -std::f32::consts::FRAC_PI_2,
            Self::Down => std::f32::consts::FRAC_PI_2,
            _ => 0.,
        })
    }
    pub(super) fn glyph(self) -> svg::Handle {
        macro_rules! asset {
            ($file:literal) => {
                include_bytes!(concat!("../../assets/editor/", $file, ".svg")).as_slice()
            };
        }
        macro_rules! shell {
            ($file:literal) => {
                include_bytes!(concat!("../../assets/shell/", $file, "-symbolic.svg")).as_slice()
            };
        }
        svg::Handle::from_memory(match self {
            Self::Select => shell!("near-me"),
            Self::Close => shell!("close"),
            Self::Open => shell!("folder-open"),
            Self::Capture => shell!("screenshot-region"),
            Self::Crop => shell!("crop"),
            Self::Redact => shell!("format-color-fill"),
            Self::Undo => shell!("undo"),
            Self::Redo => shell!("redo"),
            Self::Copy => shell!("content-copy"),
            Self::Save => shell!("save"),
            Self::Pending => asset!("pending"),
            Self::Brush => shell!("edit"),
            Self::Highlight => shell!("ink-highlighter"),
            Self::Line => shell!("horizontal-rule"),
            Self::Arrow => shell!("north-east"),
            Self::Rectangle => shell!("rectangle"),
            Self::Ellipse => shell!("circle"),
            Self::Text => shell!("text-fields"),
            Self::Step => shell!("counter-1"),
            Self::Blur => shell!("blur-on"),
            Self::Spotlight => shell!("flare"),
            Self::Layers => shell!("layers"),
            Self::More => shell!("more-horiz"),
            Self::Visible => shell!("visibility"),
            Self::Hidden => shell!("visibility-off"),
            Self::Lock => shell!("lock"),
            Self::Unlock => shell!("lock-open"),
            Self::Rename => shell!("edit"),
            Self::Up => shell!("chevron-right"),
            Self::Down => shell!("chevron-right"),
            Self::Delete => shell!("delete"),
            Self::Dash => asset!("dash"),
            Self::Caps => asset!("caps"),
            Self::Pin => shell!("keep"),
            Self::Ocr => shell!("ocr"),
            Self::Qr => shell!("qr-code-2"),
        })
    }
}
#[derive(Clone, Copy)]
pub(super) enum Role {
    Plain,
    Primary,
    Selected,
    Working,
}
// Paint and inherited ink are chosen together; a button owns its complete hit
// area's rest/hover/pressed/disabled state, not just the pixels of the SVG.
pub(super) fn mix(from: Color, towards: Color, alpha: f32) -> Color {
    Color::from_rgb(
        from.r * (1. - alpha) + towards.r * alpha,
        from.g * (1. - alpha) + towards.g * alpha,
        from.b * (1. - alpha) + towards.b * alpha,
    )
}
pub(super) const HINT_DELAY: Duration = Duration::from_millis(700);
pub(super) fn hint_style(t: &Theme) -> container::Style {
    let p = tokens(t);
    panel(
        if t.extended_palette().is_dark {
            p.overlay
        } else {
            hex(0x1c211b)
        },
        hex(0xf2f4f1),
        6.,
    )
}
pub(super) fn action_style(
    t: &Theme,
    state: button::Status,
    role: Role,
    radius: f32,
) -> button::Style {
    use button::Status::*;
    let p = tokens(t);
    let (paint, ink) = match (state, role) {
        (_, Role::Working) => (mix(p.raised, p.accent, 0.16), p.text),
        (Disabled, _) => (Color::TRANSPARENT, p.faint),
        (_, Role::Primary | Role::Selected) => {
            let primary = matches!(role, Role::Primary);
            let tint = match state {
                Pressed => 0.18,
                Hovered => {
                    if primary {
                        0.28
                    } else {
                        0.18
                    }
                }
                _ => {
                    if primary {
                        0.20
                    } else {
                        0.10
                    }
                }
            };
            let base = if state == Pressed {
                p.overlay
            } else {
                p.raised
            };
            let ink = if t.extended_palette().is_dark {
                mix(p.accent, p.text, if primary { 0.24 } else { 0.50 })
            } else if primary {
                p.accent
            } else {
                // The selected pressed state must clear the Shell Lc 60 floor.
                mix(p.accent, p.text, 0.04)
            };
            (mix(base, p.accent, tint), ink)
        }
        (Pressed, Role::Plain) => (mix(p.overlay, p.accent, 0.18), p.text),
        (Hovered, Role::Plain) => (p.overlay, p.text),
        (Active, Role::Plain) => (Color::TRANSPARENT, p.muted),
    };
    button::Style {
        background: Some(paint.into()),
        text_color: ink,
        border: Border::default().rounded(radius),
        ..Default::default()
    }
}
// Unlike iced::widget::Svg's hover status, a symbolic button's inherited ink
// follows the ENTIRE 28/32-point button (including its padding).
struct Symbol {
    handle: svg::Handle,
    size: f32,
    scale: f32,
    optical: (f32, f32),
    rotation: iced::Radians,
}
impl iced::advanced::Widget<Message, Theme, iced::Renderer> for Symbol {
    fn size(&self) -> iced::Size<iced::Length> {
        iced::Size::new(self.size.into(), self.size.into())
    }
    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::atomic(limits, self.size, self.size)
    }
    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        use iced::advanced::svg::{Renderer as _, Svg};
        let mut b = layout.bounds();
        b.x += self.optical.0 * b.width;
        b.y += self.optical.1 * b.height;
        if self.scale.is_finite() && self.scale > 0. {
            // tiny-skia truncates the physical SVG raster dimensions and origin.
            // A fractional dock position thus biases *every* glyph up/left.
            // Snap the actual draw (not the hit target) to the nearest physical
            // pixel about its center, with a tiny guard against f32 truncation.
            let scale = self.scale;
            let px = (b.width * scale).round().max(1.);
            let py = (b.height * scale).round().max(1.);
            let cx = (b.x + b.width / 2.) * scale;
            let cy = (b.y + b.height / 2.) * scale;
            b.x = ((cx - px / 2.).round() + 0.001) / scale;
            b.y = ((cy - py / 2.).round() + 0.001) / scale;
            b.width = (px + 0.001) / scale;
            b.height = (py + 0.001) / scale;
        }
        if let Some(clip) = b.intersection(viewport) {
            renderer.draw_svg(
                Svg::new(self.handle.clone())
                    .color(style.text_color)
                    .rotation(self.rotation),
                b,
                clip,
            );
        }
    }
}
pub(super) fn button_symbol<'a>(kind: Icon, size: u16, scale: f32) -> Element<'a, Message> {
    Element::new(Symbol {
        handle: kind.glyph(),
        size: f32::from(size),
        scale,
        optical: kind.optical(),
        rotation: kind.rotation(),
    })
}

pub(super) fn panel(bg: Color, fg: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(bg.into()),
        text_color: Some(fg),
        border: Border::default().rounded(radius),
        ..Default::default()
    }
}
pub(super) fn muted(t: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(t).muted),
    }
}
pub(super) fn icon<'a>(
    kind: Icon,
    size: u16,
    color: impl Fn(&Theme) -> Color + 'a,
) -> Element<'a, Message> {
    svg(kind.glyph())
        .width(f32::from(size))
        .height(f32::from(size))
        .style(move |t, _| svg::Style {
            color: Some(color(t)),
        })
        .into()
}
pub(super) fn action<'a>(
    kind: Icon,
    name: &'static str,
    hint: &'static str,
    show_label: bool,
    role: Role,
    msg: Option<Message>,
    pos: tooltip::Position,
    scale: f32,
) -> Element<'a, Message> {
    let mut label = row![button_symbol(kind, 20, scale)]
        .spacing(7)
        .align_y(Alignment::Center);
    if show_label {
        label = label.push(
            text(name)
                .font(if matches!(role, Role::Primary) {
                    SEMIBOLD
                } else {
                    MEDIUM
                })
                .size(14),
        );
    }
    let b = button(container(label).center_y(22))
        .padding([6, if show_label { 10 } else { 8 }])
        .on_press_maybe(msg)
        .style(move |t, s| action_style(t, s, role, 8.));
    tooltip(container(b).id(kind.id()), text(hint).size(12), pos)
        .style(hint_style)
        .padding(7)
        .gap(6)
        .delay(HINT_DELAY)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    // Same APCA-W3 lightness response as Pentad Shell's design-token checks.
    fn lc(ink: Color, fill: Color) -> f32 {
        fn luminance(c: Color) -> f32 {
            let y =
                c.r.powf(2.4) * 0.2126729 + c.g.powf(2.4) * 0.7151522 + c.b.powf(2.4) * 0.072175;
            if y < 0.022 {
                y + (0.022 - y).powf(1.414)
            } else {
                y
            }
        }
        let (ink, fill) = (luminance(ink), luminance(fill));
        if (ink - fill).abs() < 0.0005 {
            return 0.;
        }
        if fill > ink {
            let value = (fill.powf(0.56) - ink.powf(0.57)) * 1.14;
            if value < 0.1 {
                0.
            } else {
                (value - 0.027) * 100.
            }
        } else {
            let value = (fill.powf(0.65) - ink.powf(0.62)) * 1.14;
            if value > -0.1 {
                0.
            } else {
                (value + 0.027).abs() * 100.
            }
        }
    }
    fn surface(theme: &Theme, style: &button::Style) -> Color {
        match style.background {
            Some(iced::Background::Color(c)) => mix(tokens(theme).surface, c, c.a),
            _ => panic!("a rail action must have a predictable solid surface"),
        }
    }
    #[test]
    fn action_inks_meet_shell_contrast_roles_and_primary_is_not_a_toggle() {
        use button::Status::*;
        for t in [Theme::Dark, Theme::Light] {
            let disabled = action_style(&t, Disabled, Role::Plain, 16.);
            let idle = action_style(&t, Active, Role::Plain, 16.);
            let dim = lc(disabled.text_color, surface(&t, &disabled));
            let normal = lc(idle.text_color, surface(&t, &idle));
            assert!(
                dim >= 30. && normal >= dim + 15.,
                "disabled {dim}, idle {normal}"
            );
            for status in [Active, Hovered, Pressed] {
                for (role, level) in [
                    (Role::Plain, 45.),
                    (Role::Selected, 60.),
                    (Role::Primary, 45.),
                ] {
                    let style = action_style(&t, status, role, 16.);
                    assert!(lc(style.text_color, surface(&t, &style)) >= level);
                }
            }
            let copy = action_style(&t, Active, Role::Primary, 16.);
            let selected = action_style(&t, Active, Role::Selected, 16.);
            assert_ne!(copy.background, selected.background);
            let busy = action_style(&t, Disabled, Role::Working, 16.);
            assert!(lc(busy.text_color, surface(&t, &busy)) >= 60.);
            assert_ne!(busy.background, disabled.background);
        }
    }
}
