# The Rust + iced Capture editor

This is the main Capture editor, still an alpha. The earlier standalone
Qt/Cairo 0.1.0rc1 implementation is the pixel/performance reference. The visual reference
is the current Pentad Shell screenshot editor (floating icon dock and crop
selection), not the older standalone Qt toolbar layout. It is a
separate executable: it does not overwrite
`pentad-capture`, register shortcuts, install packages, or modify the desktop.
The initial crop/redact/copy/save milestone has been expanded to the **11
annotation modes and non-destructive layer editing**, including contextual style
controls, direct layer reordering and local QR/OCR/Pin actions. The native
editor remains experimental: inspect the [parity checklist](RUST-ICED-PARITY.md)
for exact capabilities, remaining items and release gates.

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

![Real annotations and layer panel](screenshots/iced-layers.png)

![Compact tool picker](screenshots/iced-tool-picker.png)

![Selected layer inspector](screenshots/iced-inspector.png)

These are rendered by the production iced widgets against a synthetic source image,
not design mockups. The selection has eight resize handles and the floating dock
can be moved to any edge. The full tool rail and compact More picker expose functional controls. The polished native
symbols now use the actual Pentad Shell Material Symbols Rounded FILL1 source
artwork (31 assets verified byte-for-byte, [provenance](../native/iced-editor/assets/shell/SOURCES.json)),
18-point glyphs and 28-point targets, with subtle state-aware sage ink and the
Shell's delay for passive hints. The three application-specific progress/dash/cap
symbols retain their local artwork. The hints share a canonical
shortcut mapper with actual keyboard dispatch, including all 13 tools (V/C/B/H/L/A/R/O/T/N/X/P/F),
K for Layers and M for More. The Shell defaults R=Rectangle and X=Redact are preserved;
Ctrl+O/Z/Shift+Z/C/S remain action shortcuts. Compact More shows the actual bindings
next to the tool names; the rail itself carries icons only, and no key is shown for an unbound action.
The 320–1080-point layouts, enabled/disabled states and both palettes are tested.
The contrast test applies the Shell's APCA design-token thresholds to the actual
button backgrounds and inks. Each asymmetric glyph has individual optical offsets;
SVG placement is snapped to the physical-pixel grid before rendering (the CPU
backend previously truncated a fractional dock origin, shifting icons up/left).
The real widget proof computes the contrast-weighted ink centroid, including
pending, at 320/380/620/1080 logical points, dark/light and 1/1.25/1.5/2×.
The previous 11-glyph thin set had 352 samples and maximum radial offset of 0.64 logical pixels; see
[raw optical measurements](benchmarks/iced-optical-centres.json). The earlier expanded custom rail is covered by [its own 448 native ink measurements](benchmarks/iced-full-optical-centres.json), maximum radial offset 0.73 logical px. The actual Shell glyphs and visible captions have [a separate 448 sample native proof](benchmarks/iced-shell-icons-centres.json), maximum radial optical offset 0.59 logical px using the glyph slot rather than caption pixels. Caption readability and key dispatch are checked separately. The test
threshold allows unavoidable pixel quantization, not merely centered SVG boxes. Escape cancels an active drag and restores the
prior dock; editor shortcuts cannot modify or export behind the capture menu.

## Architecture

- `document.rs`, `annotation.rs` and `composite.rs`: one shared immutable decoded
  source raster, stable ordered layers and bounded history of shared metadata, not
  full image snapshots. Source-relative crop and all 11 annotation types, layer
  visibility/lock/rename/reorder/delete and geometry/style editing. Export/preview
  share the native compositor; earlier crop/redact/alpha paths retain exact Cairo
  golden coverage, while new antialiased vectors/text use tiny-skia and cosmic-text.
  Solid redaction is distinct from pixelation. Source-sampling pixelation cannot
  mix pixels from outside the rendered crop or from beneath visible solid masks
  into neighboring visible pixels; paired-secret tests check byte invariance.
  The original remains unchanged; Save does not overwrite existing files.
- `ui.rs` / `ui/`: production iced editor using the existing Geist font and
  Capture icons under their existing license notices. The fitted source image, selection frame, floating dock and edit/gesture overlays
  are separate from export rendering. At a known native scale, a single
  physical-fit-sized premultiplied-alpha-aware preview (at most 4,194,304 samples)
  is cached by source identity and dimensions; dragging does not repeat 4K CPU
  resampling at fractional DPI. Unknown scale, magnification and oversized
  surfaces retain the full-resolution source path. A fully visible fitted source
  needs no additional renderer clip layer; crop-only/redacted overlays still use
  explicit clipping. Committed layered previews are bounded and cached
  by source identity, revision and viewport. Dragging shows transient geometry
  without recompositing the complete screenshot for every pointer position; a
  moved layer is outlined until release and pixelation commits on release. Source
  geometry and full-size export remain unchanged. The static crop frame/mask
  has its own geometry cache, and each dynamic annotation has conservative
  padded damage. Changing crop bounds invalidates one full-frame cache (instead
  of multiple overlapping shade damages). The actual software damage algorithm
  is covered by retained-vs-fresh pixel tests with a two-buffer age. Viewport
  points map to original-image pixel coordinates, not screen coordinates.
- `platform.rs`: capture and clipboard are separate from editor logic. Linux
  acquisition uses the desktop Screenshot Portal, or explicit local
  grim/slurp modes only when their prerequisites are detected. Where the compositor
  has no region tool, the portal gives one picture of the desktop and `ui/picker.rs`
  lets the user choose the area on it; that picture's file is removed once read. Failures,
  cancellations and denials are not silently retried by a different backend.
  The editor remains usable with existing PNGs when capture is unavailable.
  Optional compatible Pentad Tools QR (ZBar) and OCR (Tesseract) consume only
  a private temporary edited image, on explicit request. Results are not opened
  or copied automatically. Pin is a bounded immutable edited snapshot in a
  separate native window; always-on-top depends on the compositor.

A successful copy means the platform clipboard accepted the edited output;
actual ownership and persistence are compositor/clipboard-manager dependent.
No automatic screen capture, clipboard read, upload or opening of links occurs.

### Linux compatibility to verify before release

| Desktop / session | Intended acquisition path | Native end-to-end status |
| --- | --- | --- |
| GNOME Wayland | One portal picture, area selected on it in Capture; or the portal chooser | Ubuntu 26.04, GNOME 50, one display at 100% in a virtual session: permission, selection, Esc, Print key, copy |
| KDE Plasma Wayland | One portal picture, area selected on it in Capture; or the portal chooser | Not yet physically verified |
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

## Initial layered 4K core smoke benchmark

Opt-in `native/iced-editor/tests/layer_bench.rs` uses the same synthetic 4K source,
11 visible annotation types, 3648 × 2052 crop, and a 1080 × 608 preview. One
optimized process pinned to CPU 8: open 41.7 ms, adding the 11 layers 0.006 ms,
first preview 26.6 ms, median of seven warm previews 19.0 ms, median of three
full RGBA renders 63.8 ms, PNG 104.0 ms, process peak RSS 69.0 MiB. This is a
core-only smoke result, not a paired Qt comparison for this more complex scene.

## Full toolbar regression measurement

The complete annotation editor was measured on the same plain crop-drag 4K scene
with the thin-editor build as the protocol-matched baseline. Five fresh processes
per contender, rotated on the same pinned CPU. These results do not describe
layered presentation latency; the layered core smoke benchmark is separate.

| Metric (median) | Qt RC1 | Thin prototype | Full Rust/iced editor |
| --- | ---: | ---: | ---: |
| Process → first offscreen RGBA | 675.9 ms | 119.7 ms | 111.8 ms |
| Peak process RSS | 189.0 MiB | 52.0 MiB | 52.5 MiB |
| Pointer dispatch + full RGBA repaint/readback | 7.73 ms | 14.27 ms | 14.07 ms |

See the [raw checksummed samples](benchmarks/iced-gui-4k-full-editor.json).
Adding the full dock did not measurably slow this paired CPU-crop scenario;
Qt remains faster at full offscreen repaint/readback. Native compositor latency
is still not established.

## Actual Shell icons and key captions performance check

Five rotated same-source 4K plain crop runs, with the full-editor pre-caption
binary as the baseline (core annotations remain unchanged). Median process-to-first
RGBA: Qt 1148.8 ms, old full iced 135.0 ms, new Shell-icon iced 111.7 ms. Median
pointer + full repaint/readback: 7.86 / 15.35 / 13.54 ms, respectively. Peak RSS
189.0 / 52.4 / 53.2 MiB. [Raw samples](benchmarks/iced-gui-4k-shell-icons.json).
This does not claim true compositor latency; icon captions did not cause a
median full-frame regression in this paired software test.

See also the [CPU stage profiling and damage experiment](CPU-RENDER-PROFILE.md),
which separates full software paint from allocation/conversion and retained-buffer
software damage. These are not physical compositor latency measurements.

## Validation and release gate

Run tests separately, with the GUI proof harness opt-in:

```sh
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features platform
cargo test --locked --features proof
```

The final Shell-icon-and-key-caption optimized run passed 58 tests (including 17 actual UI proof
groups) with zero failures and seven intentional opt-in skips. Two additionally
executed real local QR and OCR tests passed (actual ZBar and Pentad Tools with
Tesseract on synthetic cropped/redacted inputs). Two host integrations and three
opt-in benchmarks are not part of the ordinary test run. Previous thin-editor
CI passed private D-Bus and Xvfb clipboard checks; the new layer/service revision
still needs its own hosted CI and physical compositor validation.

The Cairo comparison uses the current implementation as the pixel oracle, not
a new approximation. Compare the same synthetic 4K scene, exact edits and output
pixels. Record subprocess startup, decode, interaction/render and export metrics
separately. Do not equate headless render times with a real compositor frame or
an OS clipboard round trip. Before making this the normal Capture executable:

1. Pass physical capture and paste tests on the Linux matrix above, including
   cancellation/denial, delayed requests, missing dependencies and mixed DPI.
2. Verify fully native Pin/paste and remaining workflow parity (zoom/pan,
   independent layer-card placement, capture countdown and any required Shell
   integration). The opt-in QR/OCR real-helper tests passed locally on synthetic
   edited inputs; the native UI proof uses controlled results, not real compositor
   or clipboard services. Keep the Qt reference until parity holds.
3. Review the locked third-party licenses and reproducible packages, validate
   signed native and Flatpak artifacts, and add separate platform adapters and
   tests before advertising Windows/macOS support.

Primary references: [iced canvas](https://docs.rs/iced/0.14.0/iced/widget/canvas/),
[XDG Screenshot Portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Screenshot.html),
[XDG Request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html),
[arboard clipboard ownership](https://docs.rs/arboard/latest/arboard/struct.Clipboard.html).

## Further renderer qualification

See [integrated 4K/1080p comparison](RENDERER-OPTIMIZATION-RESULTS.md), [CPU retained-damage analysis](CPU-RENDER-PROFILE.md), [optional GPU backend qualification](GPU-RENDERER.md), and [competitor measurement protocol](benchmarks/COMPETITOR-PROTOCOL.md). The [canonical fixtures](benchmarks/fixtures/README.md) include 4K and 1080p synthetic sources. Native Hyprland first-observed-window sampling has a [separate opt-in runner](benchmarks/native-startup-readme.md); no physical results are claimed.
