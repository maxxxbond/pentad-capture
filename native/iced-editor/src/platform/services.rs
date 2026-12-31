//! Explicit local utilities. A decoder gets only the current, fully rendered edited image.
//! No result causes a launch, request, network lookup, clipboard write or other side effect.
use crate::document::{Document, PixelRect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolCapabilities {
    pub qr: bool,
    pub ocr: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct QrCode {
    pub text: String,
    /// Raw binary payload is presented as explicitly labeled Base64, not decoded text.
    pub binary: bool,
    /// Half-open coordinates of a verified polygon's bounding box in edited-image pixels.
    pub bounds: Option<PixelRect>,
}

impl std::fmt::Debug for QrCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrCode")
            .field("text_bytes", &self.text.len())
            .field("binary", &self.binary)
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}
impl QrCode {
    pub fn display_text(&self) -> String {
        display_decoded_text(&self.text)
    }
}

/// Don't hide bidi, zero-width or control characters in displayed untrusted payloads. Raw text
/// remains available for an explicit, informed Copy. Display QR/OCR results as plain text only.
pub fn display_decoded_text(text: &str) -> String {
    let mut safe = String::new();
    for c in text.chars() {
        use unicode_general_category::{GeneralCategory, get_general_category};
        let unsafe_to_hide = matches!(
            get_general_category(c),
            GeneralCategory::Format
                | GeneralCategory::Control
                | GeneralCategory::LineSeparator
                | GeneralCategory::ParagraphSeparator
        );
        if unsafe_to_hide && c != '\n' && c != '\t' {
            use std::fmt::Write;
            let _ = write!(&mut safe, "\\u{{{:04x}}}", u32::from(c));
        } else {
            safe.push(c);
        }
    }
    safe
}

// A cancelled async task cannot interrupt an already running blocking renderer. Keep its
// lease in the blocking worker (not the cancelled future), so repeated clicks cannot queue
// unlimited 4K full-image renders. This is intentionally a fail-fast, single-slot gate.
static LOCAL_RENDER_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(crate) struct LocalRenderLease;
impl Drop for LocalRenderLease {
    fn drop(&mut self) {
        LOCAL_RENDER_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}
pub(crate) fn local_render_lease() -> Result<LocalRenderLease, String> {
    use std::sync::atomic::Ordering;
    LOCAL_RENDER_RUNNING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map(|_| LocalRenderLease)
        .map_err(|_| "Previous local image job is finishing; try again".to_owned())
}

#[cfg(not(target_os = "linux"))]
pub async fn tool_capabilities() -> ToolCapabilities {
    ToolCapabilities::default()
}
#[cfg(not(target_os = "linux"))]
pub async fn scan_qr(_: Document) -> Result<Vec<QrCode>, String> {
    Err("QR decoder integration is not available on this platform yet".into())
}
#[cfg(not(target_os = "linux"))]
pub async fn recognize_text(_: Document) -> Result<String, String> {
    Err("OCR integration is not available on this platform yet".into())
}
#[cfg(target_os = "linux")]
pub use linux::{recognize_text, scan_qr, tool_capabilities};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        env, fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        process::Stdio,
        time::Duration,
    };
    use tempfile::TempDir;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        process::{Child, Command},
        time::timeout,
    };

    const MAX_REPLY: usize = 2 * 1024 * 1024;
    const MAX_LIST: usize = 512 * 1024;
    const MAX_QR_TEXT: usize = 8192;
    const MAX_QR_CODES: usize = 64;
    const MAX_QR_TOTAL: usize = 128 * 1024;
    const MAX_OCR_TEXT: usize = 256 * 1024;
    const BAD_QR: &str = "Invalid QR decoder result";
    const BAD_OCR: &str = "The OCR tool did not return valid text";
    const NO_QR: &str = "QR scanning requires compatible Pentad Tools with local ZBar.";
    const NO_OCR: &str = "OCR requires compatible Pentad Tools with local Tesseract.";

    // In a sandbox, do not invoke host tools or construct flatpak-spawn --host commands. No
    // helper launches in a Flatpak until its bundled local helpers have their own integration.
    fn helpers_allowed() -> bool {
        env::var_os("FLATPAK_ID").is_none() && !Path::new("/.flatpak-info").exists()
    }
    fn helper(name: &str) -> Option<PathBuf> {
        if !helpers_allowed() {
            return None;
        }
        env::split_paths(&env::var_os("PATH")?)
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(|f| {
                f.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }
    // The local Tools runner handles SIGTERM, including its own Tesseract process/session.
    // Give that cleanup a bounded grace period before killing any remaining helper process.
    struct Running(Option<Child>);
    async fn terminate(mut child: Child) {
        if let Some(pid) = child.id() {
            // SAFETY: this is our directly spawned, not-yet-reaped child, and process_group(0)
            // reserved its own group. Only the helper group is signalled, never the editor.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
        }
        if timeout(Duration::from_secs(3), child.wait()).await.is_err() {
            if let Some(pid) = child.id() {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
    impl Drop for Running {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                // kill_on_drop closes the leader if the runtime is already shutting down.
                if let Ok(rt) = tokio::runtime::Handle::try_current() {
                    rt.spawn(terminate(child));
                } else {
                    let _ = child.start_kill();
                }
            }
        }
    }
    /// No shell command, stderr not surfaced (it may contain private filenames or decoder
    /// contents), bounded output while reading, bounded wall time, closed stdin after payload.
    async fn runner(
        program: &Path,
        args: &[&std::ffi::OsStr],
        cwd: &Path,
        input: Option<Vec<u8>>,
        limit: usize,
        time: Duration,
    ) -> Result<(Option<i32>, Vec<u8>), String> {
        let proc = Command::new(program)
            .args(args)
            .current_dir(cwd)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Could not start the local image helper".to_owned())?;
        let mut job = Running(Some(proc));
        let child = job.0.as_mut().unwrap();
        let mut pipe = child.stdout.take().ok_or("Missing helper output pipe")?;
        let mut inbox = child.stdin.take();
        let result = timeout(time, async {
            let write = async {
                if let Some(payload) = input {
                    let mut stdin = inbox.take().ok_or("Missing helper input pipe")?;
                    stdin
                        .write_all(&payload)
                        .await
                        .map_err(|_| "The image helper did not accept its request")?;
                    stdin
                        .shutdown()
                        .await
                        .map_err(|_| "The image helper did not accept its request")?;
                }
                Ok::<(), &'static str>(())
            };
            let read = async {
                let mut bytes = Vec::new();
                let mut buf = [0; 8192];
                loop {
                    let n = pipe
                        .read(&mut buf)
                        .await
                        .map_err(|_| "Could not read the image helper result")?;
                    if n == 0 {
                        break;
                    }
                    if n > limit - bytes.len() {
                        return Err("The image helper result exceeds limits");
                    }
                    bytes
                        .try_reserve(n)
                        .map_err(|_| "The image helper result exceeds limits")?;
                    bytes.extend_from_slice(&buf[..n]);
                }
                Ok::<_, &'static str>(bytes)
            };
            let (_, bytes) = tokio::try_join!(write, read)?;
            let status = child
                .wait()
                .await
                .map_err(|_| "Could not finish the image helper")?;
            Ok::<_, &'static str>((status.code(), bytes))
        })
        .await
        .unwrap_or(Err("The image helper timed out"));
        drop(inbox);
        drop(pipe);
        if result.is_err() {
            if let Some(child) = job.0.take() {
                terminate(child).await;
            }
        } else {
            job.0.take();
        }
        result.map_err(str::to_owned)
    }
    fn private_dir() -> Result<TempDir, String> {
        tempfile::Builder::new()
            .prefix("pentad-capture-local-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|_| "Could not create a private image helper directory".into())
    }
    struct Snapshot {
        dir: TempDir,
        path: PathBuf,
        width: u32,
        height: u32,
    }
    async fn snapshot(
        document: Document,
        lease: Option<LocalRenderLease>,
    ) -> Result<Snapshot, String> {
        tokio::task::spawn_blocking(move || {
            let _lease = lease;

            let dir = private_dir()?;
            let crop = document.crop_bounds();
            let path = dir.path().join("edited.png");
            document.save_png_no_overwrite(&path).map_err(|_| {
                "Could not prepare the edited image for the local helper".to_owned()
            })?;
            Ok(Snapshot {
                dir,
                path,
                width: crop.width,
                height: crop.height,
            })
        })
        .await
        .map_err(|_| "The edited image helper stopped".to_owned())?
    }
    fn checked_bounds(raw: &serde_json::Value, width: u32, height: u32) -> Option<PixelRect> {
        let values = raw.as_array()?;
        let [x1, y1, x2, y2] = values.as_slice() else {
            return None;
        };
        let coordinate = |v: &serde_json::Value| -> Option<u32> { u32::try_from(v.as_u64()?).ok() };
        let (x1, y1, x2, y2) = (
            coordinate(x1)?,
            coordinate(y1)?,
            coordinate(x2)?,
            coordinate(y2)?,
        );
        if x1 >= x2 || y1 >= y2 || x2 > width || y2 > height {
            return None;
        }
        Some(PixelRect {
            x: x1,
            y: y1,
            width: x2 - x1,
            height: y2 - y1,
        })
    }
    fn parse_qr_result(
        status: Option<i32>,
        raw: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<QrCode>, String> {
        if raw.len() > MAX_REPLY || status != Some(0) {
            return Err("The local QR tool failed".into());
        }
        let result: serde_json::Value =
            serde_json::from_slice(raw).map_err(|_| BAD_QR.to_owned())?;
        if result.get("ok").and_then(|v| v.as_bool()) != Some(true)
            || result.get("cancelled").and_then(|v| v.as_bool()) == Some(true)
            || !result
                .get("outputs")
                .and_then(|v| v.as_array())
                .is_some_and(|v| v.is_empty())
        {
            return Err(BAD_QR.into());
        }
        match result.get("truncated").and_then(|v| v.as_bool()) {
            Some(true) => return Err("Too many codes to verify; scan a smaller region".into()),
            Some(false) => (),
            None => return Err(BAD_QR.into()),
        }
        let codes = result
            .get("codes")
            .and_then(|v| v.as_array())
            .ok_or(BAD_QR)?;
        if codes.len() > MAX_QR_CODES {
            return Err(BAD_QR.into());
        }
        let mut total = 0;
        let mut parsed = Vec::with_capacity(codes.len());
        for entry in codes {
            if entry.get("type").and_then(|v| v.as_str()) != Some("QR-Code")
                || entry.get("inputIndex").and_then(|v| v.as_u64()) != Some(0)
            {
                return Err(BAD_QR.into());
            }
            let (text, binary, bytes) = match entry.get("text") {
                Some(serde_json::Value::String(value)) => (value.to_owned(), false, value.len()),
                Some(serde_json::Value::Null)
                    if entry.get("encoding").and_then(|v| v.as_str()) == Some("base64") =>
                {
                    let data = entry
                        .get("dataBase64")
                        .and_then(|v| v.as_str())
                        .ok_or(BAD_QR)?;
                    if data.len() > 4 * (MAX_QR_TEXT + 2) / 3 {
                        return Err(BAD_QR.into());
                    }
                    let decoded = STANDARD.decode(data).map_err(|_| BAD_QR.to_owned())?;
                    (data.to_owned(), true, decoded.len())
                }
                _ => return Err(BAD_QR.into()),
            };
            if bytes > MAX_QR_TEXT || bytes > MAX_QR_TOTAL - total {
                return Err(BAD_QR.into());
            }
            total += bytes;
            let bounds = entry
                .get("bounds")
                .and_then(|value| checked_bounds(value, width, height));
            parsed.push(QrCode {
                text,
                binary,
                bounds,
            });
        }
        Ok(parsed)
    }
    #[cfg(test)]
    async fn decode_with(document: Document, decoder: &Path) -> Result<Vec<QrCode>, String> {
        decode_inner(document, decoder, None).await
    }
    async fn decode_inner(
        document: Document,
        exe: &Path,
        lease: Option<LocalRenderLease>,
    ) -> Result<Vec<QrCode>, String> {
        if !check_tools(exe).await.qr {
            return Err(NO_QR.into());
        }
        let s = snapshot(document, lease).await?;
        let uri = url::Url::from_file_path(&s.path)
            .map_err(|_| "The edited image has no valid local path")?;
        let payload = serde_json::to_vec(&serde_json::json!({"operation":"image.barcode","inputs":[uri.as_str()],"options":{"qrOnly":true}})).map_err(|_| "Could not prepare the QR request")?;
        let (status, bytes) = runner(
            exe,
            &[
                std::ffi::OsStr::new("run"),
                std::ffi::OsStr::new("--protocol"),
                std::ffi::OsStr::new("1"),
            ],
            s.dir.path(),
            Some(payload),
            MAX_REPLY,
            Duration::from_secs(65),
        )
        .await?;
        parse_qr_result(status, &bytes, s.width, s.height)
    }
    fn compatible_list(bytes: &[u8]) -> ToolCapabilities {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return ToolCapabilities::default();
        };
        if value.get("protocol").and_then(|v| v.as_u64()) != Some(1) {
            return ToolCapabilities::default();
        }
        let Some(ops) = value.get("operations").and_then(|v| v.as_array()) else {
            return ToolCapabilities::default();
        };
        let available = |id: &str, qr: bool| {
            let mut matching = ops
                .iter()
                .filter(|o| o.get("id").and_then(|v| v.as_str()) == Some(id));
            let eligible = matching.next().is_some_and(|o| {
                let base = o
                    .get("missing")
                    .and_then(|v| v.as_array())
                    .is_some_and(|v| v.is_empty())
                    && o.get("minimum")
                        .and_then(|v| v.as_u64())
                        .is_some_and(|n| n <= 1)
                    && o.get("maximum")
                        .and_then(|v| v.as_u64())
                        .is_some_and(|n| n >= 1);
                if !qr {
                    return base;
                }
                base && o.get("readOnly").and_then(|v| v.as_bool()) == Some(true)
                    && o.get("optionFields")
                        .and_then(|v| v.as_array())
                        .is_some_and(|fields| {
                            let mut matches = fields
                                .iter()
                                .filter(|f| f.get("id").and_then(|v| v.as_str()) == Some("qrOnly"));
                            matches.next().is_some_and(|f| {
                                f.get("kind").and_then(|v| v.as_str()) == Some("boolean")
                            }) && matches.next().is_none()
                        })
            });
            eligible && matching.next().is_none()
        };
        ToolCapabilities {
            qr: available("image.barcode", true),
            ocr: available("image.ocr", false),
        }
    }
    async fn check_tools(exe: &Path) -> ToolCapabilities {
        let Ok(dir) = private_dir() else {
            return ToolCapabilities::default();
        };
        match runner(
            exe,
            &[std::ffi::OsStr::new("list")],
            dir.path(),
            None,
            MAX_LIST,
            Duration::from_secs(4),
        )
        .await
        {
            Ok((Some(0), bytes)) => compatible_list(&bytes),
            _ => ToolCapabilities::default(),
        }
    }
    #[cfg(test)]
    async fn check_ocr(exe: &Path) -> bool {
        check_tools(exe).await.ocr
    }
    fn ocr_text(code: Option<i32>, raw: &[u8]) -> Result<String, String> {
        if raw.len() > MAX_REPLY || code != Some(0) {
            return Err("The local OCR tool failed".into());
        }
        let value: serde_json::Value =
            serde_json::from_slice(raw).map_err(|_| BAD_OCR.to_owned())?;
        if value.get("ok").and_then(|v| v.as_bool()) != Some(true)
            || value.get("cancelled").and_then(|v| v.as_bool()) == Some(true)
        {
            return Err(BAD_OCR.into());
        }
        let text = value.get("text").and_then(|v| v.as_str()).ok_or(BAD_OCR)?;
        if text.len() > MAX_OCR_TEXT * 4 || text.chars().count() > MAX_OCR_TEXT {
            return Err("The recognized text exceeds limits".into());
        }
        Ok(text.to_owned())
    }
    #[cfg(test)]
    async fn recognize_with(document: Document, exe: &Path) -> Result<String, String> {
        recognize_inner(document, exe, None).await
    }
    async fn recognize_inner(
        document: Document,
        exe: &Path,
        lease: Option<LocalRenderLease>,
    ) -> Result<String, String> {
        if !check_tools(exe).await.ocr {
            return Err(NO_OCR.into());
        }
        let s = snapshot(document, lease).await?;
        let uri = url::Url::from_file_path(&s.path)
            .map_err(|_| "The edited image has no valid local path")?;
        let payload = serde_json::to_vec(
            &serde_json::json!({"operation":"image.ocr","inputs":[uri.as_str()],"options":{}}),
        )
        .map_err(|_| "Could not prepare the OCR request")?;
        let (status, bytes) = runner(
            exe,
            &[
                std::ffi::OsStr::new("run"),
                std::ffi::OsStr::new("--protocol"),
                std::ffi::OsStr::new("1"),
            ],
            s.dir.path(),
            Some(payload),
            MAX_REPLY,
            Duration::from_secs(190),
        )
        .await?;
        ocr_text(status, &bytes)
    }
    pub async fn tool_capabilities() -> ToolCapabilities {
        match helper("pentad-tools") {
            Some(exe) => check_tools(&exe).await,
            None => ToolCapabilities::default(),
        }
    }
    pub async fn scan_qr(document: Document) -> Result<Vec<QrCode>, String> {
        decode_inner(
            document,
            &helper("pentad-tools").ok_or(NO_QR)?,
            Some(local_render_lease()?),
        )
        .await
    }
    pub async fn recognize_text(document: Document) -> Result<String, String> {
        recognize_inner(
            document,
            &helper("pentad-tools").ok_or(NO_OCR)?,
            Some(local_render_lease()?),
        )
        .await
    }
    #[cfg(test)]
    mod tests {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/platform/services.rs"
        ));
    }
}

#[cfg(test)]
mod lease_tests {
    use super::*;
    #[tokio::test]
    async fn cancelled_waiter_cannot_release_an_active_blocking_render() {
        let lease = local_render_lease().unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let (stop, keep) = std::sync::mpsc::channel();
        let handle = tokio::task::spawn_blocking(move || {
            let _lease = lease;
            started.send(()).unwrap();
            keep.recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
        });
        ready
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        handle.abort();
        drop(handle); // cancellation cannot stop the actual blocking worker
        assert!(local_render_lease().is_err());
        stop.send(()).unwrap();
        let mut acquired = false;
        for _ in 0..100 {
            if local_render_lease().is_ok() {
                acquired = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(acquired, "worker did not release its own lease");
    }
}
