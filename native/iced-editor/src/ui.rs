//! The opt-in desktop client. The stable Qt app and its CLI stay untouched.
mod appearance;
mod layers;
mod picker;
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
    Asked(Result<(), String>),
    PickerDrag(bool),
    Picked(PixelRect),
    PickerAll,
    PickerCancel,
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
            Self::Asked(_) => "Permission",
            Self::PickerDrag(_) | Self::Picked(_) | Self::PickerAll | Self::PickerCancel => "Area",
            Self::Close => "Close",
            Self::Confirm => "Confirm",
            Self::Cancel => "Cancel",
            Self::None => "Ready",
        })
    }
}
const CANCELLED: &str = "Capture cancelled";
const DENIED: &str = "Screenshots are not allowed for Pentad Capture. Allow them in the desktop's privacy settings, or use the desktop picker.";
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
    capturing: Option<CaptureMode>,
    /// A refused screenshot waits here while the desktop asks for permission.
    asking: Option<CaptureMode>,
    picker: Option<picker::Picker>,
    /// The editor window's size, kept while the full-screen area selection is open.
    editor_size: Option<Size>,
    /// Started for a screenshot: there is no editor window until there is a picture.
    shot_first: bool,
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
            capturing: None,
            asking: None,
            picker: None,
            editor_size: None,
            shot_first: false,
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
    fn open_picker(&mut self, doc: Document) -> Task<Message> {
        self.picker = Some(picker::Picker::new(doc));
        self.editor_size = Some(self.size);
        let (id, task) = window::open(window::Settings {
            size: self.size,
            fullscreen: true,
            decorations: false,
            exit_on_close_request: false,
            platform_specific: window_identity(),
            ..Default::default()
        });
        self.window = Some(id);
        self.preview_scale = 0.;
        task.map(|_| Message::None)
    }
    fn fit_picker(&mut self) {
        if let Some(p) = self.picker.as_mut() {
            p.fit(self.size, self.preview_scale);
        }
    }
    /// Leave the area selection, with the chosen pixels or with nothing.
    fn close_picker(&mut self, area: Option<PixelRect>) -> Task<Message> {
        let Some(picker) = self.picker.take() else {
            return Task::none();
        };
        if let Some(size) = self.editor_size.take() {
            self.size = size;
        }
        match area.map(|r| picker.cut(r)) {
            Some(Ok(doc)) => {
                self.install(doc, "Screenshot.png".into());
                self.dirty = true;
            }
            Some(Err(e)) => self.notice = Some(e),
            // Nothing was open before the shot, so there is nothing to go back to.
            None if self.shot_first => {
                return self.window.map_or_else(iced::exit, window::close);
            }
            None => (),
        }
        self.shot_first = false;
        let selection = self.window.take();
        let editor = self.replace_window();
        Task::batch([editor, selection.map_or_else(Task::none, window::close)])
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
            // The compositor's own tools select on the live desktop, so they win where they exist.
            CaptureMode::Area => c.portal && !c.region,
            CaptureMode::Desktop => c.portal && !c.screen,
        })
    }
    /// The direct way to select an area on this desktop.
    fn area_mode(&self) -> Option<CaptureMode> {
        [CaptureMode::Region, CaptureMode::Area]
            .into_iter()
            .find(|m| self.available(*m))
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
    fn capture_task(&mut self, mode: CaptureMode, window_closed: bool) -> Task<Message> {
        self.capturing = Some(mode);
        self.busy = Some(Busy::Capturing);
        // The desktop fades a closed window out. Wait for it, or it ends up in the picture.
        let fade = window_closed && matches!(mode, CaptureMode::Area | CaptureMode::Desktop);
        Task::perform(
            async move {
                if fade {
                    tokio::time::sleep(std::time::Duration::from_millis(260)).await;
                }
                let data = platform::capture(mode).await.map_err(|e| {
                    CaptureErrorText(match e {
                        CaptureError::Cancelled => CANCELLED.to_owned(),
                        CaptureError::Denied
                            if matches!(mode, CaptureMode::Area | CaptureMode::Desktop) =>
                        {
                            DENIED.to_owned()
                        }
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
                if self.window == Some(id) && self.picker.is_some() {
                    if let Some(message) = picker_event(event, id) {
                        let task = self.update(message);
                        self.fit_picker();
                        return task;
                    }
                } else if self.window == Some(id) {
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
            Message::Probed(c) => {
                self.capabilities = Some(c);
                if self.shot_first && self.window.is_none() && self.busy.is_none() {
                    if let Some(mode) = self.area_mode() {
                        return self.capture_task(mode, false);
                    }
                    self.shot_first = false;
                    self.notice = Some("This desktop does not offer screenshots to apps".into());
                    return self.replace_window();
                }
            }
            Message::Asked(res) => {
                let mode = self.asking.take();
                self.busy = None;
                self.notice = None;
                match (res, mode, self.window) {
                    (Ok(()), Some(mode), Some(id)) => {
                        self.waiting_close = Some(mode);
                        self.busy = Some(Busy::Capturing);
                        return window::close(id);
                    }
                    (Err(e), ..) => {
                        self.shot_first = false;
                        self.notice = Some(e);
                    }
                    _ => (),
                }
            }
            Message::PickerDrag(on) => {
                if let Some(p) = self.picker.as_mut() {
                    p.dragging = on;
                }
            }
            Message::Picked(r) => return self.close_picker(Some(r)),
            Message::PickerAll => {
                if let Some((width, height)) = self.picker.as_ref().map(|p| p.doc.original_size()) {
                    return self.close_picker(Some(PixelRect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    }));
                }
            }
            Message::PickerCancel => return self.close_picker(None),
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
                let scale =
                    window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale));
                if self.asking.is_none() {
                    return scale;
                }
                let ask = Task::perform(
                    async {
                        // The new window needs a moment to get the focus.
                        tokio::time::sleep(std::time::Duration::from_millis(450)).await;
                        platform::capture(CaptureMode::Desktop)
                            .await
                            .map(|_| ())
                            .map_err(|e| match e {
                                CaptureError::Denied | CaptureError::Cancelled => DENIED.to_owned(),
                                e => e.to_string(),
                            })
                    },
                    Message::Asked,
                );
                return Task::batch([scale, ask]);
            }
            Message::ScaleFactor(id, scale)
                if self.window == Some(id) && scale.is_finite() && scale > 0. =>
            {
                if self.preview_scale != scale {
                    self.preview_scale = scale;
                    self.bump();
                }
                self.fit_picker();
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
                    return self.capture_task(mode, true);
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
                let mode = self.capturing.take();
                match res {
                    Ok(d) if mode == Some(CaptureMode::Area) => return self.open_picker(d),
                    Ok(d) => {
                        self.install(d, "Screenshot.png".into());
                        self.dirty = true;
                    }
                    // GNOME asks for permission only on behalf of the window in front, and there is
                    // none during a shot. Put the editor in front once and let the desktop ask.
                    Err(e) if e.0 == DENIED && mode.is_some() => {
                        self.asking = mode;
                        self.busy = Some(Busy::Capturing);
                        self.notice =
                            Some("Allow screenshots, and you can select an area right away".into());
                        return self.replace_window();
                    }
                    Err(e) if self.shot_first && e.0 == CANCELLED => return iced::exit(),
                    Err(e) => self.notice = Some(e.0),
                }
                self.shot_first = false;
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
                CaptureMode::Region,
                "Select area",
                "Drag over the part you want",
            ),
            (
                CaptureMode::Area,
                "Select area",
                "Drag over the part you want",
            ),
            (
                CaptureMode::Screen,
                "Whole desktop",
                "Every display in one picture",
            ),
            (
                CaptureMode::Desktop,
                "Whole desktop",
                "Every display in one picture",
            ),
            (
                CaptureMode::Portal,
                "Desktop picker",
                "The chooser of your own desktop",
            ),
        ];
        if self.capabilities.is_none() {
            list = list.push(container(text("Checking…").size(13).style(muted)).padding([5, 8]));
        }
        // Only what works here: a row that can never be pressed explains nothing.
        for (m, name, hint) in labels {
            if !self.available(m) {
                continue;
            }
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
                .on_press(Message::Capture(m))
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
                        text_color: p.text,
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
                    text("Screenshots are unavailable here. Open a PNG instead.")
                        .style(muted)
                        .size(12),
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
        match &self.picker {
            Some(p) => picker::view(p),
            None => shell::view(self),
        }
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
/// While an area is being chosen, the editor's own shortcuts must not reach the old picture.
fn picker_event(event: Event, id: window::Id) -> Option<Message> {
    use keyboard::{Key, key::Named};
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => match key.as_ref() {
            Key::Named(Named::Escape) => Some(Message::PickerCancel),
            Key::Named(Named::Enter) => Some(Message::PickerAll),
            _ => None,
        },
        Event::Window(window::Event::CloseRequested) => Some(Message::PickerCancel),
        Event::Window(window::Event::Opened { size, .. }) => Some(Message::Opened(id, size)),
        Event::Window(window::Event::Resized(size)) => Some(Message::Resize(size)),
        Event::Window(window::Event::Rescaled(scale)) => Some(Message::ScaleFactor(id, scale)),
        Event::Window(window::Event::Closed) => Some(Message::Closed(id)),
        _ => None,
    }
}
fn native_events(event: Event, status: iced::event::Status, id: window::Id) -> Option<Message> {
    // Retain original event filter: don't wake the editor for ordinary cursor motion or
    // unrelated OS events. Route only actual commands by native window identity.
    let enter = matches!(
        &event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Enter),
            ..
        })
    );
    let wanted = enter || core_event(event.clone(), status, id).is_some();
    wanted.then(|| Message::NativeEvent(id, event, status))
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

pub fn run(open: Option<PathBuf>, area: bool) -> iced::Result {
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
            state.shot_first = area;
            let win = if area {
                Task::none()
            } else {
                state.replace_window()
            };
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
    fn portal_only() -> Editor {
        let mut e = Editor::new();
        e.window = Some(window::Id::unique());
        e.capabilities = Some(Capabilities {
            portal: true,
            region: false,
            screen: false,
        });
        e
    }
    fn desktop_picture() -> Document {
        Document::from_rgba(40, 20, vec![9; 40 * 20 * 4]).unwrap()
    }
    #[test]
    fn area_is_chosen_on_the_picture_and_only_that_part_reaches_the_editor() {
        let mut e = portal_only();
        assert_eq!(e.area_mode(), Some(CaptureMode::Area));
        let size = e.size;
        let _ = e.capture_task(CaptureMode::Area, true);
        let _ = e.update(Message::CaptureDone(Ok(desktop_picture())));
        assert!(e.picker.is_some() && e.doc.is_none());
        let selection = e.window;
        let _ = e.update(Message::Opened(selection.unwrap(), Size::new(1920., 1080.)));
        let _ = e.update(Message::Picked(PixelRect {
            x: 4,
            y: 2,
            width: 10,
            height: 6,
        }));
        assert!(e.picker.is_none() && e.dirty);
        assert_eq!(e.doc.as_ref().unwrap().original_size(), (10, 6));
        assert_eq!(e.size, size);
        assert!(e.window.is_some() && e.window != selection);
    }
    #[test]
    fn leaving_the_selection_keeps_the_picture_that_was_open() {
        let mut e = fixture();
        e.capabilities = portal_only().capabilities;
        let _ = e.capture_task(CaptureMode::Area, true);
        let _ = e.update(Message::CaptureDone(Ok(desktop_picture())));
        let _ = e.update(Message::PickerCancel);
        assert!(e.picker.is_none());
        assert_eq!(e.doc.as_ref().unwrap().original_size(), (4, 4));
    }
    #[test]
    fn a_refusal_lets_the_desktop_ask_once_from_an_open_window() {
        let mut e = portal_only();
        e.window = None;
        e.shot_first = true;
        let _ = e.capture_task(CaptureMode::Area, false);
        let _ = e.update(Message::CaptureDone(Err(CaptureErrorText(DENIED.into()))));
        assert_eq!(e.asking, Some(CaptureMode::Area));
        assert!(e.window.is_some());
        let mut allowed = portal_only();
        allowed.asking = e.asking;
        let _ = allowed.update(Message::Asked(Ok(())));
        assert_eq!(allowed.waiting_close, Some(CaptureMode::Area));
        let _ = e.update(Message::Asked(Err(DENIED.into())));
        assert!(e.asking.is_none() && e.waiting_close.is_none() && e.busy.is_none());
        assert_eq!(e.notice.as_deref(), Some(DENIED));
    }
    #[test]
    fn own_tools_of_the_compositor_win_over_the_still_picture() {
        let mut e = portal_only();
        e.capabilities = Some(Capabilities {
            portal: true,
            region: true,
            screen: true,
        });
        assert_eq!(e.area_mode(), Some(CaptureMode::Region));
        assert!(!e.available(CaptureMode::Area) && !e.available(CaptureMode::Desktop));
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
