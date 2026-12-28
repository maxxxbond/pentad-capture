//! The opt-in desktop client. The stable Qt app and its CLI stay untouched.
mod appearance;
#[cfg(all(test, feature = "proof"))]
mod proof;
mod shell;
mod surface;

use crate::{
    document::{Document, PixelRect},
    platform::{self, Capabilities, CaptureError, CaptureMode, ClipboardOwner},
};
use appearance::{FAMILY, GEIST, Icon, Role, SEMIBOLD, action, icon, muted, panel, tokens};
use bytes::Bytes;
use iced::widget::{
    Canvas, Column, Space, button, canvas, column, container, image, row, stack, text, tooltip,
};
use iced::{
    Alignment, Border, Element, Event, Length, Point, Size, Subscription, Task, Theme, keyboard,
    window,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use surface::Marks;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tool {
    Select,
    Crop,
    Redact,
}
#[derive(Clone, Debug)]
enum Request {
    Open,
    Path(PathBuf),
    Capture(CaptureMode),
    Close,
}
#[derive(Clone)]
enum Message {
    Open,
    Dropped(PathBuf),
    ToggleCapture,
    Refresh,
    Probed(Capabilities),
    Capture(CaptureMode),
    LoadDone(Result<Option<(Document, String)>, String>),
    CaptureDone(Result<Document, CaptureErrorText>),
    Select(Tool),
    Apply(u64, Tool, PixelRect),
    ResizeFrame(u64, PixelRect),
    Undo,
    Redo,
    Copy,
    Save,
    CopyDone(Result<(), String>),
    SaveDone(Result<Option<String>, String>),
    Resize(Size),
    Opened(window::Id, Size),
    ScaleFactor(window::Id, f32),
    Moved(Point),
    GrabDock,
    DockPointer(Point),
    ReleaseDock,
    Closed(window::Id),
    Close,
    Confirm,
    Cancel,
    None,
}
// Do not log image bytes, local paths or captured content through iced's debug facilities.
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open => "Open",
            Self::Dropped(_) => "Drop",
            Self::ToggleCapture => "Capture menu",
            Self::Refresh => "Refresh",
            Self::Probed(_) => "Capabilities",
            Self::Capture(_) => "Capture",
            Self::LoadDone(_) => "Load result",
            Self::CaptureDone(_) => "Capture result",
            Self::Select(_) => "Select",
            Self::Apply(..) => "Apply",
            Self::ResizeFrame(..) => "Resize selection",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Copy => "Copy",
            Self::Save => "Save",
            Self::CopyDone(_) => "Copy result",
            Self::SaveDone(_) => "Save result",
            Self::Resize(_) | Self::Opened(..) | Self::ScaleFactor(..) => "Resize",
            Self::Moved(_) => "Move",
            Self::GrabDock | Self::DockPointer(_) | Self::ReleaseDock => "Dock",
            Self::Closed(_) => "Closed",
            Self::Close => "Close",
            Self::Confirm => "Confirm",
            Self::Cancel => "Cancel",
            Self::None => "Ready",
        })
    }
}
#[derive(Clone)]
struct CaptureErrorText(String);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Opening,
    Capturing,
    Copying,
    Saving,
}
struct PixelOwner(Arc<Vec<u8>>);
impl AsRef<[u8]> for PixelOwner {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

struct Editor {
    doc: Option<Document>,
    handle: Option<image::Handle>,
    name: String,
    tool: Tool,
    epoch: u64,
    cache: canvas::Cache,
    patch: Option<surface::CropPatch>,
    dock: Option<shell::Dock>,
    dragging_dock: bool,
    dock_before_drag: Option<shell::Dock>,
    preview_scale: f32,
    size: Size,
    pos: Option<Point>,
    window: Option<window::Id>,
    capabilities: Option<Capabilities>,
    capture_menu: bool,
    waiting_close: Option<CaptureMode>,
    busy: Option<Busy>,
    pending: Option<Request>,
    dirty: bool,
    notice: Option<String>,
    clipboard: Arc<Mutex<ClipboardOwner>>,
}
impl Editor {
    fn new() -> Self {
        Self {
            doc: None,
            handle: None,
            name: String::new(),
            tool: Tool::Crop,
            epoch: 0,
            cache: canvas::Cache::new(),
            patch: None,
            dock: None,
            dragging_dock: false,
            dock_before_drag: None,
            preview_scale: 1.,
            size: Size::new(1000., 680.),
            pos: None,
            window: None,
            capabilities: None,
            capture_menu: false,
            waiting_close: None,
            busy: None,
            pending: None,
            dirty: false,
            notice: None,
            clipboard: Arc::default(),
        }
    }
    fn bump(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
    fn replace_window(&mut self) -> Task<Message> {
        let settings = window::Settings {
            size: self.size,
            min_size: Some(Size::new(320., 340.)),
            position: self
                .pos
                .map_or(window::Position::Centered, window::Position::Specific),
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.window = Some(id);
        self.preview_scale = 0.; // Unknown until the native window reports its scale.
        task.map(|_| Message::None)
    }
    fn install(&mut self, doc: Document, name: String) {
        let (w, h) = doc.original_size();
        self.handle = Some(surface::magnified_source(&doc).unwrap_or_else(|| {
            image::Handle::from_rgba(w, h, Bytes::from_owner(PixelOwner(doc.original_rgba())))
        }));
        self.patch = surface::CropPatch::new(&doc);
        self.dock = None;
        self.dragging_dock = false;
        self.dock_before_drag = None;
        self.doc = Some(doc);
        self.name = name;
        self.tool = Tool::Crop;
        self.dirty = false;
        self.bump();
        self.cache.clear();
        self.notice = None;
    }
    fn available(&self, mode: CaptureMode) -> bool {
        self.capabilities.is_some_and(|c| match mode {
            CaptureMode::Portal => c.portal,
            CaptureMode::Region => c.region,
            CaptureMode::Screen => c.screen,
        })
    }
    fn editable(&self) -> bool {
        self.doc.is_some()
            && self.busy.is_none()
            && self.pending.is_none()
            && !self.capture_menu
            && !self.dragging_dock
    }
    fn request(&mut self, req: Request) -> Task<Message> {
        if self.busy.is_some() || self.pending.is_some() {
            return Task::none();
        }
        if let Request::Capture(mode) = req {
            if !self.available(mode) {
                return Task::none();
            }
        }
        self.capture_menu = false;
        self.dragging_dock = false;
        self.dock_before_drag = None;
        self.bump();
        if self.dirty {
            self.pending = Some(req);
            Task::none()
        } else {
            self.start(req)
        }
    }
    fn start(&mut self, req: Request) -> Task<Message> {
        match req {
            Request::Close => iced::exit(),
            Request::Open | Request::Path(_) => {
                self.busy = Some(Busy::Opening);
                self.notice = None;
                Task::perform(
                    async move {
                        let path = match req {
                            Request::Path(p) => p,
                            _ => {
                                let Some(f) = rfd::AsyncFileDialog::new()
                                    .set_title("Open PNG")
                                    .add_filter("PNG image", &["png"])
                                    .pick_file()
                                    .await
                                else {
                                    return Ok(None);
                                };
                                f.path().to_owned()
                            }
                        };
                        tokio::task::spawn_blocking(move || {
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            Document::open_png(&path).map(|d| Some((d, name)))
                        })
                        .await
                        .map_err(|_| "Image reader stopped".to_owned())?
                    },
                    Message::LoadDone,
                )
            }
            Request::Capture(mode) => {
                let Some(id) = self.window else {
                    return Task::none();
                };
                // Unmap by actually closing the native surface; hiding/minimizing is not
                // implemented on every Wayland compositor. Only acquire on its Closed event.
                self.waiting_close = Some(mode);
                self.busy = Some(Busy::Capturing);
                self.notice = None;
                window::close(id)
            }
        }
    }
    fn capture_task(mode: CaptureMode) -> Task<Message> {
        Task::perform(
            async move {
                let data = platform::capture(mode).await.map_err(|e| {
                    CaptureErrorText(match e {
                        CaptureError::Cancelled => "Capture cancelled".to_owned(),
                        _ => e.to_string(),
                    })
                })?;
                tokio::task::spawn_blocking(move || Document::from_png_bytes(&data))
                    .await
                    .map_err(|_| CaptureErrorText("Image reader stopped".into()))?
                    .map_err(CaptureErrorText)
            },
            Message::CaptureDone,
        )
    }
    fn changed(&mut self) {
        if let Some(doc) = self.doc.as_ref() {
            if self.patch.as_ref().map(|p| p.rect) != Some(doc.crop_bounds()) {
                self.patch = surface::CropPatch::new(doc);
            }
        }
        self.dirty = true;
        self.bump();
        self.cache.clear();
        self.notice = None;
    }
    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Open if !self.capture_menu && !self.dragging_dock => {
                return self.request(Request::Open);
            }
            Message::Dropped(p) => return self.request(Request::Path(p)),
            Message::Capture(m) => return self.request(Request::Capture(m)),
            Message::Close => return self.request(Request::Close),
            Message::Confirm => {
                if let Some(r) = self.pending.take() {
                    return self.start(r);
                }
            }
            Message::Cancel => {
                self.pending = None;
                self.capture_menu = false;
                if self.dragging_dock {
                    self.dock = self.dock_before_drag.take();
                    self.dragging_dock = false;
                }
                self.bump();
            }
            Message::ToggleCapture
                if self.busy.is_none() && self.pending.is_none() && !self.dragging_dock =>
            {
                self.capture_menu = !self.capture_menu;
                self.bump();
            }
            Message::Refresh if self.busy.is_none() => {
                self.capabilities = None;
                return Task::perform(platform::capabilities(), Message::Probed);
            }
            Message::Probed(c) => self.capabilities = Some(c),
            Message::Resize(s) => {
                if self.size != s {
                    self.size = s;
                    self.bump();
                }
            }
            Message::Opened(id, size) if self.window == Some(id) => {
                self.size = size;
                self.bump();
                return window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale));
            }
            Message::ScaleFactor(id, scale)
                if self.window == Some(id) && scale.is_finite() && scale > 0. =>
            {
                if self.preview_scale != scale {
                    self.preview_scale = scale;
                    self.bump();
                }
            }
            Message::Moved(p) => self.pos = Some(p),
            Message::GrabDock if self.editable() => {
                self.dock_before_drag = self.dock;
                self.dragging_dock = true;
                self.bump();
            }
            Message::DockPointer(p) if self.dragging_dock => {
                if let Some(d) = &self.doc {
                    self.dock = Some(shell::Dock::near(surface::selection(self.size, d), p));
                }
            }
            Message::ReleaseDock => {
                self.dragging_dock = false;
                self.dock_before_drag = None;
            }
            Message::Closed(id) if self.window == Some(id) => {
                self.window = None;
                if let Some(mode) = self.waiting_close.take() {
                    return Self::capture_task(mode);
                }
                return iced::exit();
            }
            Message::LoadDone(res) => {
                self.busy = None;
                match res {
                    Ok(Some((d, n))) => self.install(d, n),
                    Ok(None) => (),
                    Err(e) => self.notice = Some(e),
                }
            }
            Message::CaptureDone(res) => {
                self.busy = None;
                match res {
                    Ok(d) => {
                        self.install(d, "Screenshot.png".into());
                        self.dirty = true;
                    }
                    Err(e) => self.notice = Some(e.0),
                };
                return self.replace_window();
            }
            Message::Select(tool) if self.editable() => {
                self.tool = tool;
                self.bump();
                self.notice = None;
            }
            Message::Apply(epoch, tool, rect)
                if self.editable() && self.epoch == epoch && self.tool == tool =>
            {
                if let Some(d) = self.doc.as_mut() {
                    let accepted = match tool {
                        Tool::Select | Tool::Crop => d.set_crop(rect),
                        Tool::Redact => d.redact(rect),
                    };
                    if accepted {
                        self.changed();
                    }
                }
            }
            Message::ResizeFrame(epoch, rect) if self.editable() && self.epoch == epoch => {
                if self.doc.as_mut().is_some_and(|doc| doc.set_crop(rect)) {
                    self.changed();
                }
            }
            Message::Undo | Message::Redo if self.editable() => {
                if let Some(d) = self.doc.as_mut() {
                    if if matches!(msg, Message::Undo) {
                        d.undo()
                    } else {
                        d.redo()
                    } {
                        self.changed();
                    }
                }
            }
            Message::Copy if self.editable() => {
                let doc = self.doc.clone().expect("editable");
                let out = self.clipboard.clone();
                self.busy = Some(Busy::Copying);
                self.bump();
                self.notice = None;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let (w, h, p) = doc.render_rgba()?;
                            out.lock()
                                .map_err(|_| "Clipboard is unavailable".to_owned())?
                                .copy_rgba(w, h, p)
                        })
                        .await
                        .map_err(|_| "Clipboard worker stopped".to_owned())?
                    },
                    Message::CopyDone,
                );
            }
            Message::Save if self.editable() => {
                let doc = self.doc.clone().expect("editable");
                let stem = std::path::Path::new(&self.name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let suggestion = format!("{stem}-edited.png");
                self.busy = Some(Busy::Saving);
                self.bump();
                self.notice = None;
                return Task::perform(
                    async move {
                        let Some(f) = rfd::AsyncFileDialog::new()
                            .set_title("Save a new PNG")
                            .add_filter("PNG image", &["png"])
                            .set_file_name(suggestion)
                            .save_file()
                            .await
                        else {
                            return Ok(None);
                        };
                        let mut path = f.path().to_owned();
                        if path.extension().is_none() {
                            path.set_extension("png");
                        }
                        tokio::task::spawn_blocking(move || {
                            doc.save_png_no_overwrite(&path)?;
                            Ok(Some(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            ))
                        })
                        .await
                        .map_err(|_| "PNG writer stopped".to_owned())?
                    },
                    Message::SaveDone,
                );
            }
            Message::CopyDone(res) => {
                self.busy = None;
                self.notice = Some(match res {
                    Ok(()) => {
                        self.dirty = false;
                        "Copied image".into()
                    }
                    Err(e) => e,
                });
            }
            Message::SaveDone(res) => {
                self.busy = None;
                match res {
                    Ok(Some(name)) => {
                        self.dirty = false;
                        self.notice = Some(format!("Saved {name}"));
                    }
                    Ok(None) => (),
                    Err(e) => self.notice = Some(e),
                }
            }
            _ => (),
        }
        Task::none()
    }
    fn capture_choices(&self) -> Element<'_, Message> {
        let small = self.size.width < 560.;
        let mut list = Column::new().spacing(4);
        let labels = [
            (
                CaptureMode::Portal,
                "Desktop picker",
                "Your desktop chooses the available modes",
            ),
            (
                CaptureMode::Region,
                "Select area",
                "Choose a region with grim and slurp",
            ),
            (
                CaptureMode::Screen,
                "All displays",
                "Capture the entire desktop with grim",
            ),
        ];
        for (m, name, desc) in labels {
            let enabled = self.available(m);
            let hint = if self.capabilities.is_none() {
                "Checking…"
            } else if !enabled {
                "Unavailable in this session"
            } else {
                desc
            };
            let line: Element<'_, Message> = if small {
                column![
                    text(name).font(SEMIBOLD).size(14),
                    text(hint).size(11).style(muted)
                ]
                .spacing(2)
                .into()
            } else {
                row![
                    text(name).font(SEMIBOLD).size(14).width(138),
                    text(hint).size(13).style(muted)
                ]
                .align_y(Alignment::Center)
                .into()
            };
            let b = button(line)
                .width(Length::Fill)
                .padding([5, 8])
                .on_press_maybe(enabled.then_some(Message::Capture(m)))
                .style(|t, s| {
                    let p = tokens(t);
                    button::Style {
                        background: Some(
                            match s {
                                button::Status::Hovered => p.hover,
                                button::Status::Pressed => p.focus,
                                _ => p.raised,
                            }
                            .into(),
                        ),
                        text_color: if s == button::Status::Disabled {
                            p.faint
                        } else {
                            p.text
                        },
                        border: Border::default().rounded(6),
                        ..Default::default()
                    }
                });
            list = list.push(b);
        }
        if self
            .capabilities
            .is_some_and(|c| !c.portal && !c.region && !c.screen)
        {
            list = list.push(
                row![
                    text("Open a PNG to edit it here.").style(muted).size(12),
                    Space::new().width(Length::Fill),
                    button(text("Check again").size(12))
                        .on_press(Message::Refresh)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
            );
        }
        container(list)
            .padding(7)
            .style(|t| {
                let p = tokens(t);
                panel(p.raised, p.text, 8.)
            })
            .into()
    }
    fn confirmation(&self) -> Element<'_, Message> {
        let stay = button(text("Keep editing").size(13).font(SEMIBOLD))
            .padding([7, 10])
            .on_press(Message::Cancel)
            .style(|t, s| {
                let p = tokens(t);
                button::Style {
                    background: Some(
                        (if s == button::Status::Hovered {
                            p.selected_focus
                        } else {
                            p.selected
                        })
                        .into(),
                    ),
                    text_color: p.text,
                    border: Border::default().rounded(6),
                    ..Default::default()
                }
            });
        let discard = button(text("Discard").size(13).font(SEMIBOLD))
            .padding([7, 10])
            .on_press(Message::Confirm)
            .style(button::text);
        let controls = row![stay, discard].spacing(3);
        let msg = text("Discard this unsaved edit?").size(14);
        let content: Element<'_, Message> = if self.size.width < 510. {
            column![msg, controls].spacing(5).into()
        } else {
            row![msg, Space::new().width(Length::Fill), controls]
                .align_y(Alignment::Center)
                .into()
        };
        container(content)
            .width(Length::Fill)
            .padding([8, 12])
            .style(|t| {
                let p = tokens(t);
                panel(p.overlay, p.text, 8.)
            })
            .into()
    }
    fn view(&self) -> Element<'_, Message> {
        shell::view(self)
    }
    fn title(&self) -> String {
        if self.name.is_empty() {
            "Pentad Capture".into()
        } else {
            format!("{} · Pentad Capture", self.name)
        }
    }
}
fn shortcuts(key: keyboard::Key, modifiers: keyboard::Modifiers) -> Option<Message> {
    use keyboard::{Key, key::Named};
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::Cancel),
        Key::Character(k) if modifiers.command() && !modifiers.alt() => {
            match k.to_ascii_lowercase().as_str() {
                "o" => Some(Message::Open),
                "z" if modifiers.shift() => Some(Message::Redo),
                "z" => Some(Message::Undo),
                "y" => Some(Message::Redo),
                "c" => Some(Message::Copy),
                "s" => Some(Message::Save),
                _ => None,
            }
        }
        Key::Character(k) if modifiers.is_empty() => match k.to_ascii_lowercase().as_str() {
            "v" => Some(Message::Select(Tool::Select)),
            "c" => Some(Message::Select(Tool::Crop)),
            "r" => Some(Message::Select(Tool::Redact)),
            _ => None,
        },
        _ => None,
    }
}
fn core_event(event: Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat: false,
            ..
        }) => shortcuts(key, modifiers),
        Event::Window(window::Event::Opened { size, .. }) => Some(Message::Opened(id, size)),
        Event::Window(window::Event::Resized(s)) => Some(Message::Resize(s)),
        Event::Window(window::Event::Rescaled(scale)) => Some(Message::ScaleFactor(id, scale)),
        Event::Window(window::Event::Moved(p)) => Some(Message::Moved(p)),
        Event::Window(window::Event::CloseRequested) => Some(Message::Close),
        Event::Window(window::Event::Closed) => Some(Message::Closed(id)),
        Event::Window(window::Event::FileDropped(p)) => Some(Message::Dropped(p)),
        _ => None,
    }
}
fn routed_event(event: Event, status: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::DockPointer(position))
        }
        Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
        | Event::Window(window::Event::Unfocused) => Some(Message::ReleaseDock),
        e => core_event(e, status, id),
    }
}
fn events(state: &Editor) -> Subscription<Message> {
    if state.dragging_dock {
        iced::event::listen_with(routed_event)
    } else {
        iced::event::listen_with(core_event)
    }
}
fn native_view(s: &Editor, _: window::Id) -> Element<'_, Message> {
    s.view()
}

pub fn run(open: Option<PathBuf>) -> iced::Result {
    let theme_override = std::env::var("PENTAD_CAPTURE_THEME").ok().and_then(|v| {
        match v.to_ascii_lowercase().as_str() {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        }
    });
    iced::daemon(
        move || {
            let mut state = Editor::new();
            let win = state.replace_window();
            let load = open
                .clone()
                .map_or_else(Task::none, |p| state.start(Request::Path(p)));
            let cap = Task::perform(platform::capabilities(), Message::Probed);
            (state, Task::batch([win, cap, load]))
        },
        Editor::update,
        native_view,
    )
    .title(|s: &Editor, _| s.title())
    .subscription(events)
    .theme(move |_: &Editor, _| theme_override.clone())
    .font(GEIST)
    .default_font(FAMILY)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Editor {
        let mut e = Editor::new();
        e.install(
            Document::from_rgba(4, 4, vec![255; 64]).unwrap(),
            "fixture.png".into(),
        );
        e
    }
    #[test]
    fn stale_drag_cannot_modify_a_replacement_or_other_tool() {
        let mut e = fixture();
        let id = e.epoch;
        let rect = PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let _ = e.update(Message::Select(Tool::Redact));
        let _ = e.update(Message::Apply(id, Tool::Crop, rect));
        assert!(!e.doc.as_ref().unwrap().can_undo());
        let _ = e.update(Message::Apply(e.epoch, Tool::Redact, rect));
        assert!(e.doc.as_ref().unwrap().can_undo());
        let _ = e.update(Message::Undo);
        assert_eq!(e.doc.as_ref().unwrap().redactions().count(), 0);
        let _ = e.update(Message::Redo);
        assert_eq!(e.doc.as_ref().unwrap().redactions().count(), 1);
    }
    #[test]
    fn failed_or_cancelled_open_does_not_replace_unsaved_edits() {
        let mut e = fixture();
        let _ = e.update(Message::Apply(
            e.epoch,
            Tool::Crop,
            PixelRect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
        ));
        let _ = e.update(Message::Open);
        assert!(e.pending.is_some());
        let _ = e.update(Message::Cancel);
        assert!(e.dirty);
        let _ = e.update(Message::LoadDone(Ok(None)));
        let _ = e.update(Message::LoadDone(Err("bad image".into())));
        assert_eq!(e.doc.as_ref().unwrap().crop_bounds().width, 2);
        assert!(e.dirty);
    }
    #[test]
    fn acquisition_is_explicit_and_unavailable_mode_never_launches() {
        let mut e = fixture();
        e.capabilities = Some(Capabilities {
            portal: true,
            region: false,
            screen: false,
        });
        let _ = e.update(Message::Capture(CaptureMode::Region));
        assert!(e.busy.is_none());
        assert!(e.waiting_close.is_none());
    }
}
