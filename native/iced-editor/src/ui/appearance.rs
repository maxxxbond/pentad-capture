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
    pub on_accent: Color,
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
            on_accent: hex(0x101710),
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
            faint: hex(0x727a6e),
            matte: hex(0xe4e8de),
            accent: hex(0x3e4a37),
            on_accent: hex(0xffffff),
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
        }
    }
    fn glyph(self) -> svg::Handle {
        macro_rules! asset {
            ($file:literal) => {
                include_bytes!(concat!(
                    "../../../../src/pentad_capture/assets/icons/",
                    $file,
                    ".svg"
                ))
                .as_slice()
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
            Self::Open => asset!("open"),
            Self::Capture => asset!("screenshot"),
            Self::Crop => shell!("crop"),
            Self::Redact => shell!("format-color-fill"),
            Self::Undo => shell!("undo"),
            Self::Redo => shell!("redo"),
            Self::Copy => shell!("content-copy"),
            Self::Save => shell!("save"),
        })
    }
}
#[derive(Clone, Copy)]
pub(super) enum Role {
    Plain,
    Primary,
    Selected,
}
fn ink(p: Palette, role: Role, enabled: bool) -> Color {
    if !enabled {
        p.faint
    } else if matches!(role, Role::Primary) {
        p.on_accent
    } else {
        p.text
    }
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
) -> Element<'a, Message> {
    let enabled = msg.is_some();
    let mut label = row![icon(kind, 18, move |t| ink(tokens(t), role, enabled))]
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
        .style(move |t, s| {
            let p = tokens(t);
            let bg = match (role, s) {
                (Role::Selected, button::Status::Hovered | button::Status::Pressed) => {
                    p.selected_focus
                }
                (_, button::Status::Disabled) => Color::TRANSPARENT,
                (Role::Primary, button::Status::Hovered | button::Status::Pressed) => {
                    p.accent.scale_alpha(0.82)
                }
                (_, button::Status::Pressed) => p.focus,
                (_, button::Status::Hovered) => p.hover,
                (Role::Plain, _) => Color::TRANSPARENT,
                (Role::Primary, _) => p.accent,
                (Role::Selected, _) => p.selected,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: ink(p, role, enabled),
                border: Border::default().rounded(7),
                ..Default::default()
            }
        });
    tooltip(container(b).id(kind.id()), text(hint).size(12), pos)
        .style(|t| {
            let p = tokens(t);
            panel(p.overlay, p.text, 6.)
        })
        .padding(7)
        .gap(5)
        .delay(Duration::from_millis(700))
        .into()
}
