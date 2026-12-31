# Validation: 0.1.0rc1 release candidate

The standalone application was built as both a native Linux x86_64/CPython 3.13 wheel (optional Rust PNG encoder) and a pure fallback wheel from the integrated candidate. Both installed and opened the editor with Qt 6.12.1, PyCairo 1.27 and PyGObject 3.50 in an isolated Debian environment. Tests import the installed application, not an editable checkout.

| Check | Result in this environment |
| --- | --- |
| Installed native wheel | 82 passed, 5 skipped of 87 |
| Installed pure fallback wheel | 79 passed, 8 skipped of 87 (3 native-only) |
| Rust PNG kernel | 3 native tests passed |
| Local OCR and QR | Actual Tesseract via the separate Tools app; actual ZBar and generated QR fixtures passed |
| Editor GUI | Real Qt offscreen interactions: selection, cancellation, crop, annotations, undo, exact copy/export and pin snapshots; light/dark and 380/620/1080 px layouts |
| Pixel integrity | Lossless export, redaction and every valid premultiplied channel/alpha pair through the explicit clipboard path; original input unchanged |
| Native capture adapter | Real helper subprocess with synthetic PNG and controlled external-command fixtures; strict geometry, explicit output/window-area, cancellation and no implicit fallback |
| Arch packaging | Deterministic source/vendor archives; `makepkg --printsrcinfo` / `--verifysource`; frozen Rust build from isolated sources. Full native package build/install not verified locally because pacman GPG-agent/session sockets were unavailable. Hosted CI must pass. |
| Flatpak | Portal-only candidate manifest; build and real desktop use not verified locally. |

Five isolated D-Bus tests require a real session bus with a fixture portal service; starting the daemon in this environment failed with AF_UNIX permission restrictions. They are explicitly exercised separately by hosted CI. They are not real desktop portal tests. No real desktop pixels were acquired on this cloud host. No physical display, actual compositor's window picker, global shortcut registration, mixed display scaling or always-on-top behavior is claimed verified. [Performance measurements](native-png.md) separate synthetic benchmark results from actual support.

## Run verification

With dependencies installed and the released wheel in the testing environment:

```sh
QT_QPA_PLATFORM=offscreen PENTAD_CAPTURE_OCR_TEST=1 python -m unittest discover -s tests -v
QT_QPA_PLATFORM=offscreen PENTAD_CAPTURE_REQUIRE_NATIVE_TEST=1 python -m unittest discover -s tests -p test_native_png.py
QT_QPA_PLATFORM=offscreen PENTAD_CAPTURE_FAKE_BUS=1 dbus-run-session -- python -m unittest discover -s tests -p test_capture.py -v
```

The OCR integration requires installed Pentad Tools with protocol 1 and Tesseract languages. Both editor QR integrations require compatible Pentad Tools advertising `image.barcode` with boolean `qrOnly`, local ZBar and qrencode for tests. The native gate is only for a native wheel. See [packaging](PACKAGING.md) for clean install checks.

## Live-desktop release gate

Run this checklist on real, clean sessions with synthetic/allowed screen content:

| Desktop | Acquisition path to exercise |
| --- | --- |
| Hyprland and Sway | Region, explicitly selected monitor, visible window area, all displays; portal when an appropriate backend exists |
| Niri | Region, explicit monitor, all displays; portal where supported; no native window-area promise |
| KDE Plasma and GNOME | System screenshot chooser, cancel/deny/timeout and ordinary open/copy/save workflow |
| X11 | System chooser where supported, otherwise editor-only |
| Flatpak | System chooser and document file dialogs; no native capture, host OCR bridge or broad file access |

In every session verify correct pixels and dimensions (including negative monitor coordinates and mixed scaling where supported), back/cancel never starts another capture, keyboard-bound CLI modes do not change existing desktop shortcuts, clipboard ownership and explicit output receipt, no overwrite of originals, and removal of private temporary files. Test package install, launch from application menu, upgrade and removal. Do not mark the candidate stable or enable the signed repository pin until its advertised support is validated. Recording, scrolling capture and replay belong to a future phase.

## Shared Qt QR client (2026-12-31)

The Qt editor no longer owns a ZBar parser. It discovers a compatible version-1 Tools `image.barcode` with boolean `qrOnly` and `readOnly`, invokes only the privately rendered edited PNG, checks the bounded structured response and shows explicit text or Base64 copy. Missing compatible Tools disables QR; no fallback or automatic install. The experimental iced editor uses the same capability contract in its subsequent client migration. Verified against a clean installed Tools candidate: 84/92 Python tests passed, eight skipped (five opt-in D-Bus tests and three absent native PNG-extension tests). Actual Qt crop -> QR result, bounded overlay, explicit binary copy, actual OCR, missing-provider and no automatic clipboard writes passed. No live desktop or distro package pin tested; this draft depends on a reviewed compatible Tools release before replacing the current published package.

## Shared iced QR client (2026-12-31)

The iced frontend now uses the same versioned Tools `image.barcode` with boolean `qrOnly`, with one capability list probe for both local utilities and a fresh check before dispatch. Removed the direct XML parser and its direct dependency; kept the bounded, cancellable subprocess runner, private edited-image snapshot and render lease, and refusal to invoke host tools from Flatpak. Validate the structured result, reject truncated/oversize responses, ignore out-of-image boxes and explicitly label Base64 binary payloads; never auto-open links or auto-copy. The pinned compatible Tools package remains a release gate.

Verified with Rust 1.101.0, all 504 locked registry archives SHA-256 verified and vendored in a disposable build directory. Offline `cargo test --locked --no-default-features --features platform --lib`: 14 passed, four ignored opt-in tests. The two real ignored OCR and QR fixtures also passed against the clean installed Tools candidate (cropped Unicode/multiline QR and OCR). GUI proof builds with `--features proof`; actual synthetic Iced QR result selected a binary code, showed explicit Base64 copy and dispatched only on the explicit click. No actual desktop, system clipboard or portal session or installed distro package was tested.

The full 51-test iced GUI proof run reached 43 passes and seven explicitly ignored tests, with no failures reported; the unchanged retained-software-damage stress proof exceeded the 130-second fixture deadline and remains unverified in this run. The separate real QR/OCR tests passed again against the proof build. The QR selection/explicit Base64 copy proof passed and its synthetic dark result screenshot was inspected.
