//! The Shell screenshot workspace: source-space canvas, selection frame and one dock.
//! Geometry follows quickshell/logic/screenshot-toolbar.mjs, not the standalone Qt bars.
use super::appearance::{HINT_DELAY, action_style, button_symbol, hint_style, mix};
use super::*;
use iced::mouse;
use iced::widget::column;
use iced::widget::{Row, mouse_area, opaque, pin};
#[derive(Clone, Copy, Debug)]
pub(super) enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}
impl Edge {
    fn across(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Dock {
    edge: Edge,
    t: f32,
}
impl Dock {
    pub fn near(r: iced::Rectangle, p: Point) -> Self {
        let ends = [
            (Edge::Top, (p.y - r.y).abs()),
            (Edge::Bottom, (p.y - r.y - r.height).abs()),
            (Edge::Left, (p.x - r.x).abs()),
            (Edge::Right, (p.x - r.x - r.width).abs()),
        ];
        let edge = ends
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0;
        let t = if edge.across() {
            (p.x - r.x) / r.width.max(1.)
        } else {
            (p.y - r.y) / r.height.max(1.)
        };
        Self {
            edge,
            t: t.clamp(0., 1.),
        }
    }
}
#[derive(Clone, Copy)]
struct Layout {
    r: iced::Rectangle,
    horizontal: bool,
    cell: f32,
    pad: f32,
    grip: f32,
    gap: f32,
    divide: f32,
    hint: tooltip::Position,
    scale: f32,
    full: bool,
    key_band: f32,
}
impl Layout {
    fn new(size: Size, active: iced::Rectangle, dock: Option<Dock>, scale: f32) -> Self {
        let room = |edge| match edge {
            Edge::Bottom => size.height - active.y - active.height,
            Edge::Top => active.y,
            Edge::Right => size.width - active.x - active.width,
            Edge::Left => active.x,
        };
        // Preserve the artwork: try the exterior bottom, then top. Layout density
        // depends on the selected rail's own axis, not the other screen dimension.
        let edge = if room(Edge::Bottom) >= 76. {
            Edge::Bottom
        } else if room(Edge::Top) >= 76. {
            Edge::Top
        } else {
            Edge::Bottom
        };
        let dock = dock.unwrap_or(Dock { edge, t: 0.5 });
        let hor = dock.edge.across();
        let span = if hor { size.width } else { size.height };
        // Metrics.controlSmall=28 and Metrics.exposedIcon=18 in Pentad Shell.
        // Narrow screens trim padding only; the symbol and target keep their size.
        let (cell, pad, grip, gap, divide) = if span >= 420. {
            (28., 8., 14., 2., 9.)
        } else if span >= 374. {
            (28., 6., 14., 2., 5.)
        } else if span >= 340. {
            (28., 5., 12., 1., 3.)
        } else {
            (28., 4., 10., 0., 1.)
        };
        let full = span >= 835.;
        let (actions, dividers) = if full { (22., 4.) } else { (10., 3.) };
        let length =
            2. * pad + actions * cell + grip + dividers * divide + (actions + dividers) * gap;
        let key_band = 14.;
        let thick = 2. * pad + cell + key_band;
        let (w, h) = if hor {
            (length, thick)
        } else {
            (thick, length)
        };
        let inside = room(dock.edge) < thick + 18.;
        let x = if hor {
            active.x + active.width * dock.t - w / 2.
        } else if matches!(dock.edge, Edge::Left) {
            if inside {
                active.x + 10.
            } else {
                active.x - 10. - w
            }
        } else if inside {
            active.x + active.width - w - 10.
        } else {
            active.x + active.width + 10.
        };
        let y = if !hor {
            active.y + active.height * dock.t - h / 2.
        } else if matches!(dock.edge, Edge::Top) {
            if inside {
                active.y + 10.
            } else {
                active.y - 10. - h
            }
        } else if inside {
            active.y + active.height - h - 10.
        } else {
            active.y + active.height + 10.
        };
        let r = iced::Rectangle {
            x: x.clamp(8., (size.width - w - 8.).max(8.)),
            y: y.clamp(8., (size.height - h - 8.).max(8.)),
            width: w,
            height: h,
        };
        let hint = if hor {
            if size.height - r.y - r.height >= 38. {
                tooltip::Position::Bottom
            } else {
                tooltip::Position::Top
            }
        } else if size.width - r.x - r.width >= 180. {
            tooltip::Position::Right
        } else {
            tooltip::Position::Left
        };
        Self {
            r,
            hint,
            scale,
            full,
            key_band,
            horizontal: hor,
            cell,
            pad,
            grip,
            gap,
            divide,
        }
    }
}
// A separate caption band keeps the exact Shell icon disc round and the
// 18-point artwork vertically aligned. The caption never enters the glyph slot.
fn with_caption<'a>(
    l: Layout,
    art: Element<'a, Message>,
    hint: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let band = hint.unwrap_or_else(|| {
        if l.horizontal {
            Space::new().height(l.key_band).into()
        } else {
            Space::new().width(l.key_band).into()
        }
    });
    if l.horizontal {
        column![art, band].align_x(Alignment::Center).into()
    } else {
        row![art, band].align_y(Alignment::Center).into()
    }
}
fn chip<'a>(
    i: Icon,
    label: &'static str,
    role: Role,
    msg: Option<Message>,
    l: Layout,
) -> Element<'a, Message> {
    let enabled = msg.is_some();
    let art = if matches!(role, Role::Working) {
        Icon::Pending
    } else {
        i
    };
    // The thin horizontal rule / three small dots have little ink. Give those
    // two compact marks 2 extra points; the rest use the literal Shell metric.
    let icon_size = if matches!(i, Icon::Line | Icon::More) {
        20
    } else {
        18
    };
    let slot = container(button_symbol(art, icon_size, l.scale))
        .center(24)
        .id(i.glyph_id());
    let b = button(container(slot).center(l.cell))
        .width(l.cell)
        .height(l.cell)
        .padding(0)
        .on_press_maybe(msg)
        .style(move |t, s| action_style(t, s, role, l.cell / 2.));
    let caption = i.letter().map(|key| {
        let (w, h) = if l.horizontal {
            (l.cell, l.key_band)
        } else {
            (l.key_band, l.cell)
        };
        container(text(key).font(appearance::MEDIUM).size(11).style(move |t| {
            let p = tokens(t);
            iced::widget::text::Style {
                color: Some(if !enabled {
                    p.faint
                } else if matches!(role, Role::Selected) {
                    p.text
                } else {
                    p.muted
                }),
            }
        }))
        .center_x(w)
        .center_y(h)
        .id(i.shortcut_id())
        .into()
    });
    let content = with_caption(l, b.into(), caption);
    let hint = i
        .shortcut_hint()
        .map_or_else(|| label.to_owned(), |key| format!("{label} · {key}"));
    tooltip(container(content).id(i.id()), text(hint).size(12), l.hint)
        .delay(HINT_DELAY)
        .gap(l.pad + 6.)
        .padding(7)
        .style(hint_style)
        .into()
}

fn divider(l: Layout) -> Element<'static, Message> {
    let (w, h) = if l.horizontal { (1., 16.) } else { (16., 1.) };
    let bg = container(Space::new().width(w).height(h)).style(|t| {
        let p = tokens(t);
        panel(mix(p.surface, p.text, 0.16), p.text, 0.)
    });
    let (w, h) = if l.horizontal {
        (l.divide, l.cell)
    } else {
        (l.cell, l.divide)
    };
    with_caption(l, container(bg).center_x(w).center_y(h).into(), None)
}
fn grip(l: Layout, held: bool, enabled: bool) -> Element<'static, Message> {
    let dot = || {
        container(Space::new().width(2.5).height(2.5)).style(move |t| {
            let p = tokens(t);
            panel(
                if held {
                    p.accent
                } else if enabled {
                    p.muted
                } else {
                    p.faint
                },
                p.text,
                2.,
            )
        })
    };
    let nums = if l.horizontal { (2, 3) } else { (3, 2) };
    let mut dots = Column::new().spacing(2.5);
    for _ in 0..nums.1 {
        let mut line = Row::new().spacing(2.5);
        for _ in 0..nums.0 {
            line = line.push(dot());
        }
        dots = dots.push(line);
    }
    let (w, h) = if l.horizontal {
        (l.grip, l.cell)
    } else {
        (l.cell, l.grip)
    };
    let area = container(dots)
        .center_x(w)
        .center_y(h)
        .id("capture-dock-grip");
    let art: Element<'_, Message> = if enabled || held {
        mouse_area(area)
            .on_press(Message::GrabDock)
            .on_release(Message::ReleaseDock)
            .interaction(if held {
                mouse::Interaction::Grabbing
            } else {
                mouse::Interaction::Grab
            })
            .into()
    } else {
        area.into()
    };
    with_caption(l, art, None)
}

fn dock(e: &Editor, l: Layout) -> Element<'_, Message> {
    let edit = e.editable() && !e.capture_menu;
    let available = e.busy.is_none() && e.pending.is_none() && !e.dragging_dock;
    let sel = |t| {
        if e.tool == t {
            Role::Selected
        } else {
            Role::Plain
        }
    };
    let doc = e.doc.as_ref().unwrap();
    let mut v = vec![grip(l, e.dragging_dock, edit)];
    if l.full {
        v.push(chip(
            Icon::Open,
            "Open PNG",
            if e.busy == Some(Busy::Opening) {
                Role::Working
            } else {
                Role::Plain
            },
            available.then_some(Message::Open),
            l,
        ));
        v.push(chip(
            Icon::Capture,
            "New screenshot",
            if e.capture_menu {
                Role::Selected
            } else {
                Role::Plain
            },
            available.then_some(Message::ToggleCapture),
            l,
        ));
        v.push(chip(
            Icon::More,
            "Image actions",
            if e.tools_open {
                Role::Selected
            } else {
                Role::Plain
            },
            edit.then_some(Message::ToggleTools),
            l,
        ));
        v.push(divider(l));
    }
    v.push(chip(
        Icon::Select,
        "Select / move",
        sel(Tool::Select),
        edit.then_some(Message::Select(Tool::Select)),
        l,
    ));
    v.push(chip(
        Icon::Crop,
        "Crop",
        sel(Tool::Crop),
        edit.then_some(Message::Select(Tool::Crop)),
        l,
    ));
    if l.full {
        v.push(divider(l));
        for t in layers::DRAW_TOOLS {
            let (i, label) = layers::descriptor(t);
            v.push(chip(
                i,
                label,
                sel(t),
                edit.then_some(Message::Select(t)),
                l,
            ));
        }
    } else {
        v.push(chip(
            Icon::Redact,
            "Redact",
            sel(Tool::Redact),
            edit.then_some(Message::Select(Tool::Redact)),
            l,
        ));
        v.push(chip(
            Icon::More,
            "Drawing tools and capture",
            if e.tools_open || !matches!(e.tool, Tool::Select | Tool::Crop | Tool::Redact) {
                Role::Selected
            } else {
                Role::Plain
            },
            edit.then_some(Message::ToggleTools),
            l,
        ));
    }
    v.push(divider(l));
    v.push(chip(
        Icon::Layers,
        "Layers",
        if e.layers_open && !e.tools_open {
            Role::Selected
        } else {
            Role::Plain
        },
        edit.then_some(Message::ToggleLayers),
        l,
    ));
    if !l.full {
        v.push(divider(l));
    }
    v.push(chip(
        Icon::Undo,
        "Undo",
        Role::Plain,
        (doc.can_undo() && edit).then_some(Message::Undo),
        l,
    ));
    v.push(chip(
        Icon::Redo,
        "Redo",
        Role::Plain,
        (doc.can_redo() && edit).then_some(Message::Redo),
        l,
    ));
    v.push(divider(l));
    v.push(chip(
        Icon::Save,
        "Save as PNG",
        if e.busy == Some(Busy::Saving) {
            Role::Working
        } else {
            Role::Plain
        },
        edit.then_some(Message::Save),
        l,
    ));
    v.push(chip(
        Icon::Copy,
        "Copy image",
        if e.busy == Some(Busy::Copying) {
            Role::Working
        } else {
            Role::Primary
        },
        edit.then_some(Message::Copy),
        l,
    ));
    v.push(chip(
        Icon::Close,
        "Close",
        Role::Plain,
        available.then_some(Message::Close),
        l,
    ));
    let strip: Element<'_, Message> = if l.horizontal {
        Row::with_children(v)
            .spacing(l.gap)
            .align_y(Alignment::Center)
            .into()
    } else {
        Column::with_children(v)
            .spacing(l.gap)
            .align_x(Alignment::Center)
            .into()
    };
    opaque(
        container(strip)
            .padding(l.pad)
            .width(l.r.width)
            .height(l.r.height)
            .id("capture-dock")
            .style(move |t| {
                let p = tokens(t);
                let mut s = panel(p.surface, p.text, l.r.width.min(l.r.height) / 2.);
                s.border = s.border.color(mix(p.surface, p.text, 0.16)).width(1);
                s
            }),
    )
    .into()
}
fn card_style(t: &Theme) -> container::Style {
    let p = tokens(t);
    let mut s = panel(p.surface, p.text, 14.);
    s.border = s.border.color(p.faint.scale_alpha(0.26)).width(1);
    s
}
pub(super) fn view(e: &Editor) -> Element<'_, Message> {
    let size = e.size;
    let style = |t: &Theme| {
        let p = tokens(t);
        panel(p.matte, p.text, 0.)
    };
    let mut scene = if let (Some(d), Some(h)) = (&e.doc, &e.handle) {
        let base = Element::new(surface::Raster {
            doc: d,
            handle: h,
            patch: e.patch.as_ref(),
            scale: e.preview_scale,
        });
        let marks = Canvas::new(Marks {
            doc: d,
            cache: &e.cache,
            epoch: e.epoch,
            tool: e.tool,
            selected_layer: e.selected_layer,
            style: e.active_style(),
            enabled: e.editable() && !e.capture_menu && !e.dragging_dock && !e.tools_open,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        let canvas = container(stack![base, marks])
            .width(Length::Fill)
            .height(Length::Fill)
            .id("capture-viewport")
            .style(style);
        let l = Layout::new(size, surface::selection(size, d), e.dock, e.preview_scale);
        let mut scene = stack![canvas, pin(dock(e, l)).position(l.r.position())];
        let active = surface::selection(size, d);
        let clamp = |x: f32, y: f32, w: f32, h: f32| {
            Point::new(
                x.clamp(8., (size.width - w - 8.).max(8.)),
                y.clamp(8., (size.height - h - 8.).max(8.)),
            )
        };
        let adjacent = |w: f32, h: f32| {
            let r = l.r;
            if l.horizontal {
                let x = r.center_x() - w / 2.;
                let y = if r.y >= h + 16. {
                    r.y - h - 8.
                } else {
                    r.y + r.height + 8.
                };
                clamp(x, y, w, h)
            } else {
                let x = if r.x >= w + 16. {
                    r.x - w - 8.
                } else {
                    r.x + r.width + 8.
                };
                clamp(x, r.center_y() - h / 2., w, h)
            }
        };
        if !e.capture_menu && e.pending.is_none() && e.edit_dialog.is_none() && e.busy.is_none() {
            if e.tools_open {
                let (w, h) = layers::tool_panel_size(e, l.full);
                scene = scene.push(pin(layers::tools_panel(e, l.full)).position(adjacent(w, h)));
            } else {
                if let Some((w, h)) = layers::inspector_size(e)
                    && let Some(view) = layers::inspector_panel(e)
                {
                    let p = adjacent(w, h);
                    scene = scene.push(pin(view).position(p));
                }
                if e.layers_open {
                    let (w, h) = layers::panel_size(e);
                    let x = if size.width - (active.x + active.width) >= w + 16. {
                        active.x + active.width + 8.
                    } else if active.x >= w + 16. || (!l.horizontal && l.r.x > size.width / 2.) {
                        (active.x - w - 8.).max(8.)
                    } else {
                        size.width - w - 8.
                    };
                    let mut p = clamp(x, active.y, w, h);
                    let bounds = iced::Rectangle::new(p, Size::new(w, h));
                    if bounds.intersects(&l.r) {
                        p = clamp(
                            x,
                            if l.r.y >= h + 16. {
                                l.r.y - h - 8.
                            } else {
                                l.r.y + l.r.height + 8.
                            },
                            w,
                            h,
                        );
                    }
                    scene = scene.push(pin(layers::layer_panel(e)).position(p));
                }
            }
        }
        scene
    } else {
        let title = if e.busy == Some(Busy::Opening) {
            "Opening image…"
        } else {
            "Pentad Capture"
        };
        let center = container(
            column![
                icon(Icon::Capture, 34, |t| tokens(t).muted),
                text(title).font(SEMIBOLD).size(22)
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .style(style);
        let strip = container(
            row![
                action(
                    Icon::Open,
                    "Open PNG…",
                    "Open an existing PNG",
                    true,
                    Role::Plain,
                    e.busy.is_none().then_some(Message::Open),
                    tooltip::Position::Top,
                    e.preview_scale
                ),
                action(
                    Icon::Capture,
                    "Screenshot…",
                    "Choose how to capture",
                    true,
                    Role::Selected,
                    e.busy.is_none().then_some(Message::ToggleCapture),
                    tooltip::Position::Top,
                    e.preview_scale
                )
            ]
            .spacing(2),
        )
        .padding(5)
        .style(card_style);
        stack![
            center,
            container(opaque(strip))
                .center_x(Length::Fill)
                .align_bottom(Length::Fill)
                .padding(10)
        ]
    };
    // Secondary surfaces exist only while requested. Nothing permanently competes with the image.
    if matches!(e.busy, Some(Busy::Saving | Busy::Copying)) || e.notice.is_some() {
        let s = e.notice.clone().unwrap_or_else(|| {
            if e.busy == Some(Busy::Saving) {
                "Saving PNG…".into()
            } else {
                "Copying image…".into()
            }
        });
        scene = scene.push(
            container(
                container(text(s).size(13))
                    .max_width((size.width - 22.).max(140.))
                    .padding([6, 12])
                    .style(card_style),
            )
            .center_x(Length::Fill)
            .padding(8),
        );
    }
    if e.pending.is_some() || e.capture_menu {
        let card = if e.pending.is_some() {
            e.confirmation()
        } else {
            e.capture_choices()
        };
        let w = (size.width - 24.).clamp(280., 450.);
        let overlay = container(opaque(
            container(card).width(w).padding(5).style(card_style),
        ))
        .center(Length::Fill);
        scene = scene.push(overlay);
    }
    if let Some(dialog) = layers::input_dialog(e) {
        scene = scene.push(container(dialog).center(Length::Fill));
    }
    if let Some(dialog) = services::view(e) {
        scene = scene.push(container(dialog).center(Length::Fill));
    }
    scene.width(Length::Fill).height(Length::Fill).into()
}
