# Install Pentad Capture

## Pentad Capture

On Arch Linux and Arch-based distributions, [add the signed Pentad repository](https://github.com/maxxxbond/pentad#other-ways), then:

```sh
sudo pacman -Syu pentad/pentad-capture-iced
```

Open **Pentad Capture** from the app menu, or run `pentad-capture-iced /path/to/screenshot.png`. It needs no Qt, Python or Rust. To remove it: `sudo pacman -R pentad-capture-iced`.

It is an alpha and draws with the processor, without the graphics card. [Packaging and release checks](ICED-PACKAGING.md) has the exact scope.

To build it from the current source instead:

```sh
sudo pacman -Syu --needed base-devel git python rust
git clone https://github.com/maxxxbond/pentad-capture.git
cd pentad-capture
python scripts/prepare_iced_arch.py --output iced-arch-build
cd iced-arch-build
makepkg -si
```

### Ubuntu, Debian, Fedora and others

There is no package yet, so build it. It needs Rust 1.89 or newer; Ubuntu 26.04 has it:

```sh
sudo apt install cargo git grim slurp
git clone https://github.com/maxxxbond/pentad-capture.git
cd pentad-capture
cargo install --locked --path native/iced-editor --root ~/.local
```

Put it in the app menu:

```sh
mkdir -p ~/.local/share/applications ~/.local/share/icons/hicolor/scalable/apps
sed "s|/usr/bin/|$HOME/.local/bin/|" packaging/arch/com.github.maxxxbond.PentadCaptureIced.desktop \
  > ~/.local/share/applications/com.github.maxxxbond.PentadCaptureIced.desktop
cp share/icons/hicolor/scalable/apps/com.github.maxxxbond.PentadCapture.svg \
  ~/.local/share/icons/hicolor/scalable/apps/com.github.maxxxbond.PentadCaptureIced.svg
```

The menu entry needs the full path: KDE Plasma checks it before it lets Capture take a picture without asking.

`~/.local/bin` has to be on your `PATH`; log out and in if it was just created. On other distributions install `cargo`
from your package manager or [rustup](https://rustup.rs). `grim` and `slurp` are only used on Sway, Hyprland and
similar desktops; GNOME and Plasma use their own screenshot chooser.

## The earlier Qt editor

### Arch Linux, CachyOS and EndeavourOS

The project's native Arch package installs system-managed Qt, Cairo and GIO
dependencies, the executable, icon, desktop-menu entry and PNG file association.
The x86_64 package also includes the optional accelerated Rust PNG encoder. No
virtual environment, `pip`, compiler or Rust runtime is needed to install a built package.

This package is not in the Pentad repository yet, so build it from the source.

**Build the current source checkout** (does not need the Pentad repository):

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
native capture. For the desktop chooser, use the matching installed and configured
XDG Desktop Portal backend for your desktop (do not install conflicting
backends indiscriminately). The optional OCR and QR features use the separate
[Pentad Tools](https://github.com/maxxxbond/pentad-tools) app, with Tesseract for OCR and ZBar for QR.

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

A [portal-only Flatpak manifest](../packaging/flatpak/com.github.maxxxbond.PentadCapture.json)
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
D-Bus permission is requested. See [packaging and release checks](PACKAGING.md)
for build instructions and limitations.
