//! Explicit acquisition only. A failed, denied or cancelled request never attempts a different
//! backend or an unselected capture mode. Plasma's own screenshot service is asked first there; when
//! it does not know this app, nothing was refused by the user and the portal asks them. No platform API is called merely to edit a file.
use std::{borrow::Cow, fmt};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureMode {
    /// Desktop permission/selection dialog; its available modes belong to the desktop.
    Portal,
    /// An explicitly selected logical rectangle (not an isolated window buffer).
    Region,
    /// All outputs, not the current monitor.
    Screen,
    /// One picture of the whole desktop from the portal, without the desktop's own chooser.
    /// The editor lets the user choose an area on it.
    Area,
    /// The same picture, kept whole.
    Desktop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub portal: bool,
    pub region: bool,
    pub screen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    Cancelled,
    Denied,
    TimedOut,
    Unavailable(&'static str),
    Invalid(&'static str),
    Failed(&'static str),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "Capture cancelled",
            Self::Denied => "The screenshot request was not granted",
            Self::TimedOut => "The screenshot request timed out",
            Self::Unavailable(s) | Self::Invalid(s) | Self::Failed(s) => s,
        })
    }
}
impl std::error::Error for CaptureError {}

const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
fn valid_dims(width: u32, height: u32) -> bool {
    (1..=MAX_DIM).contains(&width)
        && (1..=MAX_DIM).contains(&height)
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

/// The platform may request the pixels after the Copy button returns (X11/Wayland ownership).
/// Keep this handle alive for the lifetime of the editor. Do not construct one per click.
#[derive(Default)]
pub struct ClipboardOwner(Option<arboard::Clipboard>);

impl ClipboardOwner {
    pub fn copy_rgba(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
        publish_rgba(
            &mut self.0,
            width,
            height,
            rgba,
            arboard::Clipboard::new,
            |clipboard, image| clipboard.set_image(image),
        )
    }
}

impl ClipboardOwner {
    /// Explicit copy from a reviewed QR or OCR result. Acquisition never calls this itself.
    pub fn copy_text(&mut self, text: String) -> Result<(), String> {
        if text.len() > 1024 * 1024 {
            return Err("The selected text exceeds clipboard limits".into());
        }
        let clipboard = match &mut self.0 {
            Some(current) => current,
            None => self.0.insert(
                arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?,
            ),
        };
        clipboard
            .set_text(text)
            .map_err(|e| format!("Could not copy the selected text: {e}"))
    }
}

mod services;
#[cfg(feature = "gui")]
pub(crate) use services::local_render_lease;
pub use services::{
    QrCode, ToolCapabilities, display_decoded_text, recognize_text, scan_qr, tool_capabilities,
};

/// Separate owner/acceptance policy from the platform IO so that tests do not have to read or
/// disturb the user's clipboard. On rejection, keep any prior owner alive and propagate failure.
fn publish_rgba<C, E: fmt::Display>(
    owner: &mut Option<C>,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    open: impl FnOnce() -> Result<C, E>,
    set: impl FnOnce(&mut C, arboard::ImageData<'static>) -> Result<(), E>,
) -> Result<(), String> {
    if !valid_dims(width, height) || rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err("The edited image has invalid pixel dimensions".into());
    }
    let clipboard = match owner {
        Some(current) => current,
        None => owner.insert(open().map_err(|e| format!("Clipboard unavailable: {e}"))?),
    };
    set(
        clipboard,
        arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Owned(rgba),
        },
    )
    .map_err(|e| format!("Could not copy the edited image: {e}"))
}

#[cfg(not(target_os = "linux"))]
pub async fn capabilities() -> Capabilities {
    Capabilities::default()
}
#[cfg(not(target_os = "linux"))]
pub async fn capture(_: CaptureMode) -> Result<Vec<u8>, CaptureError> {
    Err(CaptureError::Unavailable(
        "Desktop capture is not available on this platform yet",
    ))
}
#[cfg(target_os = "linux")]
pub use linux::{capabilities, capture};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use futures_util::StreamExt;
    use std::{
        collections::HashMap,
        env,
        ffi::OsStr,
        fs::{File, OpenOptions},
        io::Read,
        os::{
            fd::AsFd,
            unix::fs::{OpenOptionsExt, PermissionsExt},
        },
        path::{Path, PathBuf},
        process::Stdio,
        time::{Duration, SystemTime},
    };
    use tokio::{
        io::{AsyncReadExt, Interest},
        process::Command,
        time::timeout,
    };
    use wayland_client::{
        Connection as Wayland, Dispatch, QueueHandle,
        protocol::{wl_callback, wl_registry},
    };
    use zbus::{
        Connection, Proxy,
        zvariant::{OwnedObjectPath, OwnedValue, Value},
    };

    const MAX_BYTES: usize = 400_000_000;
    const SHORT: Duration = Duration::from_secs(4);
    const INTERACTIVE: Duration = Duration::from_secs(120);
    const SERVICE: &str = "org.freedesktop.portal.Desktop";
    const DESKTOP: &str = "/org/freedesktop/portal/desktop";
    const SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
    const REQUEST: &str = "org.freedesktop.portal.Request";
    const NO_PORTAL: CaptureError = CaptureError::Unavailable(
        "Interactive Screenshot portal v2 is unavailable in this session",
    );
    const BAD_PORTAL: CaptureError =
        CaptureError::Invalid("The screenshot portal returned an invalid response");
    const BAD_PNG: CaptureError = CaptureError::Invalid("The capture is not a supported PNG image");
    const SIZE: CaptureError = CaptureError::Invalid("The capture exceeds the image size limits");
    const BAD_AREA: CaptureError =
        CaptureError::Invalid("The region chooser returned an invalid rectangle");

    fn portal_method_error(e: zbus::Error) -> CaptureError {
        if let zbus::Error::MethodError(name, _, _) = e {
            match name.as_str() {
                "org.freedesktop.portal.Error.Cancelled" => return CaptureError::Cancelled,
                "org.freedesktop.portal.Error.NotAllowed"
                | "org.freedesktop.DBus.Error.AccessDenied" => return CaptureError::Denied,
                _ => (),
            }
        }
        CaptureError::Failed("The screenshot request failed")
    }

    async fn session_bus() -> Result<Connection, CaptureError> {
        timeout(SHORT, Connection::session())
            .await
            .map_err(|_| NO_PORTAL)?
            .map_err(|_| NO_PORTAL)
    }
    /// The sender of Properties.Get's actual reply is the unique owner that reported this version.
    /// Bind subsequent calls and signals to it, not to an owner that replaces it during the request.
    async fn portal_owner(bus: &Connection) -> Result<String, CaptureError> {
        let msg = timeout(
            SHORT,
            bus.call_method(
                Some(SERVICE),
                DESKTOP,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(SCREENSHOT, "version"),
            ),
        )
        .await
        .map_err(|_| NO_PORTAL)?
        .map_err(|_| NO_PORTAL)?;
        let version: OwnedValue = msg.body().deserialize().map_err(|_| NO_PORTAL)?;
        if u32::try_from(version).unwrap_or(0) < 2 {
            return Err(NO_PORTAL);
        }
        msg.header()
            .sender()
            .map(ToString::to_string)
            .ok_or(NO_PORTAL)
    }
    fn token() -> Result<String, CaptureError> {
        let mut bytes = [0; 16];
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|_| CaptureError::Failed("Could not create a screenshot request"))?;
        Ok(format!("pentad_{:032x}", u128::from_be_bytes(bytes)))
    }
    struct Pending {
        conn: Connection,
        owner: String,
        path: String,
        open: bool,
    }
    /// Close if the Task is dropped (editor closed, timeout, etc). Closing the dedicated D-Bus
    /// connection also releases a request if the runtime is already shutting down.
    impl Drop for Pending {
        fn drop(&mut self) {
            if !self.open {
                return;
            }
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                let (conn, owner, path) =
                    (self.conn.clone(), self.owner.clone(), self.path.clone());
                rt.spawn(async move {
                    close(&conn, &owner, &path).await;
                });
            }
        }
    }
    async fn close(conn: &Connection, owner: &str, path: &str) {
        let _ = timeout(
            Duration::from_secs(1),
            conn.call_method(Some(owner), path, Some(REQUEST), "Close", &()),
        )
        .await;
    }
    fn path_from_response(
        code: u32,
        mut data: HashMap<String, OwnedValue>,
    ) -> Result<PathBuf, CaptureError> {
        match code {
            0 => (),
            1 => return Err(CaptureError::Cancelled),
            _ => return Err(CaptureError::Denied),
        }
        let uri =
            String::try_from(data.remove("uri").ok_or(BAD_PORTAL)?).map_err(|_| BAD_PORTAL)?;
        if uri.len() > 16 * 1024
            || !uri.starts_with("file://")
            || uri.as_bytes().iter().any(|b| b.is_ascii_control())
        {
            return Err(BAD_PORTAL);
        }
        let url = url::Url::parse(&uri).map_err(|_| BAD_PORTAL)?;
        if url.scheme() != "file"
            || !matches!(url.host_str(), None | Some("localhost"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(BAD_PORTAL);
        }
        let path = url.to_file_path().map_err(|()| BAD_PORTAL)?;
        use std::os::unix::ffi::OsStrExt;
        if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
            return Err(BAD_PORTAL);
        }
        Ok(path)
    }
    /// Tell the portal which app asks, so that its permission question and the desktop's privacy
    /// settings name Pentad Capture. Older portals do not have this; the question is then unnamed.
    async fn introduce(bus: &Connection) {
        let none: HashMap<&str, Value<'_>> = HashMap::new();
        let _ = timeout(
            SHORT,
            bus.call_method(
                Some(SERVICE),
                DESKTOP,
                Some("org.freedesktop.host.portal.Registry"),
                "Register",
                &("com.github.maxxxbond.PentadCaptureIced", none),
            ),
        )
        .await;
    }
    /// The whole desktop from Plasma's own screenshot service, without the pointer: the portal
    /// there always paints it into the picture. KWin answers only an app whose desktop file asks
    /// for it, so `None` means "use the portal".
    async fn plasma_desktop(bus: &Connection) -> Option<Vec<u8>> {
        const KWIN: &str = "org.kde.KWin.ScreenShot2";
        let (sender, mut pipe) = tokio::net::unix::pipe::pipe().ok()?;
        let sender = sender.into_blocking_fd().ok()?;
        let options = HashMap::from([
            ("include-cursor", Value::from(false)),
            ("native-resolution", Value::from(true)),
        ]);
        let reply = {
            let fd = zbus::zvariant::Fd::from(sender);
            timeout(
                SHORT,
                bus.call_method(
                    Some(KWIN),
                    "/org/kde/KWin/ScreenShot2",
                    Some(KWIN),
                    "CaptureWorkspace",
                    &(options, fd),
                ),
            )
            .await
            .ok()?
            .ok()?
            // Our end of the pipe closes here, so the picture ends when KWin closes its own.
        };
        let info: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
        let number = |key: &str| u32::try_from(info.get(key)?).ok();
        let (width, height) = (number("width")?, number("height")?);
        let (stride, format) = (number("stride")? as usize, number("format")?);
        let size = stride.checked_mul(height as usize)?;
        if !valid_dims(width, height) || stride < width as usize * 4 || size > MAX_BYTES {
            return None;
        }
        let mut raw = Vec::new();
        raw.try_reserve_exact(size).ok()?;
        timeout(
            Duration::from_secs(20),
            (&mut pipe).take(size as u64).read_to_end(&mut raw),
        )
        .await
        .ok()?
        .ok()?;
        if raw.len() != size {
            return None;
        }
        tokio::task::spawn_blocking(move || plasma_png(&raw, width, height, stride, format))
            .await
            .ok()?
    }
    /// KWin names the order of the bytes with a number of Qt's `QImage::Format`.
    fn plasma_png(
        raw: &[u8],
        width: u32,
        height: u32,
        stride: usize,
        format: u32,
    ) -> Option<Vec<u8>> {
        let order = match format {
            4..=6 if cfg!(target_endian = "little") => [2, 1, 0],
            16..=18 => [0, 1, 2],
            _ => return None,
        };
        // A desktop has nothing behind it, so its alpha says nothing.
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for row in raw.chunks_exact(stride) {
            for p in row[..width as usize * 4].chunks_exact(4) {
                rgb.extend(order.map(|i: usize| p[i]));
            }
        }
        let mut out = Vec::new();
        let mut png = png::Encoder::new(&mut out, width, height);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        png.set_compression(png::Compression::Fastest);
        let mut writer = png.write_header().ok()?;
        writer.write_image_data(&rgb).ok()?;
        writer.finish().ok()?;
        Some(out)
    }
    async fn portal_path(
        bus: Connection,
        interactive: bool,
        wait: Duration,
    ) -> Result<PathBuf, CaptureError> {
        let owner = portal_owner(&bus).await?;
        let sender = bus
            .unique_name()
            .ok_or(NO_PORTAL)?
            .as_str()
            .trim_start_matches(':')
            .replace('.', "_");
        let token = token()?;
        let prefix = format!("{DESKTOP}/request/{sender}/");
        let path = format!("{prefix}{token}");
        let req = Proxy::new(&bus, owner.as_str(), path.as_str(), REQUEST)
            .await
            .map_err(|_| NO_PORTAL)?;
        // Subscribe first: legitimate backends can answer before the method reply arrives.
        let mut signals = timeout(SHORT, req.receive_signal("Response"))
            .await
            .map_err(|_| NO_PORTAL)?
            .map_err(|_| NO_PORTAL)?;
        let mut pending = Pending {
            conn: bus.clone(),
            owner: owner.clone(),
            path: path.clone(),
            open: true,
        };
        let opts = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            ("interactive", Value::from(interactive)),
        ]);
        let msg = timeout(
            SHORT,
            bus.call_method(
                Some(owner.as_str()),
                DESKTOP,
                Some(SCREENSHOT),
                "Screenshot",
                &("", opts),
            ),
        )
        .await
        .map_err(|_| CaptureError::TimedOut)?
        .map_err(portal_method_error)?;
        let actual: OwnedObjectPath = msg.body().deserialize().map_err(|_| BAD_PORTAL)?;
        if actual.as_str() != path {
            if actual.as_str().starts_with(&prefix) {
                close(&bus, &owner, actual.as_str()).await;
            }
            return Err(BAD_PORTAL);
        }
        let signal = match timeout(wait, signals.next()).await {
            Ok(Some(msg)) => msg,
            Ok(None) => return Err(CaptureError::Failed("The screenshot portal disconnected")),
            Err(_) => {
                close(&bus, &owner, &path).await;
                pending.open = false;
                return Err(CaptureError::TimedOut);
            }
        };
        if signal.header().sender().map(|n| n.as_str()) != Some(owner.as_str()) {
            return Err(BAD_PORTAL);
        }
        let (code, data): (u32, HashMap<String, OwnedValue>) =
            signal.body().deserialize().map_err(|_| BAD_PORTAL)?;
        pending.open = false;
        path_from_response(code, data)
    }
    fn png_header(bytes: &[u8]) -> Result<(), CaptureError> {
        if bytes.len() < 24 || &bytes[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
            return Err(BAD_PNG);
        }
        let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        if !valid_dims(w, h) {
            return Err(SIZE);
        }
        Ok(())
    }
    /// Without the desktop's chooser nobody asked for a file, yet GNOME leaves a picture of the
    /// whole desktop in the user's folders for every request. Once it is read, take away exactly
    /// that one: a plain file of this user, written after the request began.
    fn discard_portal_png(path: &Path, asked: SystemTime) {
        use std::os::unix::fs::MetadataExt;
        let fresh = path.symlink_metadata().is_ok_and(|m| {
            m.is_file()
                && m.nlink() == 1
                && m.uid() == unsafe { libc::geteuid() }
                && m.modified()
                    .is_ok_and(|t| t + Duration::from_millis(50) >= asked)
        });
        if fresh {
            let _ = std::fs::remove_file(path);
        }
    }
    // Reading never deletes, renames, or modifies portal-owned files. O_NONBLOCK ensures a FIFO is rejected
    // without waiting for a writer. Inspect the opened FD, not a separate path stat (TOCTOU).
    fn read_portal_png(path: &Path) -> Result<Vec<u8>, CaptureError> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)
            .map_err(|_| CaptureError::Failed("Could not open the portal screenshot"))?;
        let meta = file.metadata().map_err(|_| BAD_PNG)?;
        if !meta.is_file() || meta.len() < 24 {
            return Err(BAD_PNG);
        }
        if meta.len() > MAX_BYTES as u64 {
            return Err(SIZE);
        }
        let mut header = [0; 24];
        file.read_exact(&mut header).map_err(|_| BAD_PNG)?;
        png_header(&header)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(meta.len() as usize)
            .map_err(|_| SIZE)?;
        bytes.extend_from_slice(&header);
        let mut buf = [0; 32768];
        loop {
            let n = file.read(&mut buf).map_err(|_| BAD_PNG)?;
            if n == 0 {
                break;
            }
            if bytes.len() + n > MAX_BYTES {
                return Err(SIZE);
            }
            bytes.try_reserve(n).map_err(|_| SIZE)?;
            bytes.extend_from_slice(&buf[..n]);
        }
        Ok(bytes) // Document decoder checks the complete PNG before it can replace the editor.
    }

    #[derive(Debug, Default)]
    struct Globals {
        done: bool,
        screencopy: bool,
        shm: bool,
        output: bool,
        layer_shell: bool,
        seat: bool,
        compositor: bool,
    }
    impl Dispatch<wl_registry::WlRegistry, ()> for Globals {
        fn event(
            s: &mut Self,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Wayland,
            _: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                interface, version, ..
            } = event
            {
                match interface.as_str() {
                    "zwlr_screencopy_manager_v1" if version >= 1 => s.screencopy = true,
                    "zwlr_layer_shell_v1" => s.layer_shell = true,
                    "wl_shm" => s.shm = true,
                    "wl_compositor" => s.compositor = true,
                    "wl_seat" => s.seat = true,
                    "wl_output" => s.output = true,
                    _ => (),
                }
            }
        }
    }
    impl Dispatch<wl_callback::WlCallback, ()> for Globals {
        fn event(
            s: &mut Self,
            _: &wl_callback::WlCallback,
            event: wl_callback::Event,
            _: &(),
            _: &Wayland,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, wl_callback::Event::Done { .. }) {
                s.done = true;
            }
        }
    }
    fn display_socket() -> Option<PathBuf> {
        if env::var_os("FLATPAK_ID").is_some()
            || Path::new("/.flatpak-info").exists()
            || env::var_os("WAYLAND_SOCKET").is_some()
            || env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("x11"))
        {
            return None;
        }
        let display = env::var_os("WAYLAND_DISPLAY")?;
        let display = Path::new(&display);
        if display.is_absolute() {
            return Some(display.to_path_buf());
        }
        if display.components().count() != 1 || display.file_name().is_none() {
            return None;
        }
        let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
        runtime.is_absolute().then(|| runtime.join(display))
    }
    // Registry and sync are the only requests here. No screenshot request, screencopy binding,
    // or shell/WM IPC. Do not consume an inherited WAYLAND_SOCKET reserved for the editor.
    async fn globals(path: &Path) -> Option<Globals> {
        let watched = tokio::net::UnixStream::connect(path).await.ok()?;
        // Tokio owns and registers the socket. Wayland reads an owned duplicate of that same
        // open file description, never an fd already registered with a second reactor.
        let socket =
            std::os::unix::net::UnixStream::from(watched.as_fd().try_clone_to_owned().ok()?);
        let conn = Wayland::from_socket(socket).ok()?;
        let mut queue = conn.new_event_queue::<Globals>();
        let qh = queue.handle();
        let display = conn.display();
        let _registry = display.get_registry(&qh, ());
        let _sync = display.sync(&qh, ());
        conn.flush().ok()?;
        let mut globals = Globals::default();
        loop {
            queue.dispatch_pending(&mut globals).ok()?;
            if globals.done {
                return Some(globals);
            }
            if let Some(reader) = queue.prepare_read() {
                watched.readable().await.ok()?;
                match watched.try_io(Interest::READABLE, || match reader.read() {
                    Ok(n) => Ok(n),
                    Err(wayland_client::backend::WaylandError::Io(e)) => Err(e),
                    Err(_) => Err(std::io::Error::other("Wayland registry disconnected")),
                }) {
                    Ok(_) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => (),
                    Err(_) => return None,
                }
            }
        }
    }
    fn program(name: &str) -> Option<PathBuf> {
        env::split_paths(&env::var_os("PATH")?)
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(|f| {
                f.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }
    #[derive(Default)]
    struct Native {
        grim: Option<PathBuf>,
        slurp: Option<PathBuf>,
    }
    impl Native {
        fn from_evidence(g: &Globals, grim: Option<PathBuf>, slurp: Option<PathBuf>) -> Self {
            if !g.screencopy || !g.shm || !g.output || grim.is_none() {
                return Self::default();
            }
            Self {
                grim,
                slurp: if g.layer_shell && g.compositor && g.seat {
                    slurp
                } else {
                    None
                },
            }
        }
        async fn probe() -> Self {
            let Some(path) = display_socket() else {
                return Self::default();
            };
            let Some(grim) = program("grim") else {
                return Self::default();
            };
            let Some(g) = timeout(Duration::from_millis(900), globals(&path))
                .await
                .ok()
                .flatten()
            else {
                return Self::default();
            };
            Self::from_evidence(&g, Some(grim), program("slurp"))
        }
    }
    fn geometry(bytes: &[u8]) -> Result<String, CaptureError> {
        let raw = std::str::from_utf8(bytes).map_err(|_| BAD_AREA)?;
        let raw = raw.strip_suffix('\n').unwrap_or(raw);
        if raw.len() > 96 {
            return Err(BAD_AREA);
        }
        let (origin, size) = raw.split_once(' ').ok_or(BAD_AREA)?;
        let (x, y) = origin.split_once(',').ok_or(BAD_AREA)?;
        let (w, h) = size.split_once('x').ok_or(BAD_AREA)?;
        let coord = |s: &str| -> Result<i32, CaptureError> {
            let digits = s.strip_prefix('-').unwrap_or(s);
            if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(BAD_AREA);
            }
            s.parse::<i32>()
                .ok()
                .filter(|n| n.unsigned_abs() <= 65536)
                .ok_or(BAD_AREA)
        };
        let dim = |s: &str| -> Result<u32, CaptureError> {
            if s.is_empty() || s.len() > 6 || !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(BAD_AREA);
            }
            s.parse::<u32>().map_err(|_| BAD_AREA)
        };
        let (x, y, w, h) = (coord(x)?, coord(y)?, dim(w)?, dim(h)?);
        if !valid_dims(w, h) {
            return Err(BAD_AREA);
        }
        // Forward compositor logical geometry exactly. Never rescale it using iced window DPI.
        Ok(format!("{x},{y} {w}x{h}"))
    }
    async fn bounded_run(
        exe: &Path,
        args: &[&OsStr],
        time: Duration,
        selector: bool,
    ) -> Result<Vec<u8>, CaptureError> {
        let limit = if selector { 96 } else { MAX_BYTES };
        let failure = CaptureError::Failed(if selector {
            "The region chooser failed"
        } else {
            "This compositor could not capture the selected image"
        });
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| failure.clone())?;
        let result = timeout(time, async {
            let mut pipe = child.stdout.take().ok_or_else(|| failure.clone())?;
            let mut output = Vec::new();
            let mut buf = vec![0u8; 32768];
            let mut header_checked = selector;
            loop {
                let n = pipe.read(&mut buf).await.map_err(|_| failure.clone())?;
                if n == 0 {
                    break;
                }
                if n > limit - output.len() {
                    return Err(if selector { BAD_AREA } else { SIZE });
                }
                output.try_reserve(n).map_err(|_| SIZE)?;
                output.extend_from_slice(&buf[..n]);
                if !header_checked && output.len() >= 24 {
                    png_header(&output)?;
                    header_checked = true;
                }
            }
            let status = child.wait().await.map_err(|_| failure.clone())?;
            if !status.success() {
                return Err(if selector && status.code() == Some(1) {
                    CaptureError::Cancelled
                } else {
                    failure.clone()
                });
            }
            if !header_checked {
                return Err(BAD_PNG);
            }
            Ok(output)
        })
        .await
        .unwrap_or(Err(CaptureError::TimedOut));
        if result.is_err() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        result
    }
    /// The look of Capture's own area selection: the rest of the screen dims, a white hairline
    /// goes round the part that is chosen, with its size beside it.
    const SELECT: [&str; 11] = [
        "-f",
        "%x,%y %wx%h",
        "-d",
        "-b",
        "00000069",
        "-s",
        "00000000",
        "-c",
        "ffffffff",
        "-w",
        "1",
    ];
    async fn native_capture(mode: CaptureMode, native: &Native) -> Result<Vec<u8>, CaptureError> {
        let grim = native.grim.as_deref().ok_or(CaptureError::Unavailable(
            "Native screen capture is unavailable in this session",
        ))?;
        let rect = match mode {
            CaptureMode::Region => {
                let slurp = native.slurp.as_deref().ok_or(CaptureError::Unavailable(
                    "Native region selection is unavailable in this session",
                ))?;
                let raw = bounded_run(slurp, &SELECT.map(OsStr::new), INTERACTIVE, true).await?;
                Some(geometry(&raw)?)
            }
            CaptureMode::Screen => None,
            CaptureMode::Portal | CaptureMode::Area | CaptureMode::Desktop => {
                return Err(CaptureError::Unavailable("Choose a native capture mode"));
            }
        };
        let mut args = vec![
            OsStr::new("-t"),
            OsStr::new("png"),
            OsStr::new("-l"),
            OsStr::new("1"),
        ];
        if let Some(ref r) = rect {
            args.extend([OsStr::new("-g"), OsStr::new(r)]);
        }
        args.push(OsStr::new("-"));
        bounded_run(grim, &args, Duration::from_secs(20), false).await
    }
    /// Query protocol capabilities only, never take a screenshot or claim a guaranteed mode for the portal chooser.
    pub async fn capabilities() -> Capabilities {
        let (portal, native) = tokio::join!(
            async {
                match session_bus().await {
                    Ok(bus) => portal_owner(&bus).await.is_ok(),
                    Err(_) => false,
                }
            },
            Native::probe()
        );
        Capabilities {
            portal,
            region: native.slurp.is_some(),
            screen: native.grim.is_some(),
        }
    }
    /// Transport-only capture: snapshot bounded PNG bytes into private memory. A successful
    /// transport is NOT a successful image load; the caller must decode using Document before
    /// replacing any current image. This keeps full decode to exactly one pass.
    pub async fn capture(mode: CaptureMode) -> Result<Vec<u8>, CaptureError> {
        match mode {
            CaptureMode::Portal | CaptureMode::Area | CaptureMode::Desktop => {
                let bus = session_bus().await?;
                let chooser = mode == CaptureMode::Portal;
                if !chooser && let Some(picture) = plasma_desktop(&bus).await {
                    return Ok(picture);
                }
                introduce(&bus).await;
                let asked = SystemTime::now();
                let p = portal_path(bus, chooser, INTERACTIVE).await?;
                tokio::task::spawn_blocking(move || {
                    let read = read_portal_png(&p);
                    if !chooser && read.is_ok() {
                        discard_portal_png(&p, asked);
                    }
                    read
                })
                .await
                .map_err(|_| CaptureError::Failed("Could not read the screenshot"))?
            }
            CaptureMode::Region | CaptureMode::Screen => {
                native_capture(mode, &Native::probe().await).await
            }
        }
    }
    #[cfg(test)]
    mod tests {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/platform/linux.rs"
        ));
    }
}
