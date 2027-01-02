//! Explicit optional local tools and immutable pin windows. No acquisition or text is copied on
//! discovery, scan/recognition completion, pinning, or opening the result panel.
use super::*;
use crate::platform::{QrCode, ToolCapabilities, display_decoded_text};
use iced::widget::{column, opaque, scrollable};
use std::collections::BTreeMap;

const MAX_PINS: usize = 8;
const MAX_PIN_PIXELS: u64 = 64 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ServiceAction {
    Qr,
    Ocr,
    Pin,
}
impl ServiceAction {
    fn name(self) -> &'static str {
        match self {
            Self::Qr => "QR code",
            Self::Ocr => "OCR",
            Self::Pin => "Pin image",
        }
    }
    fn working(self) -> &'static str {
        match self {
            Self::Qr => "Scanning edited image…",
            Self::Ocr => "Recognizing edited text…",
            Self::Pin => "Preparing edited pin…",
        }
    }
}
#[derive(Clone)]
pub(super) enum ServiceMessage {
    Probed(ToolCapabilities),
    Start(ServiceAction),
    Dismiss,
    QrDone(u64, Result<QrResult, String>),
    OcrDone(u64, Result<String, String>),
    SelectQr(usize),
    CopyText,
    TextCopied(u64, Result<(), String>),
    PinDone(u64, Result<Pin, String>),
    PinOpened(window::Id),
    PinCopy(window::Id),
    PinCopied(window::Id, Result<(), String>),
    ClosePin(window::Id),
    PinClosed(window::Id),
}

#[derive(Clone)]
pub(super) struct QrResult {
    codes: Vec<QrCode>,
    preview: Option<image::Handle>,
    size: (u32, u32),
}
#[derive(Clone)]
pub(super) struct Pin {
    image: image::Handle,
    pixels: Arc<Vec<u8>>,
    width: u32,
    height: u32,
    copying: bool,
    notice: Option<String>,
}
struct Work {
    action: ServiceAction,
    ticket: u64,
    abort: iced::task::Handle,
}
enum ResultPanel {
    Qr(QrResult),
    Ocr(String),
}
#[derive(Default)]
pub(super) struct Services {
    caps: Option<ToolCapabilities>,
    work: Option<Work>,
    ticket: u64,
    result: Option<ResultPanel>,
    selected: usize,
    copying: bool,
    receipt: Option<String>,
    pins: BTreeMap<window::Id, Pin>,
}
impl Services {
    pub(super) fn working(&self) -> bool {
        self.work.is_some() || self.copying
    }
    pub(super) fn modal(&self) -> bool {
        self.work.is_some() || self.result.is_some()
    }
    pub(super) fn pending_action(&self) -> Option<ServiceAction> {
        self.work.as_ref().map(|w| w.action)
    }
    pub(super) fn has_pins(&self) -> bool {
        !self.pins.is_empty()
    }
    pub(super) fn clear_results(&mut self) {
        if let Some(w) = self.work.take() {
            w.abort.abort();
        }
        self.ticket = self.ticket.wrapping_add(1);
        self.result = None;
        self.selected = 0;
        self.receipt = None;
        self.copying = false;
    }
    fn allowed(&self, action: ServiceAction) -> bool {
        match action {
            ServiceAction::Qr => self.caps.is_some_and(|c| c.qr),
            ServiceAction::Ocr => self.caps.is_some_and(|c| c.ocr),
            ServiceAction::Pin => self.pins.len() < MAX_PINS,
        }
    }
    fn begin(&mut self, action: ServiceAction, task: Task<Message>) -> Task<Message> {
        let (task, abort) = task.abortable();
        self.work = Some(Work {
            action,
            ticket: self.ticket,
            abort: abort.abort_on_drop(),
        });
        task
    }
    fn accepts(&self, ticket: u64, action: ServiceAction) -> bool {
        self.work
            .as_ref()
            .is_some_and(|w| w.ticket == ticket && w.action == action)
            && self.ticket == ticket
    }
    pub(super) fn selected_binary(&self) -> bool {
        matches!(self.result.as_ref(), Some(ResultPanel::Qr(q)) if q.codes.get(self.selected).is_some_and(|c| c.binary))
    }
    fn text(&self) -> Option<&str> {
        match self.result.as_ref()? {
            ResultPanel::Qr(r) => r.codes.get(self.selected).map(|c| c.text.as_str()),
            ResultPanel::Ocr(s) => Some(s),
        }
    }
}
fn msg(m: ServiceMessage) -> Message {
    Message::Service(m)
}
pub(super) fn probe() -> Task<Message> {
    Task::perform(platform::tool_capabilities(), |c| {
        msg(ServiceMessage::Probed(c))
    })
}
fn pin_pixels(d: Document) -> Result<Pin, String> {
    let (width, height, rgba) = d.render_rgba()?;
    let pixels = Arc::new(rgba);
    let image =
        image::Handle::from_rgba(width, height, Bytes::from_owner(PixelOwner(pixels.clone())));
    Ok(Pin {
        image,
        pixels,
        width,
        height,
        copying: false,
        notice: None,
    })
}
async fn qr_job(d: Document) -> Result<QrResult, String> {
    let codes = platform::scan_qr(d.clone()).await?;
    let crop = d.crop_bounds();
    let size = (crop.width, crop.height);
    let preview = if codes.iter().any(|c| c.bounds.is_some()) {
        // A small edited-image snapshot, NEVER source pixels, used only to locate codes after
        // actual decoder success. It's optional; recognition is still useful if preview fails.
        if let Ok(lease) = platform::local_render_lease() {
            tokio::task::spawn_blocking(move || {
                let _lease = lease;
                let scale = 1f32
                    .min(320. / crop.width as f32)
                    .min(100. / crop.height as f32);
                let w = (crop.width as f32 * scale).round().max(1.) as u32;
                let h = (crop.height as f32 * scale).round().max(1.) as u32;
                d.render_region_preview(crop, w, h)
                    .ok()
                    .map(|p| image::Handle::from_rgba(w, h, Bytes::from(p)))
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        }
    } else {
        None
    };
    Ok(QrResult {
        codes,
        preview,
        size,
    })
}
pub(super) fn update(e: &mut Editor, event: ServiceMessage) -> Task<Message> {
    use ServiceMessage as M;
    match event {
        M::Probed(c) => e.services.caps = Some(c),
        M::Start(action) if e.editable() && e.services.allowed(action) => {
            let Some(d) = e.doc.clone() else {
                return Task::none();
            };
            e.tools_open = false;
            e.inspector = None;
            e.notice = None;
            e.services.clear_results();
            e.bump();
            let ticket = e.services.ticket;
            let task = match action {
                ServiceAction::Qr => Task::perform(qr_job(d), move |r| msg(M::QrDone(ticket, r))),
                ServiceAction::Ocr => Task::perform(platform::recognize_text(d), move |r| {
                    msg(M::OcrDone(ticket, r))
                }),
                ServiceAction::Pin => {
                    let crop = d.crop_bounds();
                    let existing: u64 = e
                        .services
                        .pins
                        .values()
                        .map(|p| u64::from(p.width) * u64::from(p.height))
                        .sum();
                    if existing + u64::from(crop.width) * u64::from(crop.height) > MAX_PIN_PIXELS {
                        e.notice =
                            Some("Close an existing pin to free room for another image".into());
                        return Task::none();
                    }
                    Task::perform(
                        async move {
                            {
                                let lease = platform::local_render_lease()?;
                                tokio::task::spawn_blocking(move || {
                                    let _lease = lease;
                                    pin_pixels(d)
                                })
                            }
                            .await
                            .map_err(|_| "Pin image worker stopped".to_owned())?
                        },
                        move |r| msg(M::PinDone(ticket, r)),
                    )
                }
            };
            return e.services.begin(action, task);
        }
        M::Dismiss if !e.services.copying => {
            // Cancel only actual decoder jobs. A blocking pin render cannot be interrupted safely;
            // retain its memory budget until completion rather than queue unlimited renders.
            if e.services.pending_action() == Some(ServiceAction::Pin) {
                return Task::none();
            }
            if e.services.work.is_some() {
                e.notice = Some("Cancelled".into());
            }
            e.services.clear_results();
            e.bump();
        }
        M::QrDone(t, r) if e.services.accepts(t, ServiceAction::Qr) => {
            e.services.work = None;
            e.bump();
            match r {
                Ok(q) if q.codes.is_empty() => {
                    e.notice = Some("No QR codes found in the edited image".into())
                }
                Ok(q) => e.services.result = Some(ResultPanel::Qr(q)),
                Err(m) => e.notice = Some(m),
            }
        }
        M::OcrDone(t, r) if e.services.accepts(t, ServiceAction::Ocr) => {
            e.services.work = None;
            e.bump();
            match r {
                Ok(s) if s.is_empty() => {
                    e.notice = Some("No text recognized in the edited image".into())
                }
                Ok(s) => e.services.result = Some(ResultPanel::Ocr(s)),
                Err(m) => e.notice = Some(m),
            }
        }
        M::SelectQr(i) if !e.services.copying => {
            if matches!(e.services.result.as_ref(),Some(ResultPanel::Qr(r)) if i<r.codes.len()) {
                e.services.selected = i;
                e.services.receipt = None;
            }
        }
        M::CopyText if !e.services.working() => {
            let Some(value) = e.services.text().map(str::to_owned) else {
                return Task::none();
            };
            e.services.copying = true;
            e.services.receipt = None;
            let t = e.services.ticket;
            let clipboard = e.clipboard.clone();
            return Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        clipboard
                            .lock()
                            .map_err(|_| "Clipboard is unavailable".to_owned())?
                            .copy_text(value)
                    })
                    .await
                    .map_err(|_| "Clipboard worker stopped".to_owned())?
                },
                move |r| msg(M::TextCopied(t, r)),
            );
        }
        M::TextCopied(t, r) if e.services.copying && e.services.ticket == t => {
            e.services.copying = false;
            let copied = if e.services.selected_binary() {
                "Copied Base64 payload"
            } else {
                "Copied text"
            };
            e.services.receipt = Some(r.map(|_| copied.into()).unwrap_or_else(|e| e));
        }
        M::PinDone(t, r) if e.services.accepts(t, ServiceAction::Pin) => {
            e.services.work = None;
            e.bump();
            match r {
                Err(m) => e.notice = Some(m),
                Ok(p) => {
                    let scale = 1f32.min(600. / p.width as f32).min(400. / p.height as f32);
                    let settings = window::Settings {
                        size: Size::new(
                            (p.width as f32 * scale + 16.).max(260.),
                            (p.height as f32 * scale + 70.).max(150.),
                        ),
                        min_size: Some(Size::new(220., 120.)),
                        level: window::Level::AlwaysOnTop,
                        exit_on_close_request: false,
                        platform_specific: super::window_identity(),
                        ..Default::default()
                    };
                    let (id, task) = window::open(settings);
                    e.services.pins.insert(id, p);
                    e.notice = Some("Opening pin…".into());
                    return task.map(|id| msg(M::PinOpened(id)));
                }
            }
        }
        M::PinOpened(id) if e.services.pins.contains_key(&id) => {
            e.notice = Some("Pinned edited image".into());
        }
        M::PinCopy(id) => {
            if let Some(pin) = e.services.pins.get_mut(&id) {
                if pin.copying {
                    return Task::none();
                }
                pin.copying = true;
                pin.notice = None;
                let data = pin.pixels.clone();
                let (w, h) = (pin.width, pin.height);
                let clipboard = e.clipboard.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            clipboard
                                .lock()
                                .map_err(|_| "Clipboard is unavailable".to_owned())?
                                .copy_rgba(w, h, data.as_ref().clone())
                        })
                        .await
                        .map_err(|_| "Clipboard worker stopped".to_owned())?
                    },
                    move |r| msg(M::PinCopied(id, r)),
                );
            }
        }
        M::PinCopied(id, r) => {
            if let Some(pin) = e.services.pins.get_mut(&id) {
                pin.copying = false;
                pin.notice = Some(r.map(|_| "Copied image".into()).unwrap_or_else(|e| e));
            }
        }
        M::ClosePin(id) if e.services.pins.get(&id).is_some_and(|p| !p.copying) => {
            return window::close(id);
        }
        M::PinClosed(id) => {
            if e.services.pins.remove(&id).is_some()
                && e.window.is_none()
                && !e.services.has_pins()
                && e.busy.is_none()
                && e.waiting_close.is_none()
            {
                return iced::exit();
            }
        }
        _ => (),
    }
    Task::none()
}
fn action_msg(e: &Editor, a: ServiceAction) -> Option<Message> {
    (e.editable() && e.services.allowed(a)).then_some(msg(ServiceMessage::Start(a)))
}
pub(super) fn menu_items(e: &Editor) -> Vec<Element<'_, Message>> {
    [ServiceAction::Qr, ServiceAction::Ocr, ServiceAction::Pin]
        .into_iter()
        .map(|a| {
            let (icon, hint) = match a {
                ServiceAction::Qr => (
                    Icon::Qr,
                    if e.services.allowed(a) {
                        "Scan QR codes from the edited image"
                    } else {
                        "Requires compatible Pentad Tools with ZBar"
                    },
                ),
                ServiceAction::Ocr => (
                    Icon::Ocr,
                    if e.services.allowed(a) {
                        "Recognize text in the edited image"
                    } else {
                        "Requires compatible Pentad Tools with Tesseract"
                    },
                ),
                ServiceAction::Pin => (Icon::Pin, "Open an edited snapshot in a floating window"),
            };
            action(
                icon,
                a.name(),
                hint,
                true,
                Role::Plain,
                action_msg(e, a),
                tooltip::Position::Top,
                e.preview_scale,
            )
        })
        .collect()
}
fn word(title: &'static str, role: Role, message: Option<Message>) -> Element<'static, Message> {
    let id = match title {
        "Copy text" | "Copy Base64 payload" | "Copying…" => "capture-service-copy",
        "Close" | "Cancel" => "capture-service-close",
        _ => "capture-pin-copy",
    };
    container(
        button(text(title).size(13).font(if matches!(role, Role::Primary) {
            SEMIBOLD
        } else {
            appearance::MEDIUM
        }))
        .padding([7, 12])
        .style(move |t, s| appearance::action_style(t, s, role, 8.))
        .on_press_maybe(message),
    )
    .id(id)
    .into()
}
fn card(t: &Theme) -> container::Style {
    let p = tokens(t);
    panel(p.raised, p.text, 13.)
}
struct Location<'a> {
    codes: &'a [QrCode],
    selected: usize,
    size: (u32, u32),
}
impl canvas::Program<Message> for Location<'_> {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = self.size;
        let scale = (bounds.width / w as f32).min(bounds.height / h as f32);
        let x = (bounds.width - w as f32 * scale) / 2.;
        let y = (bounds.height - h as f32 * scale) / 2.;
        for (i, c) in self.codes.iter().enumerate() {
            if let Some(r) = c.bounds {
                let path = canvas::Path::rectangle(
                    Point::new(x + r.x as f32 * scale, y + r.y as f32 * scale),
                    Size::new(r.width as f32 * scale, r.height as f32 * scale),
                );
                let pen = if i == self.selected {
                    tokens(theme).accent
                } else {
                    iced::Color::from_rgba(1., 1., 1., 0.7)
                };
                // A dark hairline below the colored stroke keeps it visible on light screenshot pixels.
                f.stroke(
                    &path,
                    canvas::Stroke::default()
                        .with_width(3.)
                        .with_color(iced::Color::BLACK),
                );
                f.stroke(
                    &path,
                    canvas::Stroke::default().with_width(1.6).with_color(pen),
                );
            }
        }
        vec![f.into_geometry()]
    }
}
pub(super) fn view(e: &Editor) -> Option<Element<'_, Message>> {
    let (w, h) = (
        (e.size.width - 24.).clamp(280., 470.),
        (e.size.height - 90.).clamp(130., 340.),
    );
    let s = &e.services;
    let mut body = Column::new().spacing(10);
    if let Some(work) = s.work.as_ref() {
        body = body.push(text(work.action.working()).size(15).font(SEMIBOLD));
        body = body.push(
            text("Only the edited image is used. Processing stays local.")
                .size(13)
                .style(muted),
        );
        if work.action != ServiceAction::Pin {
            body = body.push(
                container(word(
                    "Cancel",
                    Role::Plain,
                    Some(msg(ServiceMessage::Dismiss)),
                ))
                .align_right(Length::Fill),
            );
        }
    } else {
        match s.result.as_ref()? {
            ResultPanel::Qr(q) => {
                body = body.push(
                    text(format!(
                        "{} QR code{} decoded",
                        q.codes.len(),
                        if q.codes.len() == 1 { "" } else { "s" }
                    ))
                    .size(16)
                    .font(SEMIBOLD),
                );
                let mut choices = Column::new().spacing(3);
                if q.codes.len() > 1 {
                    for i in 0..q.codes.len() {
                        let enabled = !s.copying;
                        choices = choices.push(
                            container(
                                button(
                                    text(format!(
                                        "QR code {}{}",
                                        i + 1,
                                        if q.codes[i].binary { " (binary)" } else { "" }
                                    ))
                                    .size(12),
                                )
                                .width(Length::Fill)
                                .height(28.)
                                .padding([5, 8])
                                .on_press_maybe(enabled.then_some(msg(ServiceMessage::SelectQr(i))))
                                .style(move |t, b| {
                                    appearance::action_style(
                                        t,
                                        b,
                                        if i == s.selected {
                                            Role::Selected
                                        } else {
                                            Role::Plain
                                        },
                                        6.,
                                    )
                                }),
                            )
                            .id(format!("capture-service-qr-{i}")),
                        );
                    }
                    body = body
                        .push(scrollable(choices).height(q.codes.len().min(3) as f32 * 31. - 3.));
                }
                if let Some(preview) = q.preview.as_ref().filter(|_| e.size.height >= 540.) {
                    body = body.push(stack![
                        image(preview.clone()).width(Length::Fill).height(100),
                        Canvas::new(Location {
                            codes: &q.codes,
                            selected: s.selected,
                            size: q.size
                        })
                        .width(Length::Fill)
                        .height(100)
                    ]);
                }
            }
            ResultPanel::Ocr(_) => {
                body = body.push(text("Recognized text").size(16).font(SEMIBOLD))
            }
        }
        let binary = s.selected_binary();
        let shown = display_decoded_text(s.text().unwrap_or(""));
        let label = if binary {
            "Binary QR payload · Base64, no automatic actions"
        } else if matches!(s.result.as_ref(), Some(ResultPanel::Qr(_))) {
            "Decoded locally · No links opened automatically"
        } else {
            "Recognized locally from the edited image"
        };
        body = body.push(text(label).size(12).style(muted));
        let columns = ((w - 52.) / 8.).max(20.) as usize;
        let lines = shown
            .lines()
            .map(|line| line.chars().count().max(1).div_ceil(columns))
            .sum::<usize>()
            .max(1);
        let max_h = if e.size.height < 540. {
            h.min(105.)
        } else {
            h.min(160.)
        };
        let scroll_h = (lines as f32 * 20. + 6.).clamp(42., max_h.max(42.));
        body = body.push(
            container(
                scrollable(text(shown).size(13).width(Length::Fill))
                    .height(scroll_h)
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(8)
            .style(|t| {
                let p = tokens(t);
                panel(p.matte, p.text, 8.)
            }),
        );
        if let Some(receipt) = &s.receipt {
            body = body.push(text(receipt).size(12).style(muted));
        }
        body = body.push(
            container(
                row![
                    word(
                        "Close",
                        Role::Plain,
                        (!s.copying).then_some(msg(ServiceMessage::Dismiss))
                    ),
                    word(
                        if s.copying {
                            "Copying…"
                        } else if binary {
                            "Copy Base64 payload"
                        } else {
                            "Copy text"
                        },
                        Role::Primary,
                        (!s.copying).then_some(msg(ServiceMessage::CopyText))
                    )
                ]
                .spacing(5),
            )
            .align_right(Length::Fill),
        );
    }
    Some(
        opaque(
            container(body)
                .width(w)
                .padding(12)
                .style(card)
                .id("capture-service-result"),
        )
        .into(),
    )
}
pub(super) fn has_pins(e: &Editor) -> bool {
    e.services.has_pins()
}
pub(super) fn pin_title(e: &Editor, id: window::Id) -> Option<String> {
    e.services
        .pins
        .contains_key(&id)
        .then(|| "Pentad Capture · Pin".into())
}
pub(super) fn pin_view(e: &Editor, id: window::Id) -> Option<Element<'_, Message>> {
    let p = e.services.pins.get(&id)?;
    let controls = row![
        text(format!("{} × {}", p.width, p.height))
            .size(12)
            .style(muted),
        Space::new().width(Length::Fill),
        word(
            if p.copying {
                "Copying…"
            } else {
                "Copy image"
            },
            Role::Plain,
            (!p.copying).then_some(msg(ServiceMessage::PinCopy(id)))
        ),
        word(
            "Close",
            Role::Plain,
            (!p.copying).then_some(msg(ServiceMessage::ClosePin(id)))
        )
    ]
    .spacing(3)
    .align_y(Alignment::Center);
    let body = column![
        controls,
        container(
            image(p.image.clone())
                .width(Length::Fill)
                .height(Length::Fill)
        )
        .style(|t| {
            let p = tokens(t);
            panel(p.matte, p.text, 8.)
        })
    ]
    .spacing(5);
    let mut body = body;
    if let Some(m) = &p.notice {
        body = body.push(text(m).size(12).style(muted));
    }
    Some(
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(8)
            .style(card)
            .into(),
    )
}

#[cfg(test)]
impl Services {
    pub(super) fn ticket(&self) -> u64 {
        self.ticket
    }
}
#[cfg(test)]
impl QrResult {
    pub(super) fn fixture(codes: Vec<QrCode>, size: (u32, u32)) -> Self {
        Self {
            codes,
            size,
            preview: None,
        }
    }
}
