# Independent Rust/iced alpha package

The Qt/Cairo package and version `v0.1.0rc1` remain unchanged. The actual Rust
UI is a separate alpha: Cargo `0.1.0-alpha.1`, Arch `0.1.0alpha1-1`, proposed
GitHub prerelease tag `iced-v0.1.0-alpha.1`. Its binary, package name, icon,
desktop ID and metadata do not replace the Qt editor or change existing Shell
capture integrations.

## Build and installation

```sh
python scripts/prepare_iced_arch.py --output iced-arch-build --ref HEAD
cd iced-arch-build
makepkg -si
pentad-capture-iced /path/to/local.png
```

This requires Python 3.11+ and the current Arch Rust toolchain compatible with
the committed Cargo.lock. A prebuilt package requires neither Python nor Rust.
Use matching normal distro repositories for dependencies; do not disable
package signature verification. Native grim/slurp and compatible Tools QR (ZBar) or OCR (Tesseract)
are optional; their availability is detected at runtime.

The preparation script generates a deterministic Git source archive and a
streamed, normalized locked Cargo vendor archive. The generated PKGBUILD pins
both SHA256 digests, builds with `cargo --frozen --release` using an isolated
`CARGO_HOME` and offline vendor sources. The current package explicitly targets
x86_64 Linux and the tiny-skia CPU renderer. GPU remains a separate experiment,
not an undocumented default switch. Compiler dependencies and build platform
may affect binary reproducibility; normalized sources do not claim independent
bit-for-bit binary reproducibility.

The CI workflow builds in an official Arch container using repository package
signature policy, runs document/layer tests, installs the resulting package
with pacman, checks menu metadata and binary linkage, then exercises the exact
installed editor on a private Xvfb desktop: synthetic PNG open, Ctrl+C and
decoded clipboard RGBA equality, original unchanged. Finally it checks clean
removal and uploads the package, exact source and vendor archives, generated
PKGBUILD, SOURCE_COMMIT and SHA256SUMS. The private Xvfb test is not a test of
physical X11, Wayland portal screenshot acquisition, native mixed-DPI or all
compositors.

## Release gate

- Successful exact-commit build, installed package smoke and checksums from
  `Capture iced Arch package preview`. No release is published automatically.
- Review linked third-party license declarations and notices; the package
  gathers upstream crate license/notice files from the exact complete vendor
  bundle (including non-Linux targets). This inventory is not a license
  compatibility audit.
- Use only a prerelease with the distinct tag above after explicit publication
  approval and review. Sign the package and repository through the established
  trusted process; verify on a separate clean Arch-based installation with
  the existing signature policy, including installed launcher and removal.
  Do not overwrite any previously released package for the same version.
- Keep the CPU and GPU performance results separate. Physical Wayland portal,
  native capture and clipboard, cancellation/denial, multiple monitors with
  mixed scaling, performance and parity must be verified before default switch.
- No Fedora, FreeBSD, Windows or macOS binary is built by this workflow.
  Portable document tests do not establish GUI or capture support.
