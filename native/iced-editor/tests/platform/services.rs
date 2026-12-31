use super::*;

fn fixture() -> Document {
    let mut d = Document::from_rgba(4, 3, vec![170, 20, 50, 255].repeat(12)).unwrap();
    d.crop(PixelRect {
        x: 1,
        y: 0,
        width: 3,
        height: 2,
    });
    d.redact(PixelRect {
        x: 2,
        y: 0,
        width: 1,
        height: 2,
    });
    d
}
fn script(dir: &TempDir, name: &str, body: &str) -> PathBuf {
    let p = dir.path().join(name);
    fs::write(&p, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
    p
}
fn fixture_tools_list() -> &'static str {
    r#"{"protocol":1,"operations":[{"id":"image.ocr","missing":[],"minimum":1,"maximum":20},{"id":"image.barcode","missing":[],"minimum":1,"maximum":20,"readOnly":true,"optionFields":[{"id":"qrOnly","kind":"boolean"}]}]}"#
}

#[test]
fn structured_qr_keeps_exact_payload_and_checked_bounds() {
    let raw = serde_json::json!({"ok":true,"outputs":[],"truncated":false,"codes":[
        {"type":"QR-Code","inputIndex":0,"bounds":[1,1,9,9],"text":"  A\r\nB\tПривіт 🌍  "},
        {"type":"QR-Code","inputIndex":0,"bounds":[-1,2,9,9],"text":"A\u{202e}B\u{200d}C"},
        {"type":"QR-Code","inputIndex":0,"bounds":[0,2,8,12],"text":null,"encoding":"base64","dataBase64":"AP+A"}
    ]});
    let encoded = serde_json::to_vec(&raw).unwrap();
    let codes = parse_qr_result(Some(0), &encoded, 10, 10).unwrap();
    assert_eq!(codes.len(), 3);
    assert_eq!(
        codes[0].bounds,
        Some(PixelRect {
            x: 1,
            y: 1,
            width: 8,
            height: 8
        })
    );
    assert_eq!(codes[0].text, "  A\r\nB\tПривіт 🌍  ");
    assert!(!codes[0].binary);
    assert_eq!(codes[1].bounds, None);
    assert_eq!(codes[1].display_text(), "A\\u{202e}B\\u{200d}C");
    assert_eq!(codes[2].bounds, None);
    assert!(codes[2].binary);
    assert_eq!(codes[2].text, "AP+A");
    assert!(!format!("{:?}", codes).contains("Привіт"));
    for (field, value) in [
        ("type", serde_json::json!("EAN-13")),
        ("inputIndex", serde_json::json!(1)),
        ("text", serde_json::json!("x".repeat(MAX_QR_TEXT + 1))),
    ] {
        let mut bad = raw.clone();
        bad["codes"][0][field] = value;
        assert!(parse_qr_result(Some(0), &serde_json::to_vec(&bad).unwrap(), 10, 10).is_err());
    }
    let mut bad = raw.clone();
    bad["codes"][2]["dataBase64"] = serde_json::json!("###");
    assert!(parse_qr_result(Some(0), &serde_json::to_vec(&bad).unwrap(), 10, 10).is_err());
    let mut bad = raw.clone();
    bad["truncated"] = serde_json::json!(true);
    assert!(parse_qr_result(Some(0), &serde_json::to_vec(&bad).unwrap(), 10, 10).is_err());
    let mut bad = raw.clone();
    bad["outputs"] = serde_json::json!([{"uri":"file:///unexpected"}]);
    assert!(parse_qr_result(Some(0), &serde_json::to_vec(&bad).unwrap(), 10, 10).is_err());
    assert!(parse_qr_result(Some(1), &encoded, 10, 10).is_err());
    assert!(parse_qr_result(Some(0), b"<barcodes/>", 10, 10).is_err());
    let mut bad = raw.clone();
    bad["codes"] = serde_json::Value::Array(vec![raw["codes"][0].clone(); MAX_QR_CODES + 1]);
    assert!(parse_qr_result(Some(0), &serde_json::to_vec(&bad).unwrap(), 10, 10).is_err());
}

#[test]
fn ocr_discovery_and_results_fail_closed() {
    assert_eq!(
        compatible_list(fixture_tools_list().as_bytes()),
        ToolCapabilities {
            qr: true,
            ocr: true
        }
    );
    let old = br#"{"protocol":1,"operations":[{"id":"image.ocr","missing":[],"minimum":1,"maximum":20},{"id":"image.barcode","missing":[],"minimum":1,"maximum":20}]}"#;
    assert_eq!(
        compatible_list(old),
        ToolCapabilities {
            qr: false,
            ocr: true
        }
    );
    for invalid in [
        r#"{"protocol":2,"operations":[{"id":"image.ocr","missing":[],"minimum":1,"maximum":20}]}"#,
        r#"{"protocol":1,"operations":[{"id":"image.ocr","missing":["tesseract"],"minimum":1,"maximum":20}]}"#,
        r#"{"protocol":1,"operations":[{"id":"image.ocr","missing":false,"minimum":1,"maximum":20}]}"#,
        r#"{"protocol":1,"operations":[{"id":"image.ocr","missing":[],"minimum":2,"maximum":20}]}"#,
        r#"{"protocol":1,"operations":[{"id":"image.ocr","missing":[],"minimum":1,"maximum":20},{"id":"image.ocr","missing":[],"minimum":1,"maximum":20}]}"#,
    ] {
        assert!(!compatible_list(invalid.as_bytes()).ocr);
    }
    assert_eq!(
        ocr_text(Some(0), br#"{"ok":true,"text":"some text"}"#).unwrap(),
        "some text"
    );
    assert!(ocr_text(Some(2), br#"{"ok":true,"text":"some text"}"#).is_err());
    assert!(ocr_text(Some(0), br#"{"ok":false,"text":"partial"}"#).is_err());
    assert!(ocr_text(Some(0), br#"{"ok":true,"cancelled":true,"text":"partial"}"#).is_err());
    assert!(ocr_text(Some(0), br#"{"ok":true,"text":12}"#).is_err());
}

#[tokio::test]
async fn qr_only_passes_private_rendered_snapshot_and_cleans_up() {
    let dir = private_dir().unwrap();
    let copied = dir.path().join("received.png");
    let snapshot_path = dir.path().join("used.txt");
    let request = dir.path().join("request.json");
    let script = script(
        &dir,
        "mock-tools-qr",
        &format!(
            r#"
if [ "$#" = 1 ] && [ "$1" = list ]; then printf '%s' '{}'; exit 0; fi
[ "$#" = 3 ] && [ "$1" = run ] && [ "$2" = --protocol ] && [ "$3" = 1 ]
cat > '{}'
[ "$(stat -c '%a' edited.png)" = 600 ]
[ "$(stat -c '%a' .)" = 700 ]
cp edited.png '{}'
printf '%s' "$PWD/edited.png" > '{}'
printf '%s' '{{"ok":true,"outputs":[],"truncated":false,"codes":[{{"type":"QR-Code","inputIndex":0,"text":"locally decoded","bounds":[0,0,1,1]}}]}}'
"#,
            fixture_tools_list(),
            request.display(),
            copied.display(),
            snapshot_path.display()
        ),
    );
    let d = fixture();
    let expected = d.render_rgba().unwrap();
    let codes = decode_with(d, &script).await.unwrap();
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].text, "locally decoded");
    assert_eq!(
        Document::open_png(&copied).unwrap().render_rgba().unwrap(),
        expected
    );
    let path = PathBuf::from(fs::read_to_string(snapshot_path).unwrap());
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
    let payload: serde_json::Value = serde_json::from_slice(&fs::read(&request).unwrap()).unwrap();
    assert_eq!(
        payload,
        serde_json::json!({"operation":"image.barcode","inputs":[url::Url::from_file_path(&path).unwrap().as_str()],"options":{"qrOnly":true}})
    );
    fs::write(&script,format!("#!/bin/sh\nif [ \"$1\" = list ]; then printf '%s' '{}';exit 0;fi\ncat >/dev/null\nprintf '%s' '{{\"ok\":true,\"outputs\":[],\"truncated\":false,\"codes\":[]}}'\n",fixture_tools_list())).unwrap();
    assert!(decode_with(fixture(), &script).await.unwrap().is_empty());
    fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
    assert!(decode_with(fixture(), &script).await.is_err());
}

#[tokio::test]
async fn ocr_validates_tools_protocol_and_passes_only_current_private_pixels() {
    let dir = private_dir().unwrap();
    let request = dir.path().join("request.json");
    let copied = dir.path().join("seen.png");
    let cli = script(
        &dir,
        "mock-tools",
        &format!(
            r#"
if [ "$#" = 1 ] && [ "$1" = list ]; then printf '%s' '{}'; exit 0; fi
[ "$#" = 3 ] && [ "$1" = run ] && [ "$2" = --protocol ] && [ "$3" = 1 ]
cat > '{}'
# The production path is a random private directory; helper's cwd is that dir.
[ "$(stat -c '%a' .)" = 700 ] && [ "$(stat -c '%a' edited.png)" = 600 ]
cp edited.png '{}'
printf '%s' '{{"ok":true,"text":"only edited pixels"}}'
"#,
            fixture_tools_list(),
            request.display(),
            copied.display()
        ),
    );
    let d = fixture();
    let expected = d.render_rgba().unwrap();
    assert!(check_ocr(&cli).await);
    assert_eq!(recognize_with(d, &cli).await.unwrap(), "only edited pixels");
    assert_eq!(
        Document::open_png(&copied).unwrap().render_rgba().unwrap(),
        expected
    );
    let payload: serde_json::Value = serde_json::from_slice(&fs::read(&request).unwrap()).unwrap();
    let path = url::Url::parse(payload["inputs"][0].as_str().unwrap())
        .unwrap()
        .to_file_path()
        .unwrap();
    assert_eq!(
        payload,
        serde_json::json!({"operation":"image.ocr","inputs":[url::Url::from_file_path(&path).unwrap().as_str()],"options":{}})
    );
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
    assert_eq!(path.file_name().unwrap(), "edited.png");
    fs::remove_file(&request).unwrap();
    fs::write(
        &cli,
        "#!/bin/sh\nprintf '%s' '{\"protocol\":999}'\nexit 0\n",
    )
    .unwrap();
    assert_eq!(recognize_with(fixture(), &cli).await, Err(NO_OCR.into()));
    assert!(!request.exists());
}

#[tokio::test]
async fn helper_reader_enforces_limits_and_wall_time() {
    let dir = private_dir().unwrap();
    let flood = script(&dir, "flood", "printf '%01000d' 1");
    assert!(
        runner(&flood, &[], dir.path(), None, 128, Duration::from_secs(2))
            .await
            .unwrap_err()
            .contains("limits")
    );
    let slow = script(&dir, "slow", "exec sleep 30");
    assert!(
        runner(
            &slow,
            &[],
            dir.path(),
            None,
            1024,
            Duration::from_millis(80)
        )
        .await
        .unwrap_err()
        .contains("timed out")
    );
}

/// Opt-in local program integration on synthetic pixels only. No desktop or clipboard access.
#[tokio::test]
#[ignore = "requires compatible Pentad Tools with Tesseract and ImageMagick"]
async fn real_ocr_edited_fixture() {
    let exe = helper("pentad-tools").expect("Pentad Tools not installed");
    let dir = private_dir().unwrap();
    let path = dir.path().join("text.png");
    assert!(
        std::process::Command::new("magick")
            .args([
                "-size",
                "960x360",
                "xc:white",
                "-font",
                "DejaVu-Sans",
                "-pointsize",
                "65",
                "-gravity",
                "northwest",
                "-annotate",
                "+35+20",
                "VISIBLE TEXT",
                "-annotate",
                "+35+200",
                "PRIVATE WORDS",
                "-depth",
                "8"
            ])
            .arg(format!("PNG24:{}", path.display()))
            .status()
            .is_ok_and(|s| s.success())
    );
    let mut d = Document::open_png(&path).unwrap();
    d.crop(PixelRect {
        x: 0,
        y: 0,
        width: 960,
        height: 145,
    });
    let text = recognize_with(d, &exe).await.unwrap().to_ascii_uppercase();
    assert!(text.contains("VISIBLE TEXT"));
    assert!(!text.contains("PRIVATE"));
}

/// Opt-in real shared Tools decoder; synthetic two-code image, one outside crop and one real QR.
#[tokio::test]
#[ignore = "requires compatible Pentad Tools with ZBar and qrencode"]
async fn real_qr_edited_fixture() {
    let decoder = helper("pentad-tools").expect("Pentad Tools not installed");
    let encoder = helper("qrencode").expect("qrencode not installed");
    let dir = private_dir().unwrap();
    let mut codes = Vec::new();
    for (name, payload) in [
        ("left.png", "  Привіт 🌍\r\nnext  "),
        ("right.png", "NEVER DECODE OUTSIDE CROP"),
    ] {
        let path = dir.path().join(name);
        assert!(
            std::process::Command::new(&encoder)
                .args(["-s", "6", "-o"])
                .arg(&path)
                .arg(payload)
                .status()
                .is_ok_and(|s| s.success())
        );
        codes.push(Document::open_png(&path).unwrap().render_rgba().unwrap());
    }
    let width = 600u32;
    let height = 300u32;
    let mut image = vec![255u8; (width * height * 4) as usize];
    for ((w, h, raster), off_x) in codes.into_iter().zip([10u32, 310]) {
        assert!(w < 280 && h < 280);
        for y in 0..h as usize {
            let dst = ((y + 10) * width as usize + off_x as usize) * 4;
            let src = y * w as usize * 4;
            image[dst..dst + w as usize * 4].copy_from_slice(&raster[src..src + w as usize * 4]);
        }
    }
    let mut d = Document::from_rgba(width, height, image).unwrap();
    assert_eq!(decode_with(d.clone(), &decoder).await.unwrap().len(), 2);
    d.crop(PixelRect {
        x: 0,
        y: 0,
        width: 300,
        height: height,
    });
    let result = decode_with(d, &decoder).await.unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].text, "  Привіт 🌍\r\nnext  ");
    assert!(result[0].bounds.is_some());
}
