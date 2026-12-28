# Packaging and release checklist

Release artifacts must be built and tested from one exact Git commit. This
checkout does not grant authorization to publish or use a signing key. CI
produces workflow artifacts only; it has no write token, publication or signing
step. A public source repository is not a distributable release.

## Arch native package

The native x86_64 recipe is generated with the version in the commit's `pyproject.toml`
and SHA256 of a deterministic `git archive` and a separate Cargo vendor archive.
The vendor archive is generated from the exact selected `Cargo.lock` via
`cargo fetch --locked` followed by offline `cargo vendor --locked`; both archive
checksums are pinned in the PKGBUILD. No network source is used during `makepkg`
(package-manager dependencies come from official Arch repositories). Run with
Python 3.11+ and Cargo/Rust 1.85+ (the packaging helper uses standard `tomllib`).

```sh
python scripts/prepare_arch.py --output arch-build --ref HEAD
cd arch-build
makepkg -si
```

The generated `PKGBUILD`, `SOURCE_COMMIT` and two source archives can be reviewed
before running `makepkg`; source integrity is verified by the package tool.
The recipe uses distro `pyside6`, `python-cairo`, `python-gobject`,
`qt6-wayland`, `xdg-desktop-portal`, `grim`, `slurp` and `zbar`, followed by wheel build and install into
`pkgdir/usr`, not a private Python virtual environment. Matching portal backends and the independent OCR backend are optional;
no conflicting desktop configuration is silently changed.

The candidate native recipe targets x86_64, builds the optional PNG encoder
with `cargo build --frozen`, checks Rust and installed-wheel pixel parity, and
requires Rust only at package build time. It stages the native library into
the final installation via `python -m installer`. No Rust runtime package is
needed by users. A compiled wheel must not be labeled `any`. To generate a
pure Python fallback package (`arch=any`) without Cargo, use
`python scripts/prepare_arch.py --fallback --output arch-build-fallback`. To
prepare the native vendor archive with a populated Cargo cache but no network,
add `--offline`. Local native wheel verification is not a successful actual
Arch install; the Arch CI build/install gate remains required.

CI checks native package build with offscreen tests, package-manager install,
file inventory, launch command, synthetic image export and package-manager
removal. Confirmation on real Arch/CachyOS/EndeavourOS desktops remains required.

Before using the existing signed Pentad package repository, review its current
repository and signing workflow. Add the independently built package to a staging
repository, verify dependency metadata, SHA256 and signature, then smoke-test
`pacman -S pentad-capture` on a fresh machine. Never bypass signature policy or
ship private keys with build artifacts. Source installation works without a
Pentad signing key; only trusted package installation makes the simple command
available to normal users.

## Flatpak candidate (portal only)

Run the explicit `Capture Flatpak candidate` workflow on the intended commit to
build the x86_64 bundle. Its dependencies are pinned from upstream PyPI by SHA256;
no build-time pip dependency downloads or runtime Internet access are requested.
The sandbox package uses the pure Cairo fallback (`PENTAD_CAPTURE_BUILD_RUST=0`).
The SDK (`org.freedesktop.Sdk//25.08`) is a system dependency of the build machine,
not the app sandbox. The manifest contains both x86_64 and aarch64 wheel URLs,
but only x86_64 is exercised by the current CI workflow.

Local build (requires `flatpak` and `flatpak-builder`):

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.freedesktop.Sdk//25.08 org.freedesktop.Platform//25.08
flatpak-builder --user --force-clean --install /tmp/pentad-capture-flatpak-build \
  packaging/flatpak/com.github.maxxxbond.PentadCapture.json
flatpak run com.github.maxxxbond.PentadCapture
```

Keep the build and export directory outside the source checkout. The `--force-clean`
argument is intended only for the dedicated build directory. Use the actual
installed desktop chooser, document/file chooser and clipboard on a real
session before releasing a Flatpak. Verify that native modes are unavailable,
OCR remains disabled when Tools is outside the sandbox, cancel/denial produces
no replacement screenshot, and saving creates only the explicit new image.
Portal import/export is the only supported host-file path; no `--filesystem=host`,
`--filesystem=home`, `--share=network`, host command bridge or unrestricted
session/system bus is used. X11 fallback requires IPC; Wayland is preferred.
GPU rendering access is limited to the standard `dri` device class.

## Release gate

1. Review the version, license inventory, AppStream metadata and packaged desktop
   entry. Bump the next release candidate version in `pyproject.toml` deliberately;
   don't overwrite a prior artifact for the same version.
2. Both installed-wheel variants (pure fallback and native), Rust tests, Qt, OCR,
   D-Bus fixture and Arch-package CI tests must pass.
   The Flatpak workflow must build and its installed CLI smoke test pass before
   calling that format available. Keep the two formats' coverage separate.
3. Test the live desktop checklist in [VALIDATION.md](VALIDATION.md) with a
   synthetic/allowed screen and verify the portal remains fail-closed. Publish a
   clear support matrix and real screenshots (never user data or a mock presented
   as capture proof).
4. Check install/upgrade/uninstall from a package on clean Linux and the packaged
   application launcher. Verify optional unavailable capabilities explain why
   rather than offering inert controls. Test multiple monitors/scaling where
   supported and the output path's actual receipt.
5. Create versioned artifacts and `SHA256SUMS` from the exact selected commit;
   review/sign release packages appropriately. Initially use a **pre-release**
   until live-session and distribution coverage warrants a stable release.
   No release is published by these CI files.

The existing Capture source alpha, generated CI artifacts, a signed repository
package, a `.flatpak` bundle and a stable release are distinct states. Keep them
distinct in user-facing documentation.
