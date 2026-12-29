//! Shell-style annotation layer list and contextual tool properties.
use super::appearance::{HINT_DELAY, action_style, button_symbol, hint_style, mix};
use super::*;
use iced::Color;
use iced::widget::{Row, column, opaque, scrollable, text_input};

pub(super) fn descriptor(t: Tool) -> (Icon, &'static str) {
    match t {
        Tool::Select => (Icon::Select, "Select"),
        Tool::Crop => (Icon::Crop, "Crop"),
        Tool::Brush => (Icon::Brush, "Brush"),
        Tool::Highlight => (Icon::Highlight, "Highlight"),
        Tool::Line => (Icon::Line, "Line"),
        Tool::Arrow => (Icon::Arrow, "Arrow"),
        Tool::Rectangle => (Icon::Rectangle, "Rectangle"),
        Tool::Ellipse => (Icon::Ellipse, "Ellipse"),
        Tool::Text => (Icon::Text, "Text"),
        Tool::Step => (Icon::Step, "Numbered step"),
        Tool::Redact => (Icon::Redact, "Redact"),
        Tool::Blur => (Icon::Blur, "Blur / pixelate"),
        Tool::Spotlight => (Icon::Spotlight, "Focus area"),
    }
}
pub(super) const DRAW_TOOLS: [Tool; 11] = [
    Tool::Brush,
    Tool::Highlight,
    Tool::Line,
    Tool::Arrow,
    Tool::Rectangle,
    Tool::Ellipse,
    Tool::Text,
    Tool::Step,
    Tool::Redact,
    Tool::Blur,
    Tool::Spotlight,
];
fn kind_tool(kind: AnnotationKind) -> Tool {
    use AnnotationKind::*;
    match kind {
        Brush => Tool::Brush,
        Highlight => Tool::Highlight,
        Line => Tool::Line,
        Arrow => Tool::Arrow,
        Rectangle => Tool::Rectangle,
        Ellipse => Tool::Ellipse,
        Text => Tool::Text,
        Step => Tool::Step,
        Redact => Tool::Redact,
        Blur => Tool::Blur,
        Spotlight => Tool::Spotlight,
    }
}
pub(super) fn card(t: &Theme) -> container::Style {
    let p = tokens(t);
    let mut s = panel(p.surface, p.text, 14.);
    s.border = s.border.color(mix(p.surface, p.text, 0.12)).width(1);
    s
}
fn scroll_style(t: &Theme, status: scrollable::Status) -> scrollable::Style {
    let p = tokens(t);
    let mut s = scrollable::default(t, status);
    s.vertical_rail.background = None;
    s.vertical_rail.scroller.background = mix(p.surface, p.text, 0.28).into();
    s.vertical_rail.scroller.border = Border::default().rounded(2.);
    s
}
fn gutter() -> scrollable::Direction {
    // Embedded scrollbar reserves layout space; it can never cover the eye or lock.
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(5)
            .scroller_width(4)
            .spacing(4),
    )
}
fn small<'a>(
    i: Icon,
    hint: &'static str,
    id: String,
    role: Role,
    m: Option<Message>,
    scale: f32,
) -> Element<'a, Message> {
    let b = button(container(button_symbol(i, 18, scale)).center(28))
        .padding(0)
        .width(28)
        .height(28)
        .on_press_maybe(m)
        .style(move |t, s| action_style(t, s, role, 14.));
    tooltip(
        container(b).id(id),
        text(hint).size(12),
        tooltip::Position::Top,
    )
    .padding(7)
    .gap(7)
    .delay(HINT_DELAY)
    .style(hint_style)
    .into()
}
fn word<'a>(
    label: impl Into<String>,
    id: impl Into<String>,
    role: Role,
    message: Option<Message>,
) -> Element<'a, Message> {
    let label = label.into();
    container(
        button(container(text(label).size(12).font(appearance::MEDIUM)).center_y(22))
            .on_press_maybe(message)
            .padding([3, 8])
            .style(move |t, s| action_style(t, s, role, 14.)),
    )
    .id(id.into())
    .into()
}
fn title<'a>(
    icon: Icon,
    label: &'static str,
    close: Element<'a, Message>,
    scale: f32,
) -> Element<'a, Message> {
    row![
        button_symbol(icon, 20, scale),
        text(label).font(SEMIBOLD).size(14),
        Space::new().width(Length::Fill),
        close
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}
// A layer's name is both a selectable row and a real drag target. A drag
// commits one stacking-index change on release; no intermediate history writes.
// The eye/lock controls are independent sibling buttons and never start a drag.
#[derive(Default)]
struct LayerGesture {
    origin: Option<Point>,
    delta: f32,
    click: Option<(Point, std::time::Instant)>,
    owner: LayerId,
}
struct LayerPick<'a> {
    content: Element<'a, Message>,
    id: LayerId,
    index: usize,
    count: usize,
    enabled: bool,
    locked: bool,
    selected: bool,
}
impl LayerPick<'_> {
    fn target(&self, delta: f32) -> usize {
        (self.index as isize - (delta / 34.).round() as isize)
            .clamp(0, self.count.saturating_sub(1) as isize) as usize
    }
}
impl iced::advanced::Widget<Message, Theme, iced::Renderer> for LayerPick<'_> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<LayerGesture>()
    }
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(LayerGesture {
            owner: self.id,
            ..LayerGesture::default()
        })
    }
    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }
    fn diff(&self, t: &mut iced::advanced::widget::Tree) {
        let state = t.state.downcast_mut::<LayerGesture>();
        if state.owner != self.id {
            *state = LayerGesture {
                owner: self.id,
                ..LayerGesture::default()
            };
        }
        t.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        r: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], r, limits)
    }
    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) {
        use iced::mouse::{self, Button};
        let s = tree.state.downcast_mut::<LayerGesture>();
        if !self.enabled {
            s.origin = None;
            return;
        }
        let b = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left))
                if cursor
                    .position()
                    .is_some_and(|p| b.contains(p) && viewport.contains(p)) =>
            {
                s.origin = cursor.position();
                s.delta = 0.;
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if s.origin.is_some() => {
                if let Some(p) = cursor.position() {
                    s.delta = p.y - s.origin.unwrap().y;
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) if s.origin.is_some() => {
                let origin = s.origin.take().unwrap();
                let p = cursor.position().unwrap_or(origin);
                let delta = p.y - origin.y;
                let dst = self.target(delta);
                if !self.locked && delta.abs() > 8. {
                    s.click = None;
                    if dst != self.index {
                        shell.publish(Message::LayerReorder(self.id, dst));
                    }
                } else if b.contains(p) && viewport.contains(p) {
                    let double = self.selected
                        && !self.locked
                        && s.click.is_some_and(|(old, time)| {
                            old.distance(p) < 6. && time.elapsed().as_millis() <= 300
                        });
                    s.click = if double {
                        None
                    } else {
                        Some((p, std::time::Instant::now()))
                    };
                    shell.publish(if double {
                        Message::LayerRename(self.id)
                    } else {
                        Message::ChooseLayer(self.id)
                    });
                }
                s.delta = 0.;
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Window(
                window::Event::Unfocused | window::Event::Resized(_) | window::Event::Rescaled(_),
            )
            | Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                if s.origin.take().is_some() {
                    s.delta = 0.;
                    shell.request_redraw();
                }
            }
            _ => (),
        }
    }
    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        r: &mut iced::Renderer,
        t: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        use iced::advanced::{Renderer as _, renderer::Quad};
        use iced::widget::button::Status;
        let s = tree.state.downcast_ref::<LayerGesture>();
        let b = layout.bounds();
        let status = if !self.enabled {
            Status::Disabled
        } else if s.origin.is_some() {
            Status::Pressed
        } else if cursor
            .position()
            .is_some_and(|p| b.contains(p) && viewport.contains(p))
        {
            Status::Hovered
        } else {
            Status::Active
        };
        let role = if self.selected {
            Role::Selected
        } else {
            Role::Plain
        };
        let style = action_style(t, status, role, 16.);
        r.fill_quad(
            Quad {
                bounds: b,
                border: style.border,
                ..Default::default()
            },
            style.background.unwrap_or(Color::TRANSPARENT.into()),
        );
        self.content.as_widget().draw(
            &tree.children[0],
            r,
            t,
            &iced::advanced::renderer::Style {
                text_color: style.text_color,
            },
            layout,
            cursor,
            viewport,
        );
        if !self.locked && s.origin.is_some() {
            let dst = self.target(s.delta);
            if dst != self.index {
                let y = b.y
                    + (self.index as f32 - dst as f32) * 34.
                    + if s.delta > 0. { 32. } else { 0. };
                if let Some(line) = (iced::Rectangle {
                    x: b.x + 4.,
                    y,
                    width: b.width - 8.,
                    height: 2.,
                })
                .intersection(viewport)
                {
                    r.fill_quad(
                        Quad {
                            bounds: line,
                            border: Border::default().rounded(1.),
                            ..Default::default()
                        },
                        tokens(t).accent,
                    );
                }
            }
        }
    }
    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        _: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        use iced::mouse::Interaction;
        if !self.enabled {
            return Interaction::None;
        }
        if !self.locked && tree.state.downcast_ref::<LayerGesture>().origin.is_some() {
            return Interaction::Grabbing;
        }
        if cursor
            .position()
            .is_some_and(|p| layout.bounds().contains(p) && viewport.contains(p))
        {
            if self.locked {
                Interaction::Pointer
            } else {
                Interaction::Grab
            }
        } else {
            Interaction::None
        }
    }
}
pub(super) fn panel_size(e: &Editor) -> (f32, f32) {
    let n = e.doc.as_ref().map_or(0, |d| d.layers().len());
    let footer = if e.selected_layer.is_some() { 40. } else { 0. };
    let width = if e.size.width < 540. {
        (e.size.width - 20.).min(280.)
    } else {
        244.
    };
    let list = (n.max(1).min(9) as f32 * 34.).min((e.size.height - 165. - footer).max(34.));
    (width, 12. + 32. + list + footer)
}
pub(super) fn layer_panel(e: &Editor) -> Element<'_, Message> {
    let (width, height) = panel_size(e);
    let scale = e.preview_scale;
    let editable = e.editable();
    let d = e.doc.as_ref().expect("layer panel requires document");
    let close = small(
        Icon::Close,
        "Close layers",
        "capture-layers-close".into(),
        Role::Plain,
        editable.then_some(Message::ToggleLayers),
        scale,
    );
    let header = title(Icon::Layers, "Layers", close, scale);
    let mut rows = Column::new().spacing(2);
    if d.layers().is_empty() {
        rows = rows.push(
            container(text("Nothing drawn yet").size(12).style(muted))
                .padding(8)
                .height(32),
        );
    }
    for (index, l) in d.layers().iter().enumerate().rev() {
        let id = l.id;
        let label = if let Geometry::Step { number, .. } = &l.geometry {
            if l.name.is_empty() {
                format!("Step {number}")
            } else {
                l.name.clone()
            }
        } else {
            l.label().to_owned()
        };
        let mut name = label.chars().take(17).collect::<String>();
        if label.chars().count() > 17 {
            name.push('…');
        }
        let (ico, _) = descriptor(kind_tool(l.kind));
        let current = e.selected_layer == Some(id);
        let content = container(
            row![
                button_symbol(ico, 18, scale),
                text(name).size(12).width(Length::Fill)
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(32)
        .padding([0, 5])
        .center_y(32)
        .clip(true);
        let pick = Element::new(LayerPick {
            content: content.into(),
            id,
            index,
            count: d.layers().len(),
            enabled: editable,
            locked: l.locked,
            selected: current,
        });
        let choose = container(pick)
            .id(format!("capture-layer-{id}"))
            .width(Length::Fill);
        let eye = small(
            if l.visible {
                Icon::Visible
            } else {
                Icon::Hidden
            },
            if l.visible {
                "Hide layer"
            } else {
                "Show layer"
            },
            format!("capture-layer-{id}-visible"),
            Role::Plain,
            editable.then_some(Message::LayerVisible(id)),
            scale,
        );
        let lock = small(
            if l.locked { Icon::Lock } else { Icon::Unlock },
            if l.locked {
                "Unlock layer"
            } else {
                "Lock layer"
            },
            format!("capture-layer-{id}-lock"),
            if l.locked {
                Role::Selected
            } else {
                Role::Plain
            },
            editable.then_some(Message::LayerLock(id)),
            scale,
        );
        rows = rows.push(
            row![choose, eye, lock]
                .align_y(Alignment::Center)
                .spacing(1)
                .height(32),
        );
    }
    let footer_height = if e.selected_layer.is_some() { 40. } else { 0. };
    let list = scrollable(rows)
        .direction(gutter())
        .style(scroll_style)
        .height((height - 44. - footer_height).max(34.))
        .width(Length::Fill);
    let mut col = column![header, list].spacing(4);
    if let Some(l) = e.selected() {
        let id = l.id;
        let ix = d.layers().iter().position(|v| v.id == id).unwrap_or(0);
        let modify = editable && !l.locked;
        let mut actions = Row::new().spacing(2).align_y(Alignment::Center);
        for (i, hint, suffix, allowed, m) in [
            (
                Icon::Rename,
                "Rename layer",
                "rename",
                modify,
                Message::LayerRename(id),
            ),
            (
                Icon::Up,
                "Raise layer",
                "up",
                modify && ix + 1 < d.layers().len(),
                Message::LayerRaise(id, true),
            ),
            (
                Icon::Down,
                "Lower layer",
                "down",
                modify && ix > 0,
                Message::LayerRaise(id, false),
            ),
            (
                Icon::Delete,
                "Delete layer",
                "delete",
                modify,
                Message::LayerDelete(id),
            ),
        ] {
            actions = actions.push(small(
                i,
                hint,
                format!("capture-layer-{id}-{suffix}"),
                Role::Plain,
                allowed.then_some(m),
                scale,
            ));
        }
        if l.kind == AnnotationKind::Text {
            actions = actions.push(small(
                Icon::Text,
                "Edit text",
                format!("capture-layer-{id}-text"),
                Role::Plain,
                modify.then_some(Message::LayerEditText(id)),
                scale,
            ));
        }
        col = col.push(container(actions).center_x(Length::Fill).height(36));
    }
    opaque(
        container(col)
            .padding(7)
            .width(width)
            .height(height)
            .id("capture-layers-panel")
            .style(card),
    )
    .into()
}
pub(super) fn tool_panel_size(e: &Editor, full: bool) -> (f32, f32) {
    (
        (e.size.width - 20.).min(286.),
        (e.size.height - 105.)
            .min(if full { 202. } else { 320. })
            .max(142.),
    )
}
pub(super) fn tools_panel(e: &Editor, full: bool) -> Element<'_, Message> {
    let (w, h) = tool_panel_size(e, full);
    let editable = e.editable();
    let scale = e.preview_scale;
    let close = small(
        Icon::Close,
        "Close tools",
        "capture-tools-close".into(),
        Role::Plain,
        editable.then_some(Message::ToggleTools),
        scale,
    );
    let header = title(
        Icon::More,
        if full { "Image actions" } else { "Tools" },
        close,
        scale,
    );
    let items = [
        (Icon::Open, "Open PNG", Message::Open),
        (Icon::Capture, "New screenshot", Message::ToggleCapture),
    ]
    .into_iter()
    .chain(
        DRAW_TOOLS
            .into_iter()
            .filter(|t| *t != Tool::Redact)
            .map(|t| {
                let (i, label) = descriptor(t);
                (i, label, Message::Select(t))
            }),
    );
    let mut rows = Column::new().spacing(2);
    let mut cells = Row::new().spacing(3);
    let count = items.clone().count();
    for (index, (i, label, m)) in items.enumerate().filter(|_| !full) {
        let role = if matches!(m,Message::Select(t) if e.tool==t) {
            Role::Selected
        } else {
            Role::Plain
        };
        let label = match i {
            Icon::Capture => "Screenshot",
            Icon::Step => "Step",
            Icon::Blur => "Pixelate",
            _ => label,
        };
        let glyph = container(button_symbol(i, 18, scale))
            .center(22)
            .id(i.glyph_id());
        let mut line = row![glyph, text(label).size(12).width(Length::Fill)]
            .spacing(4)
            .align_y(Alignment::Center);
        if let Some(key) = i.shortcut_hint() {
            let w = if key.len() > 1 { 32. } else { 13. };
            line = line.push(
                container(text(key).font(appearance::MEDIUM).size(10).style(muted))
                    .align_right(w)
                    .center_y(22)
                    .id(i.shortcut_id()),
            );
        }
        let b = button(line)
            .width(Length::Fill)
            .height(32)
            .padding([0, 5])
            .on_press_maybe(editable.then_some(m))
            .style(move |t, s| action_style(t, s, role, 8.));
        cells = cells.push(container(b).id(i.id()).width(Length::Fill));
        if index % 2 == 1 || index + 1 == count {
            rows = rows.push(cells);
            cells = Row::new().spacing(3);
        }
    }
    if !full {
        rows = rows.push(
            container(text("Image actions").font(SEMIBOLD).size(12).style(muted)).padding([8, 5]),
        );
    }
    for item in services::menu_items(e) {
        rows = rows.push(item);
    }
    opaque(
        container(
            column![
                header,
                scrollable(rows)
                    .direction(gutter())
                    .style(scroll_style)
                    .height(h - 50.)
            ]
            .spacing(5),
        )
        .padding(7)
        .width(w)
        .height(h)
        .id("capture-more-panel")
        .style(card),
    )
    .into()
}
const COLORS: [[u8; 4]; 12] = [
    [255, 82, 82, 255],
    [255, 183, 77, 255],
    [255, 241, 118, 255],
    [129, 199, 132, 255],
    [100, 181, 246, 255],
    [121, 134, 203, 255],
    [186, 104, 200, 255],
    [255, 255, 255, 255],
    [158, 158, 158, 255],
    [17, 17, 17, 255],
    [228, 93, 99, 255],
    [0, 0, 0, 255],
];
#[derive(Clone, Copy)]
struct Properties {
    color: bool,
    size: bool,
    line: bool,
    delete: bool,
}
fn properties(e: &Editor) -> Option<Properties> {
    let k = e.active_kind()?;
    Some(Properties {
        color: !matches!(
            k,
            AnnotationKind::Redact | AnnotationKind::Blur | AnnotationKind::Spotlight
        ),
        size: !matches!(k, AnnotationKind::Redact | AnnotationKind::Spotlight),
        line: matches!(k, AnnotationKind::Line | AnnotationKind::Arrow),
        delete: e.selected_layer.is_some(),
    })
    .filter(|p| p.color || p.size || p.line || p.delete)
}
fn ink_color(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], f32::from(c[3]) / 255.)
}
fn swatch<'a>(
    c: [u8; 4],
    id: String,
    selected: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let dot = container(Space::new().width(17).height(17)).style(move |t| {
        let p = tokens(t);
        let mut s = panel(ink_color(c), p.text, 8.5);
        s.border = s.border.color(p.faint).width(1);
        s
    });
    let role = if selected {
        Role::Selected
    } else {
        Role::Plain
    };
    container(
        button(container(dot).center(28))
            .width(28)
            .height(28)
            .padding(0)
            .on_press_maybe(message)
            .style(move |t, s| action_style(t, s, role, 14.)),
    )
    .id(id)
    .into()
}
pub(super) fn inspector_size(e: &Editor) -> Option<(f32, f32)> {
    let p = properties(e)?;
    let chips = (p.color as u32 + p.size as u32 + p.line as u32 * 2 + p.delete as u32).max(1);
    let drawer = e.inspector.filter(|s| match s {
        Inspector::Color => p.color,
        Inspector::Size => p.size,
        Inspector::Caps => p.line,
    });
    let w = (chips as f32 * 32. + 12.).max(if drawer.is_some() { 244. } else { 0. });
    let h = 40.
        + match drawer {
            Some(Inspector::Color) => 62.,
            Some(Inspector::Size) => 38.,
            Some(Inspector::Caps) => 80.,
            None => 0.,
        };
    Some((w.min(e.size.width - 20.), h))
}
pub(super) fn inspector_panel(e: &Editor) -> Option<Element<'_, Message>> {
    let p = properties(e)?;
    let (w, h) = inspector_size(e)?;
    let kind = e.active_kind()?;
    let style = e.active_style();
    let edit = e.editable() && !e.selected().is_some_and(|x| x.locked);
    let scale = e.preview_scale;
    let mut chips = Row::new().spacing(2).align_y(Alignment::Center);
    if p.color {
        chips = chips.push(swatch(
            style.color,
            "capture-inspector-color".into(),
            e.inspector == Some(Inspector::Color),
            edit.then_some(Message::ToggleInspector(Inspector::Color)),
        ));
    }
    if p.size {
        let n = match kind {
            AnnotationKind::Text | AnnotationKind::Step => style.font_size.round() as u32,
            AnnotationKind::Blur => style.block,
            _ => style.stroke.round() as u32,
        };
        chips = chips.push(word(
            n.to_string(),
            "capture-inspector-size",
            if e.inspector == Some(Inspector::Size) {
                Role::Selected
            } else {
                Role::Plain
            },
            edit.then_some(Message::ToggleInspector(Inspector::Size)),
        ));
    }
    if p.line {
        chips = chips.push(small(
            Icon::Caps,
            "Line caps",
            "capture-inspector-caps".into(),
            if e.inspector == Some(Inspector::Caps) {
                Role::Selected
            } else {
                Role::Plain
            },
            edit.then_some(Message::ToggleInspector(Inspector::Caps)),
            scale,
        ));
        chips = chips.push(small(
            Icon::Dash,
            "Dashed line",
            "capture-inspector-dash".into(),
            if style.dashed {
                Role::Selected
            } else {
                Role::Plain
            },
            edit.then_some(Message::ToggleDash),
            scale,
        ));
    }
    if p.delete {
        chips = chips.push(small(
            Icon::Delete,
            "Delete selected layer",
            "capture-inspector-delete".into(),
            Role::Plain,
            edit.then_some(Message::DeleteSelected),
            scale,
        ));
    }
    let mut col = column![container(chips).center_x(Length::Fill)].spacing(4);
    match e.inspector {
        Some(Inspector::Color) if p.color => {
            for (row_no, colors) in COLORS.chunks(6).enumerate() {
                let mut row = Row::new().spacing(4);
                for (col_no, &c) in colors.iter().enumerate() {
                    row = row.push(swatch(
                        c,
                        format!("capture-color-{}", row_no * 6 + col_no),
                        style.color == c,
                        edit.then_some(Message::SetColor(c)),
                    ));
                }
                col = col.push(container(row).center_x(Length::Fill));
            }
        }
        Some(Inspector::Size) if p.size => {
            let options = match kind {
                AnnotationKind::Text | AnnotationKind::Step => [14, 18, 24, 36, 48],
                AnnotationKind::Blur => [4, 8, 12, 24, 40],
                _ => [2, 4, 8, 12, 20],
            };
            let active = match kind {
                AnnotationKind::Text | AnnotationKind::Step => style.font_size.round() as u32,
                AnnotationKind::Blur => style.block,
                _ => style.stroke.round() as u32,
            };
            let mut row = Row::new().spacing(2);
            for n in options {
                row = row.push(word(
                    n.to_string(),
                    format!("capture-size-{n}"),
                    if n == active {
                        Role::Selected
                    } else {
                        Role::Plain
                    },
                    edit.then_some(Message::SetSize(n)),
                ));
            }
            col = col.push(container(row).center_x(Length::Fill));
        }
        Some(Inspector::Caps) if p.line => {
            for (start, label, current) in [(true, "Start", style.start), (false, "End", style.end)]
            {
                let mut line = Row::new()
                    .spacing(2)
                    .align_y(Alignment::Center)
                    .push(text(label).size(11).width(30));
                for (cap, name) in [
                    (Cap::None, "None"),
                    (Cap::Arrow, "Arrow"),
                    (Cap::Dot, "Dot"),
                    (Cap::Bar, "Bar"),
                ] {
                    line = line.push(word(
                        name,
                        format!(
                            "capture-cap-{}-{}",
                            label.to_lowercase(),
                            name.to_lowercase()
                        ),
                        if current == cap {
                            Role::Selected
                        } else {
                            Role::Plain
                        },
                        edit.then_some(Message::SetCap(start, cap)),
                    ));
                }
                col = col.push(container(line).center_x(Length::Fill));
            }
        }
        _ => (),
    }
    Some(
        opaque(
            container(col)
                .padding(6)
                .width(w)
                .height(h)
                .id("capture-inspector")
                .style(card),
        )
        .into(),
    )
}
pub(super) fn input_dialog(e: &Editor) -> Option<Element<'_, Message>> {
    let dlg = e.edit_dialog.as_ref()?;
    let title = if matches!(dlg, EditDialog::Rename(_)) {
        "Rename layer"
    } else {
        "Text annotation"
    };
    let field = text_input(
        if matches!(dlg, EditDialog::Rename(_)) {
            "Layer name"
        } else {
            "Enter text"
        },
        &e.edit_input,
    )
    .id("capture-layer-input")
    .size(14)
    .padding(10)
    .on_input(Message::LayerInput)
    .on_submit(Message::LayerConfirm);
    let controls = row![
        word(
            "Cancel",
            "capture-layer-cancel",
            Role::Plain,
            Some(Message::LayerCancel)
        ),
        word(
            if matches!(dlg, EditDialog::Rename(_)) {
                "Rename"
            } else {
                "Apply"
            },
            "capture-layer-confirm",
            Role::Primary,
            Some(Message::LayerConfirm)
        )
    ]
    .spacing(4);
    let body = column![
        text(title).font(SEMIBOLD).size(16),
        field,
        container(controls).align_right(Length::Fill)
    ]
    .spacing(10);
    Some(
        opaque(
            container(body)
                .width((e.size.width - 24.).clamp(280., 420.))
                .padding(12)
                .id("capture-layer-dialog")
                .style(card),
        )
        .into(),
    )
}
