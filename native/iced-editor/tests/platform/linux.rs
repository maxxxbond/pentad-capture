use super::*;
use crate::document::Document;
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::DirBuilderExt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
    },
};

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let path = env::temp_dir().join(token().unwrap());
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.file(name);
        fs::write(
            &path,
            format!("#!/bin/sh\nset -eu\ncd -- \"${{0%/*}}\"\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn png() -> Vec<u8> {
    Document::from_rgba(2, 1, vec![255, 0, 9, 255, 1, 2, 3, 255])
        .unwrap()
        .encode_png()
        .unwrap()
}
fn data(uri: &str) -> HashMap<String, OwnedValue> {
    HashMap::from([(
        "uri".into(),
        OwnedValue::try_from(Value::from(uri)).unwrap(),
    )])
}

#[test]
fn permissions_and_nonlocal_responses_are_terminal() {
    assert_eq!(
        path_from_response(1, data("file:///tmp/ino")),
        Err(CaptureError::Cancelled)
    );
    for code in [2, 3, u32::MAX] {
        assert_eq!(
            path_from_response(code, data("file:///tmp/ino")),
            Err(CaptureError::Denied)
        );
    }
    for invalid in [
        "https://example.test/a.png",
        "file://server/test.png",
        "file:///tmp/a?x",
        "file:///tmp/a#x",
        "file:///tmp/a%00.png",
        "file:relative",
    ] {
        assert_eq!(
            path_from_response(0, data(invalid)),
            Err(BAD_PORTAL),
            "{invalid}"
        );
    }
    assert_eq!(
        path_from_response(0, data("file:///tmp/a%20b.png")).unwrap(),
        Path::new("/tmp/a b.png")
    );
    assert_eq!(path_from_response(0, HashMap::new()), Err(BAD_PORTAL));
}

#[test]
fn snapshot_only_reads_bounded_regular_png_never_removes_original() {
    let tmp = Tmp::new();
    let source = tmp.file("source.png");
    let bytes = png();
    fs::write(&source, &bytes).unwrap();
    assert_eq!(read_portal_png(&source).unwrap(), bytes);
    assert_eq!(fs::read(&source).unwrap(), bytes);
    let link = tmp.file("linked.png");
    std::os::unix::fs::symlink(&source, &link).unwrap();
    assert!(read_portal_png(&link).is_err());
    assert!(read_portal_png(&tmp.0).is_err());
    fs::write(&source, b"not an image").unwrap();
    assert_eq!(read_portal_png(&source), Err(BAD_PNG));
    let mut huge = bytes.clone();
    huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    fs::write(&source, huge).unwrap();
    assert_eq!(read_portal_png(&source), Err(SIZE));
    let big = File::create(&source).unwrap();
    big.set_len(MAX_BYTES as u64 + 1).unwrap();
    assert_eq!(read_portal_png(&source), Err(SIZE));
    let mut clip = ClipboardOwner::default();
    assert!(clip.copy_rgba(2, 2, vec![0; 4]).is_err());
    assert!(
        clip.0.is_none(),
        "Never opened a host clipboard for an invalid payload"
    );
}

#[test]
fn only_the_fresh_unasked_picture_is_taken_away() {
    let tmp = Tmp::new();
    let now = std::time::SystemTime::now();
    let (old, new, link) = (tmp.file("old.png"), tmp.file("new.png"), tmp.file("link.png"));
    for path in [&old, &new] {
        fs::write(path, png()).unwrap();
    }
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(now - Duration::from_secs(60))
        .unwrap();
    std::os::unix::fs::symlink(&new, &link).unwrap();
    discard_portal_png(&old, now);
    discard_portal_png(&link, now);
    assert!(old.exists() && new.exists() && link.exists());
    discard_portal_png(&new, now);
    assert!(!new.exists());
}
#[test]
fn modes_require_protocols_tools_and_a_real_output() {
    let path = Some(PathBuf::from("/nonexistent"));
    let mut g = Globals::default();
    assert!(
        Native::from_evidence(&g, path.clone(), path.clone())
            .grim
            .is_none()
    );
    g.screencopy = true;
    g.shm = true;
    g.output = true;
    assert!(
        Native::from_evidence(&g, path.clone(), path.clone())
            .slurp
            .is_none()
    );
    assert!(
        Native::from_evidence(&g, path.clone(), path.clone())
            .grim
            .is_some()
    );
    g.layer_shell = true;
    assert!(
        Native::from_evidence(&g, path.clone(), path.clone())
            .slurp
            .is_none()
    );
    g.seat = true;
    g.compositor = true;
    assert!(
        Native::from_evidence(&g, path.clone(), None)
            .slurp
            .is_none()
    );
    assert!(
        Native::from_evidence(&g, None, path.clone())
            .slurp
            .is_none()
    );
    assert!(
        Native::from_evidence(&g, path.clone(), path)
            .slurp
            .is_some()
    );
}

#[tokio::test]
async fn native_region_logical_geometry_is_forwarded_without_rescaling_or_fallback() {
    let tmp = Tmp::new();
    let bytes = png();
    fs::write(tmp.file("image"), &bytes).unwrap();
    let slurp = tmp.script(
        "slurp",
        r#"[ "$1" = -f ] && [ "$2" = '%x,%y %wx%h' ] || exit 2
printf '%s\n' '-1250,23 750x500'"#,
    );
    let grim = tmp.script("grim", r#"printf '%s\n' "$@" > args; cat image"#);
    let native = Native {
        grim: Some(grim),
        slurp: Some(slurp),
    };
    assert_eq!(
        native_capture(CaptureMode::Region, &native).await.unwrap(),
        bytes
    );
    assert_eq!(
        fs::read_to_string(tmp.file("args")).unwrap(),
        "-t\npng\n-l\n1\n-g\n-1250,23 750x500\n-\n"
    );
    native_capture(CaptureMode::Screen, &native).await.unwrap();
    assert_eq!(
        fs::read_to_string(tmp.file("args")).unwrap(),
        "-t\npng\n-l\n1\n-\n"
    );
    fs::remove_file(tmp.file("args")).unwrap();
    tmp.script("slurp", "exit 1");
    assert_eq!(
        native_capture(CaptureMode::Region, &native).await,
        Err(CaptureError::Cancelled)
    );
    assert!(!tmp.file("args").exists());
    for bad in [
        "0,0 0x9",
        "4,8 16384x16384",
        "0,0 999999x1",
        "1,2 30x40;echo oops",
        "1,2 3x4\n5,6 7x8",
        "-65537,0 4x4",
    ] {
        assert_eq!(geometry(bad.as_bytes()), Err(BAD_AREA));
    }
    tmp.script("slurp", "printf '0,0 0x9\\n'");
    assert_eq!(
        native_capture(CaptureMode::Region, &native).await,
        Err(BAD_AREA)
    );
    tmp.script("slurp", "printf '%0100d' 1");
    assert_eq!(
        native_capture(CaptureMode::Region, &native).await,
        Err(BAD_AREA)
    );
    assert!(!tmp.file("args").exists());
    tmp.script("grim", "cat image; exit 2");
    assert!(native_capture(CaptureMode::Screen, &native).await.is_err());
    let slow = tmp.script("slow", "exec sleep 10");
    assert_eq!(
        bounded_run(&slow, &[], Duration::from_millis(100), true).await,
        Err(CaptureError::TimedOut)
    );
}

struct SessionChild(std::process::Child);
impl Drop for SessionChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[derive(Default)]
struct Control {
    mode: AtomicU32,
    count: AtomicU32,
    still: AtomicBool,
    closed: AtomicU32,
    version: AtomicU32,
}
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.portal.Error")]
enum FixtureError {
    Cancelled(String),
    NotAllowed(String),
}
struct Mock(Arc<Control>, String);
struct MockRequest(Arc<Control>);
#[zbus::interface(name = "org.freedesktop.portal.Request")]
impl MockRequest {
    fn close(&self) {
        self.0.closed.fetch_add(1, SeqCst);
    }
}
#[zbus::interface(name = "org.freedesktop.portal.Screenshot")]
impl Mock {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        self.0.version.load(SeqCst)
    }
    async fn screenshot(
        &self,
        parent: &str,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<OwnedObjectPath, FixtureError> {
        assert!(parent.is_empty());
        assert_eq!(
            bool::try_from(&options["interactive"]).unwrap(),
            !self.0.still.load(SeqCst)
        );
        let token = <&str>::try_from(&options["handle_token"]).unwrap();
        self.0.count.fetch_add(1, SeqCst);
        let sender = header.sender().unwrap();
        let path = format!(
            "{DESKTOP}/request/{}/{token}",
            sender.as_str()[1..].replace('.', "_")
        );
        conn.object_server()
            .at(path.as_str(), MockRequest(self.0.clone()))
            .await
            .unwrap();
        let mode = self.0.mode.load(SeqCst);
        if mode == 5 {
            return Err(FixtureError::Cancelled("user cancelled".into()));
        }
        if mode == 6 {
            return Err(FixtureError::NotAllowed("permission not granted".into()));
        }
        if mode < 3 {
            // Deliberately emit before returning, just like a fast real portal.
            conn.emit_signal(
                Some(sender.as_str()),
                path.as_str(),
                REQUEST,
                "Response",
                &(mode, data(&self.1)),
            )
            .await
            .unwrap();
        }
        if mode == 4 {
            return Ok(OwnedObjectPath::try_from("/wrong/handle").unwrap());
        }
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }
}

/// Requires `dbus-daemon`. Always launches a private broker. Never connects to the host bus or
/// consults DBUS_SESSION_BUS_ADDRESS, DISPLAY or a user's desktop portal.
#[tokio::test]
#[ignore = "requires opening a private Unix socket for dbus-daemon"]
async fn portal_real_private_broker() {
    let tmp = Tmp::new();
    let path = tmp.file("delivered image.png");
    let bytes = png();
    fs::write(&path, &bytes).unwrap();
    let mut daemon = SessionChild(
        std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nosyslog", "--print-address=1"])
            .arg(format!(
                "--address=unix:path={}",
                tmp.file("bus.sock").display()
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is required for Linux platform tests"),
    );
    let mut addr = String::new();
    BufReader::new(daemon.0.stdout.take().unwrap())
        .read_line(&mut addr)
        .unwrap();
    let addr = addr.trim_end();
    assert!(!addr.is_empty(), "private D-Bus broker did not start");
    let state = Arc::new(Control::default());
    state.version.store(2, SeqCst);
    let uri = url::Url::from_file_path(&path).unwrap().to_string();
    let _server = zbus::connection::Builder::address(addr)
        .unwrap()
        .name(SERVICE)
        .unwrap()
        .serve_at(DESKTOP, Mock(state.clone(), uri))
        .unwrap()
        .build()
        .await
        .unwrap();
    let client = zbus::connection::Builder::address(addr)
        .unwrap()
        .build()
        .await
        .unwrap();
    exercise_portal(client, &state, &path, &bytes).await;
}

/// The exact zbus calls, early D-Bus signal and cancellation handshake on isolated in-memory
/// peers; deterministic even on CI hosts where AF_UNIX and display access are forbidden.
#[tokio::test]
async fn portal_in_memory_dbus_early_response_cancel_deny_timeout_version_and_wrong_handle() {
    use zbus::connection::{Builder, socket::Channel};
    let tmp = Tmp::new();
    let path = tmp.file("selected pixels.png");
    let bytes = png();
    fs::write(&path, &bytes).unwrap();
    let uri = url::Url::from_file_path(&path).unwrap().to_string();
    let state = Arc::new(Control::default());
    state.version.store(2, SeqCst);
    let (a, b) = Channel::pair();
    let guid = zbus::Guid::generate();
    let _server = Builder::authenticated_socket(a, guid.clone())
        .unwrap()
        .p2p()
        .unique_name(":1.20")
        .unwrap()
        .name(SERVICE)
        .unwrap()
        .serve_at(DESKTOP, Mock(state.clone(), uri))
        .unwrap()
        .build()
        .await
        .unwrap();
    let client = Builder::authenticated_socket(b, guid)
        .unwrap()
        .p2p()
        .unique_name(":1.21")
        .unwrap()
        .build()
        .await
        .unwrap();
    exercise_portal(client, &state, &path, &bytes).await;
}
async fn exercise_portal(client: Connection, state: &Control, path: &Path, bytes: &[u8]) {
    let short = Duration::from_millis(1100);
    let p = portal_path(client.clone(), true, short).await.unwrap();
    assert_eq!(read_portal_png(&p).unwrap(), bytes);
    state.still.store(true, SeqCst);
    let p = portal_path(client.clone(), false, short).await.unwrap();
    assert_eq!(read_portal_png(&p).unwrap(), bytes);
    state.still.store(false, SeqCst);
    for (mode, err) in [
        (1, CaptureError::Cancelled),
        (2, CaptureError::Denied),
        (3, CaptureError::TimedOut),
        (4, BAD_PORTAL),
        (5, CaptureError::Cancelled),
        (6, CaptureError::Denied),
    ] {
        state.mode.store(mode, SeqCst);
        assert_eq!(portal_path(client.clone(), true, short).await, Err(err));
    }
    assert!(state.closed.load(SeqCst) >= 1, "timeout must request Close");
    state.version.store(1, SeqCst);
    assert_eq!(portal_path(client.clone(), true, short).await, Err(NO_PORTAL));
    assert_eq!(
        state.count.load(SeqCst),
        8,
        "v1, denial, timeout and cancellation must never retry"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn clipboard_accepts_only_rendered_pixels_keeps_owner_and_reports_rejection() {
    let mut doc = Document::from_rgba(2, 1, vec![255, 0, 9, 255, 1, 2, 3, 200]).unwrap();
    doc.redact(crate::document::PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    });
    let (w, h, rgba) = doc.render_rgba().unwrap();
    let copied = rgba.clone();
    let mut owner: Option<Vec<u8>> = None;
    publish_rgba(
        &mut owner,
        w,
        h,
        rgba,
        || Ok::<_, &str>(Vec::new()),
        |dest, image| {
            assert_eq!((image.width, image.height), (2, 1));
            *dest = image.bytes.into_owned();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(owner.as_deref(), Some(copied.as_slice()));
    assert_ne!(copied[..4], [255, 0, 9, 255]);
    let denied = publish_rgba(
        &mut owner,
        1,
        1,
        vec![0; 4],
        || panic!("would lose existing ownership"),
        |_, _| Err("denied"),
    );
    assert!(denied.unwrap_err().contains("denied"));
    assert_eq!(owner.as_deref(), Some(copied.as_slice()));
    let mut no_owner = None::<Vec<u8>>;
    assert!(
        publish_rgba(
            &mut no_owner,
            1,
            1,
            vec![0; 4],
            || Err("not available"),
            |_, _| panic!("never opened")
        )
        .is_err()
    );
    assert!(no_owner.is_none());
}

/// Opt-in actual inter-client paste on a private Xvfb display. The outer harness never opens
/// a display or clipboard; xvfb-run sets a fresh display AND Xauthority for the child process.
/// Run: cargo test --features platform --lib clipboard_private_x11_paste -- --ignored
#[tokio::test]
#[ignore = "requires xvfb-run, Xvfb, xauth, xclip and private Unix socket support"]
async fn clipboard_private_x11_paste() {
    const KEY: &str = "PENTAD_CAPTURE_TEST_PRIVATE_XAUTH_DIR";
    if let Some(dir) = env::var_os(KEY) {
        let authority = PathBuf::from(dir).join("authority");
        assert_eq!(
            env::var_os("XAUTHORITY").as_deref(),
            Some(authority.as_os_str()),
            "missing the isolated Xauthority; refusing to touch a clipboard"
        );
        assert!(authority.is_file());
        assert!(env::var("DISPLAY").is_ok_and(|d| d.starts_with(':')
            && d.len() > 1
            && d[1..].bytes().all(|n| n.is_ascii_digit())));
        assert!(env::var_os("WAYLAND_DISPLAY").is_none());
        let mut doc = Document::from_rgba(
            3,
            2,
            vec![
                255, 0, 1, 255, 0, 240, 2, 255, 4, 0, 220, 255, 8, 30, 7, 255, 71, 7, 62, 255, 10,
                5, 8, 255,
            ],
        )
        .unwrap();
        doc.crop(crate::document::PixelRect {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        });
        doc.redact(crate::document::PixelRect {
            x: 2,
            y: 0,
            width: 1,
            height: 1,
        });
        let (w, h, expected) = doc.render_rgba().unwrap();
        let mut owner = ClipboardOwner::default();
        owner.copy_rgba(w, h, expected.clone()).unwrap();
        // Independent selection client: not a read against our own arboard handle.
        let paste = timeout(
            Duration::from_secs(8),
            Command::new("xclip")
                .args(["-selection", "clipboard", "-target", "image/png", "-o"])
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("X11 selection timed out")
        .unwrap();
        assert!(
            paste.status.success(),
            "{}",
            String::from_utf8_lossy(&paste.stderr)
        );
        assert_eq!(
            Document::from_png_bytes(&paste.stdout)
                .unwrap()
                .render_rgba()
                .unwrap(),
            (w, h, expected)
        );
        drop(owner);
        return;
    }
    let tmp = Tmp::new();
    let authority = tmp.file("authority");
    File::create(&authority).unwrap();
    let out = timeout(
        Duration::from_secs(35),
        // GNU timeout owns a fresh process group: on a wedged helper, TERM then KILL
        // target the short-lived X server as well as xvfb-run (not our parent shell).
        Command::new("timeout")
            .args([
                "--kill-after=2s",
                "28s",
                "xvfb-run",
                "-a",
                "--server-args=-screen 0 640x480x24 -nolisten tcp",
                "-f",
            ])
            .arg(&authority)
            .arg(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "platform::linux::tests::clipboard_private_x11_paste",
                "--nocapture",
            ])
            .env(KEY, &tmp.0)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("XAUTHORITY")
            .env("XDG_SESSION_TYPE", "x11")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("temporary Xvfb timed out")
    .expect("install xvfb, xauth and xclip for this opt-in test");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Kwin {
    allowed: bool,
    short: bool,
}
#[zbus::interface(name = "org.kde.KWin.ScreenShot2")]
impl Kwin {
    async fn capture_workspace(
        &self,
        options: HashMap<String, OwnedValue>,
        pipe: zbus::zvariant::OwnedFd,
    ) -> zbus::fdo::Result<HashMap<&'static str, Value<'static>>> {
        if !self.allowed {
            return Err(zbus::fdo::Error::AccessDenied("not authorized".into()));
        }
        assert!(!bool::try_from(&options["include-cursor"]).unwrap());
        assert!(bool::try_from(&options["native-resolution"]).unwrap());
        // Blue, green, red, alpha; two pixels and four spare bytes in a row, larger than a pipe.
        let mut raw = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 9, 9].repeat(16_000);
        if self.short {
            raw.truncate(100_000);
        }
        std::thread::spawn(move || {
            use std::io::Write;
            let fd: std::os::fd::OwnedFd = pipe.into();
            File::from(fd).write_all(&raw).unwrap();
        });
        Ok(HashMap::from([
            ("type", "raw".into()),
            ("width", 2u32.into()),
            ("height", 16_000u32.into()),
            ("stride", 12u32.into()),
            ("format", 6u32.into()),
        ]))
    }
}
#[tokio::test]
async fn plasma_gives_the_desktop_without_the_pointer_or_leaves_it_to_the_portal() {
    for (allowed, short) in [(true, false), (true, true), (false, false)] {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        let guid = zbus::Guid::generate();
        let server = zbus::connection::Builder::unix_stream(a)
            .server(guid)
            .unwrap()
            .p2p()
            .serve_at("/org/kde/KWin/ScreenShot2", Kwin { allowed, short })
            .unwrap()
            .build();
        let client = zbus::connection::Builder::unix_stream(b).p2p().build();
        let (_server, client) = tokio::try_join!(server, client).unwrap();
        let picture = plasma_desktop(&client).await;
        assert_eq!(picture.is_some(), allowed && !short);
        if let Some(picture) = picture {
            let doc = Document::from_png_bytes(&picture).unwrap();
            assert_eq!(doc.original_size(), (2, 16_000));
            assert_eq!(doc.original_rgba()[..8], [3, 2, 1, 255, 6, 5, 4, 255]);
        }
    }
}
