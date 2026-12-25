# Validation

This extraction was tested in a Linux cloud environment using system Python
3.13, pycairo 1.27, PyGObject 3.50, Qt/PySide 6.12.1, and actual local
Tesseract through an installed Pentad Tools wheel. No real desktop pixels were
acquired. No distro-wide package was installed and no upstream files changed.

- 27 original renderer tests ran unmodified besides import path.
- 5 model tests: private file import, original preserved, saved pixel/dimensions,
  collision handling, mock native output argv, no fallback after portal cancel.
- 4 tests with actual GLib event loop + fake D-Bus transport: subscription before
  request, success/cancel/denial, timeout and cancellation call Close once.
- 4 offscreen real Qt tests: actual controls crop/redact/copy/save/undo, invalid
  input keeps old doc, cancellation during delayed launch can't launch stale job,
  OCR reads only a cropped edited image. Tesseract recognized VISIBLE TEXT and
  did not read PRIVATE WORDS outside the crop.
- 5 separate isolated D-Bus fixture tests are included (real bus with fake
  service and local synthetic PNG). This environment's AF_UNIX restriction
  blocked starting dbus-daemon even under requested sandbox execution:
  `Failed to open socket: Operation not permitted`. They are skipped unless
  explicitly run inside the isolated test bus; no claim that real D-Bus was tested.

Run in an environment with PySide, Cairo and GIO installed:
```sh
QT_QPA_PLATFORM=offscreen PENTAD_CAPTURE_OCR_TEST=1 python -m unittest discover -s tests -v
QT_QPA_PLATFORM=offscreen PENTAD_CAPTURE_FAKE_BUS=1 dbus-run-session -- python -m unittest discover -s tests -p test_capture.py -v
```
OCR integration test needs the standalone Tools v1 image.ocr operation on PATH
and Tesseract languages installed. If not installed, unset PENTAD_CAPTURE_OCR_TEST.

Before claiming support, exercise this matrix on actual sessions: KDE Plasma +
GNOME interactive portal; Hyprland/Niri/Sway native backend and optional installed
portal; X11 portal or editing only. Use allowed test screenshots, assert actual
private PNG output, deny/cancel without fallback, inspect mixed-scale crop and
native output IDs, clipboard ownership and cleanup. Baseline timing/large frames
and distro installation not measured. Screen recording and long capture remain
unimplemented in this standalone application.
