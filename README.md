<div align="center">

<h1>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/assets/brand/lockup.svg">
<img src="docs/assets/brand/lockup-on-light.svg" alt="Pentad Capture" height="72">
</picture>
</h1>

**Take a screenshot. Say what you mean.**

An editor for Linux that opens a screenshot, lets you point at things, hide things,<br>and hands it back. Nothing is uploaded.

[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-869677)](LICENSE)
[![Status: alpha](https://img.shields.io/badge/status-alpha-869677)](#status)
[![Works without Pentad](https://img.shields.io/badge/needs%20Pentad-no-869677)](#the-pentad-family)

![The editor with a sample screenshot: a red box and an arrow on a chart, a note, two numbered steps and a blacked-out key](docs/assets/capture-editor.png)

```sh
sudo pacman -Syu pentad/pentad-capture-iced
```

<sub>Arch Linux and Arch-based distributions, from the signed [Pentad repository](https://github.com/maxxxbond/pentad#other-ways). [Other ways to install](docs/INSTALL.md)</sub>

[What it does](#what-it-does) · [Install](docs/INSTALL.md) · [Status](#status) · [The family](#the-pentad-family)

If Capture earns a place on your desktop, a ⭐ helps other people find it.

</div>

## What it does

**Point at it.** Arrows, lines, boxes, a highlighter, text and numbered steps. Spotlight dims everything except the part you mean.

**Hide it.** Solid redaction covers the pixels in the picture you share. Blur and pixelate are there for looks; use redaction for anything confidential.

<p align="center"><img src="docs/assets/capture-layers.png" alt="The same screenshot with the Layers panel open: each mark is a layer that can be hidden or locked" width="880"></p>

**Change your mind.** Each mark is a layer. Move it, restyle it, hide it, lock it or delete it, and undo when it was better before.

**One key to start.** Bind your screenshot key to `pentad-capture-iced --area` and selection starts at once. [How to set the key](docs/CAPTURE.md#set-the-key).

**A key for each tool.** A for an arrow, R for a rectangle, X for redaction. Point at an icon to see its key.

**Read codes and text.** QR codes and text are read on your computer by [Pentad Tools](https://github.com/maxxxbond/pentad-tools), with ZBar and Tesseract, when they are installed. Links are never opened for you.

**Copy, save or pin.** Pictures come in and go out as PNG. The original file stays as it was, and an existing file is never overwritten.

The pictures above are drawn by the real editor. The app in the sample screenshot is invented.

## The Rust editor is the main one

Pentad Capture is written in Rust with iced: package and command `pentad-capture-iced`.

The first version, built with Python and Qt, stays in this repository as `pentad-capture`. It is the reference the Rust editor is checked against, and it still has a few things the Rust editor does not have yet: a countdown before the shot and [a command for each kind of capture](docs/CAPTURE.md#commands-of-the-qt-version). Both can be installed side by side.

## Status

An early alpha. Editing a PNG works without any desktop support. Taking the screenshot depends on your desktop:

- **GNOME and Plasma:** the screen stands still, you drag over the part you want, and the editor opens with it. The desktop asks for your permission the first time.
- **Hyprland, Sway and other wlroots desktops:** the same, selected on the live screen with `grim` and `slurp` when they are installed.

Not every desktop has been tried on a real computer yet. The [verification table](docs/VALIDATION.md) says which ones were. When a capture is canceled or refused, Capture stops there and never takes another one behind your back. [Capture modes and shortcuts](docs/CAPTURE.md) has the details.

## Help test it

[Tell us](https://github.com/maxxxbond/pentad-capture/issues) the distribution, desktop, number of displays and their scale, the capture mode you chose, and what went wrong. Leave private screenshots out.

## The Pentad family

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/assets/family.png">
<img src="docs/assets/family-on-light.png" alt="The marks of the six pieces: Ring, Capture, Tools, Download, Greeter and Core" width="880">
</picture>
</p>

[Pentad](https://github.com/maxxxbond/pentad) is a desktop shell for Hyprland. These are the pieces of it that have a repository of their own. You take the one you need.

- [Ring](https://github.com/maxxxbond/pentad-ring): Your own actions in a round menu under the pointer.
- **Capture**: A screenshot editor.
- [Tools](https://github.com/maxxxbond/pentad-tools): Small jobs on files, in a window or from a script.
- [Download](https://github.com/maxxxbond/pentad-downloader): Saves what a link points at. An extension for Pentad.
- [Greeter](https://github.com/maxxxbond/pentad-greeter): A login screen for greetd. Experimental.
- [Core](https://github.com/maxxxbond/pentad-core): The contracts the apps share. For developers.

The marks are cut like the Pentad mark: straight cuts, clear gaps, light from the upper left. The palest stone in each one stands for your work.

Technology should give us time back, not take it. That is the idea behind Pentad, and each piece is held to it: it does its one job and gets out of the way.

## For developers

[The Rust editor](docs/RUST-ICED.md) · [What it matches so far](docs/RUST-ICED-PARITY.md) · [Packaging](docs/PACKAGING.md) · [Architecture](docs/MIGRATION.md)

## License

[GPL-3.0-only](LICENSE). Bundled work: see [NOTICE](NOTICE) and [LICENSES](LICENSES). The name Pentad: see [TRADEMARK.md](TRADEMARK.md).
