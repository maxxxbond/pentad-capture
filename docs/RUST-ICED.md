# Experimental Rust + iced Capture editor

The existing standalone Qt/Cairo 0.1.0rc1 implementation is the
pixel/performance reference and the packaged application. The visual reference
is the current Pentad Shell screenshot editor (floating icon dock and crop
selection), not the older standalone Qt toolbar layout. This experiment is a
separate executable and does not replace
`pentad-capture`, register shortcuts, install packages, or modify the desktop.
The first milestone is **open/capture → crop or solid redact → copy or save**.
The remainder of the Qt feature set is deliberately not represented as working
in the Rust editor yet.

## Build and run

Use a Rust toolchain compatible with the locked dependencies (Rust 1.89 or
newer; the experiment was developed with Rust 1.101.0) and your distro's normal
Wayland/X11 graphics and XDG Desktop Portal runtime. From the repository:

```sh
cd native/iced-editor
cargo build --locked
cargo run --locked --bin pentad-capture-iced -- /path/to/local.png
```

Run without a path to start empty. `PENTAD_CAPTURE_THEME=dark` or `light`
selects the same palette as Capture; the default follows the platform theme.
The CPU renderer uses iced's tiny-skia backend, not Qt. The opt-in `gpu`
feature is an experiment for future accelerated-renderer testing, not a
verified performance claim. The app does not bundle QML or require Pentad Shell.
An explicit local file dialog uses the native platform's normal mechanism.

## Preview from the actual editor renderer

![Rust editor in the dark theme](screenshots/iced-editor.png)

![Compact light-theme editor](screenshots/iced-compact.png)

![Right-edge dock](screenshots/iced-side-dock.png)

These are rendered by the production iced widgets against a synthetic source image,
not design mockups. The selection has eight resize handles and the floating dock
can be moved to any edge. Only functional controls in the first milestone are shown. The polished native
symbols use one 24-unit optical grid and consistent, lighter 1.65-unit stroke weight, state-aware
ink, a distinctly filled Copy action and standard Shell timing for delayed hints.
The 320–1080-point layouts, enabled/disabled states and both palettes are tested.
The contrast test applies the Shell's APCA design-token thresholds to the actual
button backgrounds and inks. Each asymmetric glyph has individual optical offsets;
SVG placement is snapped to the physical-pixel grid before rendering (the CPU
backend previously truncated a fractional dock origin, shifting icons up/left).
The real widget proof computes the contrast-weighted ink centroid, including
pending, at 320/380/620/1080 logical points, dark/light and 1/1.25/1.5/2×.
Across 352 samples the maximum radial offset was 0.64 logical pixels, see
[raw optical measurements](benchmarks/iced-optical-centres.json). The test
threshold allows unavoidable pixel quantization, not merely centered SVG boxes. Escape cancels an active drag and restores the
prior dock; editor shortcuts cannot modify or export behind the capture menu.

## Architecture

- `document.rs`: one shared decoded source raster; source-relative, half-open,
  bounded pixel rectangles; undo/redo as operations rather than full image
  snapshots. Opaque solid redaction is deliberately distinct from blur. PNG
  output is rendered from the full-size source, clipped to the selected crop;
  the original remains unchanged and new files never overwrite existing files.
- `ui.rs` / `ui/`: production iced editor using the existing Geist font and
  Capture icons under their existing license notices. The fitted source image, selection frame, floating dock and edit/gesture overlays
  are separate from export rendering. At a known 1× native scale, a single
  fit-sized premultiplied-alpha-aware preview (at most 4,194,304 samples) is
  cached by source identity and size; dragging does not repeat 4K CPU resampling.
  Unknown or fractional/higher scale uses the established full-resolution
  preview path. Source geometry and exact full-size export remain unchanged. Viewport
  points map to original-image pixel coordinates, not screen coordinates.
- `platform.rs`: capture and clipboard are separate from editor logic. Linux
  acquisition uses the desktop Screenshot Portal chooser, or explicit local
  grim/slurp modes only when their prerequisites are detected. Failures,
  cancellations and denials are not silently retried by a different backend.
  The editor remains usable with existing PNGs when capture is unavailable.

A successful copy means the platform clipboard accepted the edited output;
actual ownership and persistence are compositor/clipboard-manager dependent.
No automatic screen capture, clipboard read, upload or opening of links occurs.

### Linux compatibility to verify before release

| Desktop / session | Intended acquisition path | Native end-to-end status |
| --- | --- | --- |
| GNOME Wayland | Portal chooser (available modes decided by desktop) | Not yet physically verified |
| KDE Plasma Wayland | Portal chooser (available modes decided by desktop) | Not yet physically verified |
| Sway | Portal chooser, or explicit grim/slurp if protocols are available | Not yet physically verified |
| Hyprland | Portal chooser, or explicit grim/slurp if protocols are available | Not yet physically verified |
| Niri | Portal chooser, or explicit native path only if capabilities are actually advertised | Not yet physically verified |
| X11 | Compatible portal chooser; open local PNG otherwise | Not yet physically verified |

A portal chooser is not a guarantee of screen, window or area selection. The
explicit grim screen mode requests the whole desktop; region capture forwards
slurp's logical rectangle without applying a second scale conversion. Multi-output
and mixed / fractional-DPI acquisition require live compositor validation.
Windows and macOS capture adapters remain future work; portable rendering is
not a claim that capture or clipboard has been tested on those platforms.

## Initial 4K core measurement

The same synthetic 3840 × 2160 PNG was decoded, cropped to 3648 × 2052 and
solid-redacted, then encoded in each implementation. Five fresh processes and
10 warm iterations per backend; pinned to a single CPU, rotated backend order,
normal page cache. Medians from the [raw checksummed samples](benchmarks/iced-core-4k.json):

| Metric | Rust document | Current RC1 with native PNG | Cairo-only fallback |
| --- | ---: | ---: | ---: |
| Fresh process document open | 49.2 ms | 212.4 ms | 243.2 ms |
| Warm document open | 42.8 ms | 222.0 ms | 202.1 ms |
| Warm edited PNG render/encode | 77.8 ms | 105.3 ms | 318.2 ms |
| Peak process RSS | 33.9 MiB | 85.6 MiB | 85.2 MiB |
| PNG bytes | 121,039 | 121,057 | 123,344 |

Every decoded result had the same RGBA hash. These are **core-only** measurements,
not desktop cold-start, drag-to-photon, filesystem sync or clipboard transfer.
The current native PNG encoder is already Rust, so the improvement reflects a
more direct document representation and export pipeline, not merely a different
language. Reproduce with `native/iced-editor/tests/benchmark_document.py`; the
script explicitly requires the native reference encoder for its native baseline.

## Initial 4K GUI measurement (offscreen)

Five paired fresh processes on one logical CPU, alternating order, with the same
4K synthetic PNG at 1080 × 740 logical pixels, 100% scale and 30 drag events.
The optimized iced proof binary used `CARGO_PROFILE_RELEASE_LTO=false`. The
reference is the installed RC1 standalone Qt editor with its native PNG encoder.
See [raw samples](benchmarks/iced-gui-4k.json) and `benchmarks/compare_headless.py`.

| Metric (median) | RC1 Qt | Rust/iced CPU renderer |
| --- | ---: | ---: |
| Process → first offscreen RGBA | 847.2 ms | 126.9 ms |
| Peak process RSS | 189.0 MiB | 78.5 MiB |
| Pointer dispatch | 0.059 ms | 0.031 ms |
| Pointer dispatch + full RGBA repaint/readback | 6.54 ms | 18.15 ms |
| Median of per-run repaint p95 | 9.18 ms | 25.99 ms |

Fresh-process timings vary across runs. Startup and memory improve in this test,
but CPU full-frame repaint/readback is slower. These two editor layouts also differ
in their layers and controls. This does **not** establish native frame latency or
an overall speedup; GPU/dirty-layer performance and clipboard round-trip latency
are open release gates. Do not market the experimental editor as a faster
replacement until those are verified on actual desktop sessions.

## Follow-up optimization and icon polish

The second benchmark corrects the warmup and peak-RSS boundary: both contenders
warm **after** mouse press and measure before crop commit; the first iced revision
was rebuilt from commit `23b7fd7` with only these benchmark protocol adjustments.
The updated script rotates three contenders for seven fresh processes each on one
CPU. The [raw evidence](benchmarks/iced-gui-4k-polished.json) includes the source
and executable hashes. Same 4K source, 1080 × 740 at 1×, 30 moves.

| Metric (median) | Qt RC1 | First Rust/iced | Optimized Rust/iced |
| --- | ---: | ---: | ---: |
| Process → first offscreen RGBA | 1219.1 ms | 116.6 ms | 119.1 ms |
| Peak process RSS | 189.0 MiB | 78.5 MiB | 51.8 MiB |
| Pointer dispatch | 0.070 ms | 0.035 ms | 0.033 ms |
| Pointer dispatch + full RGBA repaint/readback | 7.97 ms | 21.63 ms | 13.72 ms |
| Median of per-run repaint p95 | 13.01 ms | 69.08 ms | 18.33 ms |

Against the protocol-matched first Rust build, full repaint/readback drops by
36.6% and measured peak RSS by 34.0%, with similar startup. Qt remains faster at
full CPU repaint/readback. The lab timings vary, and the headless renderer allocates
a fresh full-window buffer and converts it to RGBA each time; native compositor
presentation, fractional-DPI latency, GPU results and real clipboard transfer
are not established. The original source raster and pixel-exact export are unchanged.

## Validation and release gate

Run tests separately, with the GUI proof harness opt-in:

```sh
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features platform
cargo test --locked --features proof
```

The final local optimized test run passed 37 tests (including 11 actual UI proof
groups), zero failures; two host integrations and two opt-in benchmarks were
ignored by default. Hosted CI must still establish private D-Bus/X11 fixture
results, and live compositor capture remains to be tested.

The Cairo comparison uses the current implementation as the pixel oracle, not
a new approximation. Compare the same synthetic 4K scene, exact edits and output
pixels. Record subprocess startup, decode, interaction/render and export metrics
separately. Do not equate headless render times with a real compositor frame or
an OS clipboard round trip. Before making this the normal Capture executable:

1. Pass physical capture and paste tests on the Linux matrix above, including
   cancellation/denial, delayed requests, missing dependencies and mixed DPI.
2. Port and verify the remaining annotation tools, QR/OCR, pinning and existing
   workflow/accessibility behavior. Keep the Qt reference until parity holds.
3. Review the locked third-party licenses and reproducible packages, validate
   signed native and Flatpak artifacts, and add separate platform adapters and
   tests before advertising Windows/macOS support.

Primary references: [iced canvas](https://docs.rs/iced/0.14.0/iced/widget/canvas/),
[XDG Screenshot Portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Screenshot.html),
[XDG Request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html),
[arboard clipboard ownership](https://docs.rs/arboard/latest/arboard/struct.Clipboard.html).
