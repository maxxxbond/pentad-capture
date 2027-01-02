//! The opt-in desktop client. The stable Qt app and its CLI stay untouched.
mod appearance;
mod layers;
#[cfg(all(test, feature = "proof"))]
mod proof;
mod services;
mod shell;
mod surface;

use crate::{
    annotation::{AnnotationKind, Cap, Geometry, LayerId, Style},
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
}
impl Tool {
    const ALL: [Self; 13] = [
        Self::Select,
        Self::Crop,
        Self::Brush,
        Self::Highlight,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Ellipse,
        Self::Text,
        Self::Step,
        Self::Redact,
        Self::Blur,
        Self::Spotlight,
    ];
    // Canonical key labels are shared by the visible dock, picker and dispatch.
    // Existing Pentad Shell defaults: V/C/B/H/L/A/R/O/T/X.
    fn shortcut(self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::Crop => "C",
            Self::Brush => "B",
            Self::Highlight => "H",
            Self::Line => "L",
            Self::Arrow => "A",
            Self::Rectangle => "R",
            Self::Ellipse => "O",
            Self::Text => "T",
            Self::Step => "N",
            Self::Redact => "X",
            Self::Blur => "P",
            Self::Spotlight => "F",
        }
    }
    fn kind(self) -> Option<AnnotationKind> {
        use AnnotationKind as A;
        Some(match self {
            Self::Select | Self::Crop => return None,
            Self::Redact => A::Redact,
            Self::Brush => A::Brush,
            Self::Highlight => A::Highlight,
            Self::Line => A::Line,
            Self::Arrow => A::Arrow,
            Self::Rectangle => A::Rectangle,
            Self::Ellipse => A::Ellipse,
            Self::Text => A::Text,
            Self::Step => A::Step,
            Self::Blur => A::Blur,
            Self::Spotlight => A::Spotlight,
        })
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Inspector {
    Color,
    Size,
    Caps,
}
#[derive(Clone)]
enum EditDialog {
    Rename(LayerId),
    NewText((f32, f32)),
    EditText(LayerId, (f32, f32)),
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
    Service(services::ServiceMessage),
    NativeEvent(window::Id, Event, iced::event::Status),
    Open,
    Dropped(PathBuf),
    ToggleCapture,
    Refresh,
    Probed(Capabilities),
    SystemTheme(iced::theme::Mode),
    Capture(CaptureMode),
    LoadDone(Result<Option<(Document, String)>, String>),
    CaptureDone(Result<Document, CaptureErrorText>),
    Select(Tool),
    Apply(u64, Tool, PixelRect),
    ResizeFrame(u64, PixelRect),
    Annotate(u64, Tool, Geometry),
    PickLayer(u64, Option<LayerId>),
    MoveLayerGeometry(u64, LayerId, Geometry),
    TextAt(u64, (f32, f32)),
    ToggleLayers,
    ToggleTools,
    ChooseLayer(LayerId),
    LayerVisible(LayerId),
    LayerLock(LayerId),
    LayerRename(LayerId),
    LayerRaise(LayerId, bool),
    LayerReorder(LayerId, usize),
    LayerDelete(LayerId),
    DeleteSelected,
    LayerEditText(LayerId),
    LayerInput(String),
    LayerConfirm,
    LayerCancel,
    ToggleInspector(Inspector),
    SetColor([u8; 4]),
    SetSize(u32),
    SetCap(bool, Cap),
    ToggleDash,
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
            Self::Service(_) => "Local image service",
            Self::NativeEvent(..) => "Native window event",
            Self::Open => "Open",
            Self::Dropped(_) => "Drop",
            Self::ToggleCapture => "Capture menu",
            Self::Refresh => "Refresh",
            Self::Probed(_) => "Capabilities",
            Self::SystemTheme(_) => "System theme",
            Self::Capture(_) => "Capture",
            Self::LoadDone(_) => "Load result",
            Self::CaptureDone(_) => "Capture result",
            Self::Select(_) => "Select",
            Self::Apply(..) => "Apply",
            Self::ResizeFrame(..) => "Resize selection",
            Self::Annotate(..) => "Annotate",
            Self::PickLayer(..) | Self::ChooseLayer(_) => "Select layer",
            Self::MoveLayerGeometry(..) => "Move layer",
            Self::TextAt(..) | Self::LayerEditText(_) => "Edit text",
            Self::ToggleLayers | Self::ToggleTools => "Panel",
            Self::LayerVisible(_)
            | Self::LayerLock(_)
            | Self::LayerRename(_)
            | Self::LayerRaise(..)
            | Self::LayerReorder(..)
            | Self::LayerDelete(_)
            | Self::DeleteSelected => "Layer command",
            Self::LayerInput(_) => "Text changed",
            Self::LayerConfirm | Self::LayerCancel => "Text dialog",
            Self::ToggleInspector(_)
            | Self::SetColor(_)
            | Self::SetSize(_)
            | Self::SetCap(..)
            | Self::ToggleDash => "Tool properties",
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
    system_theme: Option<Theme>,
    doc: Option<Document>,
    handle: Option<image::Handle>,
    name: String,
    tool: Tool,
    selected_layer: Option<LayerId>,
    draft_style: Style,
    highlight_style: Style,
    services: services::Services,
    layers_open: bool,
    tools_open: bool,
    inspector: Option<Inspector>,
    edit_dialog: Option<EditDialog>,
    edit_input: String,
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
/// Desktops find the launcher, icon and name of a window by this id, so it has
/// to stay the name of the installed `.desktop` file.
#[cfg(target_os = "linux")]
pub(crate) const APPLICATION_ID: &str = "com.github.maxxxbond.PentadCaptureIced";

pub(crate) fn window_identity() -> window::settings::PlatformSpecific {
    #[cfg(target_os = "linux")]
    return window::settings::PlatformSpecific {
        application_id: APPLICATION_ID.into(),
        ..Default::default()
    };
    #[cfg(not(target_os = "linux"))]
    window::settings::PlatformSpecific::default()
}

impl Editor {
    fn new() -> Self {
        Self {
            system_theme: None,
            doc: None,
            handle: None,
            name: String::new(),
            tool: Tool::Crop,
            selected_layer: None,
            draft_style: Style::default(),
            highlight_style: Style {
                color: [255, 241, 118, 255],
                stroke: 8.,
                ..Style::default()
            },
            services: services::Services::default(),
            layers_open: false,
            tools_open: false,
            inspector: None,
            edit_dialog: None,
            edit_input: String::new(),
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
            platform_specific: window_identity(),
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.window = Some(id);
        self.preview_scale = 0.; // Unknown until the native window reports its scale.
        task.map(|_| Message::None)
    }
    fn install(&mut self, doc: Document, name: String) {
        self.services.clear_results();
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
        self.selected_layer = None;
        self.draft_style = Style::default();
        self.highlight_style = Style {
            color: [255, 241, 118, 255],
            stroke: 8.,
            ..Style::default()
        };
        self.layers_open = false;
        self.tools_open = false;
        self.inspector = None;
        self.edit_dialog = None;
        self.edit_input.clear();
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
            && self.edit_dialog.is_none()
            && !self.services.modal()
            && !self.services.working()
    }
    fn selected(&self) -> Option<&crate::annotation::Layer> {
        self.doc.as_ref()?.layer(self.selected_layer?)
    }
    fn active_style(&self) -> Style {
        self.selected().map_or_else(
            || {
                if self.tool == Tool::Highlight {
                    self.highlight_style
                } else {
                    self.draft_style
                }
            },
            |l| l.style,
        )
    }
    fn active_kind(&self) -> Option<AnnotationKind> {
        self.selected().map(|l| l.kind).or_else(|| self.tool.kind())
    }
    fn annotation_style(&mut self, f: impl FnOnce(&mut Style)) {
        let mut style = self.active_style();
        f(&mut style);
        if let Some(id) = self.selected_layer {
            if self
                .doc
                .as_mut()
                .is_some_and(|d| d.set_layer_style(id, style))
            {
                self.changed();
            }
        } else {
            if self.tool == Tool::Highlight {
                self.highlight_style = style;
            } else {
                self.draft_style = style;
            }
            self.bump();
        }
    }
    fn choose_layer(&mut self, layer: Option<LayerId>) {
        self.selected_layer =
            layer.filter(|id| self.doc.as_ref().is_some_and(|d| d.layer(*id).is_some()));
        if self.selected_layer.is_some() {
            self.tool = Tool::Select;
        }
        self.inspector = None;
        self.bump();
    }
    fn enter_text(&mut self, dialog: EditDialog, value: String) -> Task<Message> {
        self.edit_dialog = Some(dialog);
        self.edit_input = value;
        self.tools_open = false;
        self.inspector = None;
        self.bump();
        iced::widget::operation::focus("capture-layer-input")
    }
    fn request(&mut self, req: Request) -> Task<Message> {
        if self.busy.is_some()
            || self.pending.is_some()
            || self.services.working()
            || (self.services.modal() && !matches!(req, Request::Close))
        {
            return Task::none();
        }
        if let Request::Capture(mode) = req {
            if !self.available(mode) {
                return Task::none();
            }
        }
        self.services.clear_results();
        self.capture_menu = false;
        self.tools_open = false;
        self.inspector = None;
        self.edit_dialog = None;
        self.edit_input.clear();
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
            Request::Close => self.window.map_or_else(Task::none, window::close),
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
        self.services.clear_results();
        if let Some(doc) = self.doc.as_ref() {
            if self.patch.as_ref().map(|p| p.rect) != Some(doc.crop_bounds()) {
                self.patch = surface::CropPatch::new(doc);
            }
        }
        if self
            .selected_layer
            .is_some_and(|id| self.doc.as_ref().is_none_or(|d| d.layer(id).is_none()))
        {
            self.selected_layer = None;
            self.inspector = None;
        }
        self.dirty = true;
        self.bump();
        self.cache.clear();
        self.notice = None;
    }
    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Service(event) => return services::update(self, event),
            Message::NativeEvent(id, event, status) => {
                if self.window == Some(id) {
                    let translated = if self.dragging_dock {
                        routed_event(event, status, id)
                    } else {
                        core_event(event, status, id)
                    };
                    if let Some(message) = translated {
                        return self.update(message);
                    }
                } else if services::pin_title(self, id).is_some() {
                    match event {
                        Event::Window(window::Event::CloseRequested) => {
                            return services::update(self, services::ServiceMessage::ClosePin(id));
                        }
                        Event::Window(window::Event::Closed) => {
                            return services::update(self, services::ServiceMessage::PinClosed(id));
                        }
                        _ => (),
                    }
                }
            }
            Message::Open
                if !self.capture_menu && !self.dragging_dock && self.edit_dialog.is_none() =>
            {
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
                if self.services.modal() {
                    return services::update(self, services::ServiceMessage::Dismiss);
                }
                if self.edit_dialog.is_some() {
                    self.edit_dialog = None;
                    self.edit_input.clear();
                    self.bump();
                    return Task::none();
                }
                if self.tools_open || self.inspector.is_some() {
                    self.tools_open = false;
                    self.inspector = None;
                    self.bump();
                    return Task::none();
                }
                self.pending = None;
                self.capture_menu = false;
                if self.dragging_dock {
                    self.dock = self.dock_before_drag.take();
                    self.dragging_dock = false;
                }
                self.bump();
            }
            Message::ToggleCapture
                if self.busy.is_none()
                    && self.pending.is_none()
                    && !self.dragging_dock
                    && !self.services.modal()
                    && !self.services.working() =>
            {
                self.capture_menu = !self.capture_menu;
                self.tools_open = false;
                self.inspector = None;
                self.bump();
            }
            Message::Refresh if self.busy.is_none() => {
                self.capabilities = None;
                return Task::batch([
                    Task::perform(platform::capabilities(), Message::Probed),
                    services::probe(),
                ]);
            }
            Message::Probed(c) => self.capabilities = Some(c),
            // On Wayland every new window reports no theme, and a screenshot opens
            // a new window, so keep the last theme the desktop did name.
            Message::SystemTheme(iced::theme::Mode::Light) => {
                self.system_theme = Some(Theme::Light);
            }
            Message::SystemTheme(iced::theme::Mode::Dark) => {
                self.system_theme = Some(Theme::Dark);
            }
            Message::SystemTheme(iced::theme::Mode::None) => {}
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
                if services::has_pins(self) {
                    // A pin owns only its edited pixels, not the original document. Main closes
                    // independently; keep the daemon and the clipboard owner until last pin closes.
                    self.services.clear_results();
                    self.doc = None;
                    self.handle = None;
                    self.patch = None;
                    self.cache.clear();
                    return Task::none();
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
                self.selected_layer = None;
                self.tools_open = false;
                self.inspector = None;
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
                        _ => false,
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
            Message::Annotate(epoch, tool, geom)
                if self.editable()
                    && !self.tools_open
                    && self.epoch == epoch
                    && self.tool == tool =>
            {
                if let Some(kind) = tool.kind() {
                    let style = if tool == Tool::Highlight {
                        self.highlight_style
                    } else {
                        self.draft_style
                    };
                    if let Some(d) = self.doc.as_mut() {
                        match d.add_layer(kind, geom, style) {
                            Ok(id) => {
                                // Keep the drawing tool active so repeated marks are fast.
                                self.selected_layer = None;
                                self.changed();
                                let _ = id;
                            }
                            Err(err) => self.notice = Some(err),
                        }
                    }
                }
            }
            Message::TextAt(epoch, at)
                if self.editable()
                    && !self.tools_open
                    && self.epoch == epoch
                    && self.tool == Tool::Text =>
            {
                return self.enter_text(EditDialog::NewText(at), String::new());
            }
            Message::PickLayer(epoch, layer)
                if self.editable() && self.epoch == epoch && self.tool == Tool::Select =>
            {
                self.choose_layer(layer)
            }
            Message::MoveLayerGeometry(epoch, layer, geometry)
                if self.editable() && self.epoch == epoch && self.tool == Tool::Select =>
            {
                if self
                    .doc
                    .as_mut()
                    .is_some_and(|d| d.set_layer_geometry(layer, geometry))
                {
                    self.selected_layer = Some(layer);
                    self.changed();
                }
            }
            Message::ToggleLayers if self.editable() => {
                self.layers_open = !self.layers_open;
                self.tools_open = false;
                self.bump();
            }
            Message::ToggleTools if self.editable() => {
                self.tools_open = !self.tools_open;
                self.inspector = None;
                self.bump();
            }
            Message::ChooseLayer(id) if self.editable() => self.choose_layer(Some(id)),
            Message::LayerVisible(id) if self.editable() => {
                let v = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.layer(id))
                    .map(|l| !l.visible);
                if let Some(v) = v
                    && self
                        .doc
                        .as_mut()
                        .is_some_and(|d| d.set_layer_visible(id, v))
                {
                    self.changed();
                }
            }
            Message::LayerLock(id) if self.editable() => {
                let v = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.layer(id))
                    .map(|l| !l.locked);
                if let Some(v) = v
                    && self.doc.as_mut().is_some_and(|d| d.set_layer_locked(id, v))
                {
                    self.changed();
                }
            }
            Message::LayerRename(id) if self.editable() => {
                if let Some(layer) = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.layer(id))
                    .filter(|l| !l.locked)
                {
                    let name = layer.name.clone();
                    return self.enter_text(EditDialog::Rename(id), name);
                }
            }
            Message::LayerEditText(id) if self.editable() => {
                if let Some(layer) = self
                    .doc
                    .as_ref()
                    .and_then(|d| d.layer(id))
                    .filter(|l| !l.locked)
                    && let Geometry::Text { position, value } = &layer.geometry
                {
                    let (p, v) = (*position, value.clone());
                    return self.enter_text(EditDialog::EditText(id, p), v);
                }
            }
            Message::LayerReorder(id, index) if self.editable() => {
                if self.doc.as_mut().is_some_and(|d| d.move_layer(id, index)) {
                    self.changed();
                }
            }
            Message::LayerRaise(id, raise) if self.editable() => {
                if let Some(d) = self.doc.as_mut() {
                    let n = d.layers().len();
                    if let Some(i) = d.layers().iter().position(|l| l.id == id) {
                        let j = if raise {
                            (i + 1).min(n - 1)
                        } else {
                            i.saturating_sub(1)
                        };
                        if i != j && d.move_layer(id, j) {
                            self.changed();
                        }
                    }
                }
            }
            Message::LayerDelete(id) if self.editable() => {
                if self.doc.as_mut().is_some_and(|d| d.delete_layer(id)) {
                    self.changed();
                }
            }
            Message::DeleteSelected if self.editable() => {
                if let Some(id) = self.selected_layer
                    && self.doc.as_mut().is_some_and(|d| d.delete_layer(id))
                {
                    self.changed();
                }
            }
            Message::LayerInput(s) if self.edit_dialog.is_some() => {
                let max = if matches!(self.edit_dialog, Some(EditDialog::Rename(_))) {
                    64
                } else {
                    4096
                };
                self.edit_input = s.chars().take(max).collect();
            }
            Message::LayerCancel => {
                self.edit_dialog = None;
                self.edit_input.clear();
                self.bump();
            }
            Message::LayerConfirm => {
                if let Some(dialog) = self.edit_dialog.take() {
                    let value = std::mem::take(&mut self.edit_input);
                    let mut accepted = false;
                    if let Some(d) = self.doc.as_mut() {
                        match dialog {
                            EditDialog::Rename(id) => accepted = d.set_layer_name(id, value.trim()),
                            EditDialog::NewText(position) => {
                                if !value.trim().is_empty() {
                                    match d.add_layer(
                                        AnnotationKind::Text,
                                        Geometry::Text { position, value },
                                        self.draft_style,
                                    ) {
                                        Ok(_) => accepted = true,
                                        Err(err) => self.notice = Some(err),
                                    }
                                }
                            }
                            EditDialog::EditText(id, position) => {
                                if !value.trim().is_empty() {
                                    accepted = d
                                        .set_layer_geometry(id, Geometry::Text { position, value });
                                }
                            }
                        }
                    }
                    if accepted {
                        self.changed();
                    } else {
                        self.bump();
                    }
                }
            }
            Message::ToggleInspector(section) if self.editable() => {
                self.inspector = if self.inspector == Some(section) {
                    None
                } else {
                    Some(section)
                };
                self.tools_open = false;
            }
            Message::SetColor(c) if self.editable() => {
                self.annotation_style(|s| s.color = c);
                self.inspector = None;
            }
            Message::SetSize(n) if self.editable() => {
                let kind = self.active_kind();
                self.annotation_style(|s| match kind {
                    Some(AnnotationKind::Text | AnnotationKind::Step) => s.font_size = n as f32,
                    Some(AnnotationKind::Blur) => s.block = n,
                    _ => s.stroke = n as f32,
                });
                self.inspector = None;
            }
            Message::SetCap(start, c) if self.editable() => {
                self.annotation_style(|s| if start { s.start = c } else { s.end = c })
            }
            Message::ToggleDash if self.editable() => {
                self.annotation_style(|s| s.dashed = !s.dashed)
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
        Key::Named(Named::Delete | Named::Backspace) if modifiers.is_empty() => {
            Some(Message::DeleteSelected)
        }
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
        Key::Character(k) if modifiers.is_empty() => {
            if k.eq_ignore_ascii_case("K") {
                Some(Message::ToggleLayers)
            } else if k.eq_ignore_ascii_case("M") {
                Some(Message::ToggleTools)
            } else {
                Tool::ALL
                    .into_iter()
                    .find(|t| k.eq_ignore_ascii_case(t.shortcut()))
                    .map(Message::Select)
            }
        }
        _ => None,
    }
}
fn core_event(event: Event, status: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat: false,
            ..
        }) if status == iced::event::Status::Ignored
            || matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) =>
        {
            shortcuts(key, modifiers)
        }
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
fn native_events(event: Event, status: iced::event::Status, id: window::Id) -> Option<Message> {
    // Retain original event filter: don't wake the editor for ordinary cursor motion or
    // unrelated OS events. Route only actual commands by native window identity.
    core_event(event.clone(), status, id).map(|_| Message::NativeEvent(id, event, status))
}
fn native_drag_events(
    event: Event,
    status: iced::event::Status,
    id: window::Id,
) -> Option<Message> {
    routed_event(event.clone(), status, id).map(|_| Message::NativeEvent(id, event, status))
}
fn events(state: &Editor) -> Subscription<Message> {
    let input = if state.dragging_dock {
        iced::event::listen_with(native_drag_events)
    } else {
        iced::event::listen_with(native_events)
    };
    Subscription::batch([
        input,
        iced::system::theme_changes().map(Message::SystemTheme),
    ])
}
fn native_view(s: &Editor, id: window::Id) -> Element<'_, Message> {
    services::pin_view(s, id).unwrap_or_else(|| s.view())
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
            let theme = iced::system::theme().map(Message::SystemTheme);
            (
                state,
                Task::batch([win, cap, load, theme, services::probe()]),
            )
        },
        Editor::update,
        native_view,
    )
    .title(|s: &Editor, id| services::pin_title(s, id).unwrap_or_else(|| s.title()))
    .subscription(events)
    .theme(move |s: &Editor, _| theme_override.clone().or_else(|| s.system_theme.clone()))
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
    fn a_new_window_without_a_theme_keeps_the_desktop_theme() {
        use iced::theme::Mode;
        let mut e = fixture();
        let _ = e.update(Message::SystemTheme(Mode::Dark));
        let _ = e.update(Message::SystemTheme(Mode::None));
        assert_eq!(e.system_theme, Some(Theme::Dark));
        let _ = e.update(Message::SystemTheme(Mode::Light));
        assert_eq!(e.system_theme, Some(Theme::Light));
    }
    #[test]
    fn native_event_filter_ignores_hover_and_keeps_window_identity() {
        let id = window::Id::unique();
        let status = iced::event::Status::Ignored;
        let motion = Event::Mouse(iced::mouse::Event::CursorMoved {
            position: Point::new(12., 17.),
        });
        assert!(native_events(motion.clone(), status, id).is_none());
        assert!(
            matches!(native_drag_events(motion,status,id),Some(Message::NativeEvent(i,_,_)) if i==id)
        );
        assert!(
            matches!(native_events(Event::Window(window::Event::CloseRequested),status,id),Some(Message::NativeEvent(i,Event::Window(window::Event::CloseRequested),_)) if i==id)
        );
        assert!(
            matches!(native_events(Event::Window(window::Event::Rescaled(1.5)),status,id),Some(Message::NativeEvent(i,_,_)) if i==id)
        );
        assert!(
            matches!(native_drag_events(Event::Window(window::Event::Unfocused),status,id),Some(Message::NativeEvent(i,_,_)) if i==id)
        );
    }
    #[test]
    fn every_visible_tool_key_dispatches_the_shell_compatible_action() {
        use std::collections::BTreeSet;
        let mut keys = BTreeSet::new();
        for tool in Tool::ALL {
            let key = tool.shortcut();
            assert!(keys.insert(key), "duplicate shortcut {key}");
            assert!(
                matches!(shortcuts(keyboard::Key::Character(key.to_ascii_lowercase().into()),keyboard::Modifiers::empty()),Some(Message::Select(t)) if t == tool)
            );
        }
        assert_eq!(Tool::Redact.shortcut(), "X");
        assert_eq!(Tool::Rectangle.shortcut(), "R");
        assert!(matches!(
            shortcuts(
                keyboard::Key::Character("k".into()),
                keyboard::Modifiers::empty()
            ),
            Some(Message::ToggleLayers)
        ));
        assert!(matches!(
            shortcuts(
                keyboard::Key::Character("m".into()),
                keyboard::Modifiers::empty()
            ),
            Some(Message::ToggleTools)
        ));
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
