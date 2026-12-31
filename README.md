# Pentad Capture

A screenshot editor for Linux. Take a screenshot, edit it and copy or save a new
PNG without uploading anything. Pentad Shell, Quickshell and a background
service are not required.

**Current status: 0.1.0rc1 release candidate (not a stable release).** A public GitHub repository is not an
installable release. Only use the installation paths below that are available;
check [Releases](https://github.com/maxxxbond/pentad-capture/releases) for
published, versioned artifacts. Desktop capture support depends on the compositor
and portal backend. See the [verification matrix](docs/VALIDATION.md).

![Pentad Capture editor with a sample image](docs/screenshots/editor.png)

The installed Qt editor adapts to narrow windows with [compact controls](docs/screenshots/compact.png). These screenshots use a synthetic test image; they demonstrate the editor, not live desktop capture.

## Install

### Arch Linux, CachyOS and EndeavourOS

The project's native Arch package installs system-managed Qt, Cairo and GIO
dependencies, the executable, icon, desktop-menu entry and PNG file association.
The x86_64 package also includes the optional accelerated Rust PNG encoder. No
virtual environment, `pip`, compiler or Rust runtime is needed to install a built package.

When a package is published in Pentad's signed repository and that repository
is already configured:

```sh
sudo pacman -Syu pentad-capture
```

This instruction is for the published package, **not** a claim that the package
has been added to the repository yet. A separately downloaded official package
can also be installed using `sudo pacman -U /path/to/pentad-capture-….pkg.tar.zst`
after verifying the release's intended package and published checksums/signature.
Do not disable package signature checks if your system rejects a package.

**Build the current source checkout instead** (does not need a Pentad repository):

```sh
sudo pacman -Syu --needed base-devel git python rust
git clone https://github.com/maxxxbond/pentad-capture.git
cd pentad-capture
python scripts/prepare_arch.py --output arch-build
cd arch-build
makepkg -si
```

The preparation script uses the exact Git commit, not uncommitted changes, and
fetches the locked Rust dependencies once into a checksum-pinned source archive
for an offline package build. On other architectures, or if you want the pure
Python/Cairo fallback, run `python scripts/prepare_arch.py --fallback --output arch-build-fallback`
and `makepkg -si` in that directory instead (no Rust toolchain required). This
native package invokes `pentad-capture`; open it from your application menu or
run `pentad-capture /path/to/screenshot.png`. Remove the installed package with
`sudo pacman -R pentad-capture`.

On supported Wayland compositors, the package installs `grim` and `slurp` for
native capture. The Qt editor uses the compatible separate Pentad Tools QR decoder (ZBar must be available to Tools); the experimental iced editor retains its current native QR path pending its own migration. For the desktop chooser, use the matching installed and configured
XDG Desktop Portal backend for your desktop (do not install conflicting
backends indiscriminately). The optional Qt OCR and QR features use the separate
[Pentad Tools](https://github.com/maxxxbond/pentad-tools) app, Tesseract for OCR and ZBar for QR. QR is enabled only when Tools advertises the version-1 structured `qrOnly` operation; install a reviewed compatible release and relaunch. No runtime download or fallback scan.

### Debian and Ubuntu

A development-source installation requires native Cairo/GIO bindings and Qt
runtime libraries; do not install PyCairo into a bare virtual environment without
its native build dependencies. These commands target Debian 13 / Ubuntu 24.04 or
newer, using your distro's Python:

```sh
sudo apt install git python3-venv python3-cairo python3-gi \
  libegl1 libgl1 libxkbcommon0 libxkbcommon-x11-0 libxcb-cursor0 \
  libxcb-icccm4 libxcb-image0 libxcb-keysyms1 libxcb-render-util0 zbar-tools
git clone https://github.com/maxxxbond/pentad-capture.git
cd pentad-capture
python3 -m venv --system-site-packages .venv
.venv/bin/python -m pip install .
.venv/bin/pentad-capture
```

This installs the pure Python/Cairo fallback locally inside `.venv`; it does not register a system menu entry.
Use the full `.venv/bin/pentad-capture` command for local shortcuts, or choose the
native/Flatpak package for automatic application-menu integration. A compatible
XDG Desktop Portal backend is required for taking screenshots. For supported
native Wayland capture, install `grim` and `slurp` from your distro if needed.

### Flatpak (candidate)

A [portal-only Flatpak manifest](packaging/flatpak/com.github.maxxxbond.PentadCapture.json)
is provided for maintainers. It has not yet been published or validated on a
physical desktop. Once an actual `.flatpak` bundle is available in Releases,
verify its published checksum, then install it with:

```sh
flatpak install --user /path/to/pentad-capture-VERSION-x86_64.flatpak
flatpak run com.github.maxxxbond.PentadCapture
```

This distribution uses the desktop chooser and file dialogs through portals.
Native `grim`/`slurp` modes and host Tools OCR are not provided in the sandbox.
The current candidate does not bundle the optional QR decoder or accelerated Rust PNG encoder.
No network, broad home-directory access, host subprocess bridge or unrestricted
D-Bus permission is requested. See [packaging and release checks](docs/PACKAGING.md)
for build instructions and limitations.

## Use Capture

- **Open PNG**: choose a local image; crop, draw lines or freehand, add shapes,
  text, numbered steps, blur/pixelate, highlights and spotlight effects, or Undo.
  Use solid redaction (not blur) for confidential pixels.
- **Capture**: request a new screenshot. On GNOME or Plasma, the installed desktop
  chooser supplies supported modes. Native Wayland acquisition controls appear
  where their local backend is available; availability is not proof of working
  compositor support. See [capture modes and shortcuts](docs/CAPTURE.md) for mode
  details and the installation-specific keyboard commands.
- **QR**: scan the edited image locally when the QR decoder is installed; only
  decoded codes are highlighted. Links are never opened/copied automatically.
- **Pin**: show an edited preview in a separate floating window; always-on-top
  behavior depends on your desktop.
- **Copy image**: place the edited image on the clipboard, only when requested.
- **Save PNG**: export to a chosen directory. The original remains unchanged and
  existing files are not overwritten.
- **OCR (optional)**: when `pentad-tools list` advertises compatible local
  `image.ocr` with its dependencies present, read text from the edited image.
  The action never sends image contents to a remote service.

If capture is unavailable, you can still edit an existing PNG. A denied,
canceled or failed screenshot never silently takes another capture. Temporary
captures and private edited OCR copies are discarded when no longer needed.
Only local regular PNG files are accepted; symlinks are rejected. Recording,
scrolling capture and replay belong to a future phase of the standalone product.

## Experimental Rust/iced editor

A separate, opt-in Rust/iced editor is being evaluated against the Qt/Cairo
reference. It now includes the 11 annotation modes, editable layers, a responsive
floating tool rail, local QR/OCR actions and a separate pinned preview. See
[Rust/iced experiment](docs/RUST-ICED.md) and [parity checklist](docs/RUST-ICED-PARITY.md)
for build instructions, verification and remaining release gates. The existing
packaged editor is unchanged.

**Rust/iced alpha installation on Arch-based systems.** The independent
`pentad-capture-iced` package is a preview and uses the CPU renderer. Once
published in the trusted signed Pentad repository, install it with:

```sh
sudo pacman -Syu pentad-capture-iced
```

This command is a future distribution path, not a claim that the package is
already published. A separately built and verified package is available only
when the corresponding [release](https://github.com/maxxxbond/pentad-capture/releases)
lists it; the Qt RC1 release is not the iced editor. To build the exact current
source instead:

```sh
sudo pacman -Syu --needed base-devel git python rust
git clone https://github.com/maxxxbond/pentad-capture.git
cd pentad-capture
python scripts/prepare_iced_arch.py --output iced-arch-build
cd iced-arch-build
makepkg -si
```

Launch `pentad-capture-iced` or **Pentad Capture (Rust preview)** from the
application menu. Both editors can coexist. Remove only the preview with
`sudo pacman -R pentad-capture-iced`. No Qt, Python, compiler or Rust toolchain
is required to run the prebuilt iced package. See
[the iced packaging and release gate](docs/ICED-PACKAGING.md) for precise
availability, scope and validation.

## Help test it

Please report the distro, version, desktop/compositor, display count/scaling,
which capture mode you chose, and what went wrong. Do not attach private
screenshots or authentication details. Headless editor tests are not proof that
screen capture works on every Wayland/X11 desktop.

- [Known coverage and live-test checklist](docs/VALIDATION.md)
- [Architecture and migration plan](docs/MIGRATION.md)
- [Report an issue](https://github.com/maxxxbond/pentad-capture/issues)

GPL-3.0-only. See LICENSE, NOTICE, LICENSES and TRADEMARK.md.
