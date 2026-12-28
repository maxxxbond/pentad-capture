# Optional fast PNG export

Capture still uses one Cairo renderer for the crop, blur, drawing, and redaction. An optional Rust encoder consumes **only the finished ARGB32 surface**. It does not open inputs, take screenshots, change permissions, or require a Rust runtime. A PNG or an OCR input has the same visible pixels as before, but its compressed bytes or size may differ. The codec writes RGB for opaque images and straight RGBA otherwise; it preserves Cairo's integer alpha rounding and white `bKGD` hint. PNG filters/compression come from the Rust `png` crate, not from a new PNG parser written for Capture.

Ordinary source installs remain pure Python and use Cairo, with no compiler or network fetch for this optional component. Packagers that want acceleration can build a platform wheel on Linux:

```sh
# Acquire Cargo.lock's checksum-verified dependencies once on the build host,
# or supply the same locked crates through the distro's vendor/source cache.
cargo fetch --locked --manifest-path native/png-export/Cargo.toml
PENTAD_CAPTURE_BUILD_RUST=1 python -m build --wheel --no-isolation
```

This requires Rust/Cargo 1.85+ and the normal Python wheel-build environment. The build uses `cargo build --frozen --release`; it will **fail**, not silently ship a fallback or fetch packages, when a native build was requested but the locked inputs are unavailable. A pure wheel is built by leaving the flag unset (or setting it to `0`). Native wheels have an interpreter/platform tag; do not relabel them `py3-none-any` or as manylinux without a proper wheel audit. No binary blobs belong in the repository. Test the installed wheel, not an editable checkout:

```sh
PENTAD_CAPTURE_REQUIRE_NATIVE_TEST=1 python -I -m unittest discover -s tests -p test_native_png.py
cargo test --frozen --manifest-path native/png-export/Cargo.toml
```

The native bridge accepts only a structurally valid, bounded Cairo buffer; rows are converted one at a time, native output is size-limited. Above 16,777,216 pixels, for unsupported formats, or if the library is absent or rejects an input, Capture keeps the existing Cairo PNG path. Rendering, alpha, crop bounds and source-file protections do not differ by backend.

## Measurement

Reproduce using the native wheel with `python benchmarks/png_export.py --scene desktop` or `--scene mixed-alpha`. Add `--pathway window` to exercise the actual Qt open → crop → redact → render → save workflow. Fixtures are deterministic synthetic 3840×2160 desktop-style content (gradient, text and UI panels) and block-colour content with fine noise and partial alpha. The desktop fixture requires Cairo and a Sans font; the second fixture additionally uses NumPy and Pillow. No real desktop data or capture device is read.

Reference run: x86-64 Linux, Python 3.13, Qt 6.12.1 offscreen, Rust 1.85.1 release, shared virtual CPU. Times in ms, **median [min–max]**. Cold = first encode in a fresh process (OS caches not cleared); warm = five further encodes in the same process. Three cold starts per backend, first backend alternated. Values are observations, not promises for other hardware or images.

| Encode only | Cairo cold | Rust cold | Cairo warm | Rust warm | Bytes (Cairo → Rust) |
|---|---:|---:|---:|---:|---:|
| Desktop, opaque | 340 [328–375] | 108 [97–109] | 346 [318–403] | 144 [106–273] | 158,934 → 158,576 |
| Mixed noise and alpha | 3,455 [2,825–3,745] | 2,240 [2,226–2,589] | 3,101 [2,924–3,133] | 2,340 [1,856–2,827] | 20,521,935 → 22,233,741 (+8.3%) |

Default compression is level 4 with adaptive filtering. The fastest tested preset made the desktop fixture **3.5× larger**, so it was rejected. Results may vary with the contents; this is a lossless speed/size tradeoff, not a way to shrink arbitrary PNGs. The installed-application check exercised a crop and a solid redaction and compared pixels from the saved artifact; short tests exercise every valid premultiplied channel/alpha pair, padded buffers, fallback and out-of-budget handling. This is not a physical Wayland capture benchmark.
