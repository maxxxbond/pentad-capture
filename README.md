# Pentad Capture

A local Linux screenshot editor in a regular Qt window. The alpha extraction
does **not** require Pentad Shell, Quickshell, a daemon or a particular desktop
just to edit an image. It uses Pentad's existing Cairo renderer. It can request a
screenshot, not a continuous stream of your screen.

## Run

Install from this checkout in a virtual environment on Linux (Python 3.10+):
```sh
python3 -m venv .venv
.venv/bin/python -m pip install .
.venv/bin/pentad-capture
.venv/bin/pentad-capture /absolute/path/to/screenshot.png
```
For interactive desktop capture also install PyGObject in the same interpreter,
e.g. use your distro Python and its package for GIO introspection / PyGObject +
pycairo with a `--system-site-packages` venv. Alternatively, `pip install '.[portal]'`
requires the system Cairo and GObject introspection build/runtime libraries. Install
Qt platform support (Wayland/X11) appropriate to your machine. The screenshot
portal also needs a working desktop backend; installing the Python package does
not install or grant a portal. The wheel includes a desktop application entry.

## What you can do now

- Open a PNG. Drag Crop, Rectangle, Arrow, Highlight or Redact on the image.
  Undo last changes. Exact existing Cairo rendering generates the preview and
  output in original pixel coordinates (not viewport pixels).
- Copy the edited image through Qt clipboard, or save a new private PNG in a
  chosen folder. Existing files are never replaced. No image is copied until
  you explicitly use Copy image.
- Screenshot… requests the desktop's interactive Screenshot portal (v2), using
  the portal chooser. Portal failure, denial, cancellation or timeout does not
  try another acquisition path. If your portal returns a non-PNG format, first
  convert the file locally then import it; only local PNG images are accepted.
- Native output… appears on eligible wlroots-like native sessions with grim
  installed (e.g. Hyprland/Niri/Sway). Explicitly choose the named output. An
  environment hint isn't proof your compositor provides the needed screencopy
  protocol. No silent fallback; no native route inside Flatpak.
- Optional local OCR: if `pentad-tools list` supports protocol 1 and advertises
  `image.ocr` with its dependencies present, the OCR button runs Tools on a
  **private copy of the edited image**. Crop and redaction remain in effect.
  Text is displayed locally. No OCR is sent to the network or copied automatically.

Capture closes its portal request on cancellation/timeout and never replays it.
The temporary screenshot and edited OCR image are held in app-owned directories
during the operation and discarded when no longer needed. No history is kept by
this first frontend. For PNG imports, symlinks/non-regular files are rejected.
See [architecture and future work](docs/MIGRATION.md), [validation](docs/VALIDATION.md).

## Scope

This is an alpha vertical slice. It does not expose all the old screenshot tools
yet (freehand, text, step, blur, QR detection, pins, multi-output stitching), nor
screen recording, scrolling capture, replay, global shortcuts or automatic
window/region discovery. Those must be migrated and verified separately. Full
GNOME, KDE, Hyprland, Niri and X11 capture are **not claimed verified** by a
headless Qt test.

GPL-3.0-only. See LICENSE, NOTICE, LICENSES and TRADEMARK.md. The complete upstream
license inventory is preserved; these notices do not imply its assets are bundled.
