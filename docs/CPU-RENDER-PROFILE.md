# CPU renderer stages and retained damage

## Scope

The previous experimental Capture build had fast process-to-first-offscreen-RGBA
and low process RSS, but a slower **forced full-frame** CPU repaint/readback than
the Qt reference. That result cannot be equated to native present latency.
The locked iced tiny-skia 0.14.1 backend has separate execution paths:

- `window/compositor.rs::screenshot`: allocate a fresh u32 buffer and clip mask,
  paint a full frame, produce a second RGBA buffer from BGRA pixels.
- `window/compositor.rs::present`: use `softbuffer` buffer age and previous
  renderer layers, compute `damage::diff`/`damage::group`, and draw the damaged
  regions onto a reusable mask and presentation buffer. It neither allocates a
  new full readback buffer nor returns a screenshot on every native frame.

The standalone proof test `cpu_pipeline_4k` instruments the actual widget tree
and locked software renderer. It measures pointer dispatch, queuing the view,
allocating the fresh buffer + mask, native-logical full paint, explicit BGRA→RGBA
conversion, damage computation, and retained-buffer paint. Full and retained
paints alternate on the same renderer so we can compare every pixel. Thus even
its retained paint is **a diagnostic simulation**, not a surface present,
input-to-photon timing or physical GPU measurement. Buffer allocation/conversion
are timed separately; the conversion loop is a standalone approximation of
screenshot readback. Interleaving can affect renderer caches, and the isolated
logical CPU is still part of a shared VM. Use the existing `compare_headless.py`
for the direct Qt/headless comparison; do not compare Qt's headless readback
with these retained-paint numbers.

## Findings and production changes

1. Earlier code cached the committed document composite already, but the
   unannotated image bypassed the fit-size preview cache at any scale other
   than 1.0. That repeatedly filtered an entire source pixmap. The cache now
   uses physical fitted dimensions, one slot with the existing 4,194,304-sample
   bound. A snapped raster draw preserves the source-space interaction map.
   Fully visible prepared source images need no extra clipping layer. The
   conservative explicit crop/redaction clipping remains.
2. The old canvas regenerated the entire selection shade + outline together
   with each annotation. The locked backend's primitive damage list compared
   these as live groups, generating overlapping damage rectangles: the sum of
   their areas often exceeded the viewport. It also missed some old stroke
   edge pixels in the retained-buffer simulation (not document/export errors).
   The static committed frame is now independently cached. Crop gestures
   invalidate a single conservative full-frame cache on a changed source ROI;
   repeated ROI values reuse it. This avoids expensive fragmented mask repaint
   while resizing the selection. Local transient annotations and candidate
   outlines carry padded geometry-cache bounds to cover the actual stroke,
   caps and antialias fringe; spotlight can affect the complete crop. The
   committed source/layers never move while a candidate redaction is dragged.
3. All changes are in the production widget/raster paths. No screenshot-only
   shortcuts or removed functionality. The document compositor/export code
   remains unchanged. We intentionally accept the full-paint overhead of
   additional local geometry groups in the 1× layered case; the retained
   damage gets substantially smaller for local edits. Physical compositor
   latency and driver-dependent GPU behavior still require measurement.

## Paired instrumented matrix

Baseline source [`76bafdda`](https://github.com/maxxxbond/pentad-capture/commit/76bafdda61c0407525abc31f1fd1a63e319ff5ef) (tree `eb6fc20d`, local measurement commit `7945e6d`; production code from merged Capture
revision `c109173` plus the profiler only); optimized source [`9baef723`](https://github.com/maxxxbond/pentad-capture/commit/9baef72393ebe20c295052c83158dbada205c495) (tree `062ea8ce`, local measurement commit `6f5ad42`; production
changes and the two-buffer regression proof). Later proof/doc additions do not
change production code. Both proof binaries optimized with `--features proof`,
`CARGO_PROFILE_RELEASE_LTO=false`; same synthetic 3840×2160 source checksum,
1080×740 logical viewport, 100/125/150/200% scale, 30 moves after a warmed active
press, three fresh processes per condition and alternating old/new order on the
same logical CPU 8. The two scenarios are resizing an ordinary crop from the
original image and dragging a rectangle over 11 committed annotations. The
same helper, same viewport size, same source and same pointer trace are used
for both builds. Sample counts, machine/fixture/executable hashes, all per-move
values, per-process medians and p95 are in the raw JSON.

See the [summary and manifest](benchmarks/cpu-pipeline-summary.json) for all
metrics and raw per-condition files. The raw runner writes a single JSON file;
the archived manifest splits that same JSON into one raw file per scenario.

| DPI | Scenario | Full paint old → new (ms) | Retained paint old → new (ms) | Retained paint p95 old → new (ms) | Damage area old → new (%) |
|---:|:---|---:|---:|---:|---:|
| 1x | crop | 8.45 → 8.07 | 47.34 → 8.26 | 68.45 → 11.22 | 102.13 → 100.00 |
| 1x | layered | 11.56 → 13.29 | 49.62 → 9.70 | 65.77 → 12.97 | 102.13 → 2.15 |
| 1.25x | crop | 26.78 → 14.14 | 188.03 → 14.94 | 272.93 → 18.69 | 102.13 → 100.00 |
| 1.25x | layered | 28.65 → 22.79 | 136.70 → 16.60 | 189.59 → 23.77 | 102.13 → 2.15 |
| 1.5x | crop | 33.93 → 19.56 | 240.70 → 19.17 | 358.66 → 25.49 | 102.13 → 100.00 |
| 1.5x | layered | 39.68 → 30.51 | 194.02 → 23.21 | 257.06 → 30.60 | 102.13 → 2.15 |
| 2x | crop | 62.22 → 38.71 | 433.97 → 39.12 | 534.63 → 52.96 | 102.13 → 100.00 |
| 2x | layered | 78.38 → 51.30 | 347.80 → 37.09 | 641.09 → 51.80 | 102.13 → 2.15 |

For the ordinary 1× crop, the baseline software full-paint stage was
8.45 ms, allocation 1.22 ms and explicit conversion
1.86 ms; dispatch and widget queue were 0.062 and
0.087 ms. In the optimized run, these were 8.07,
1.12, 1.86, 0.057 and 0.081 ms,
respectively. These per-stage medians are not an end-to-end frame median.

The optimized retained path matched the fresh raster **in every one of 720
measured frames** (8 scenarios × 3 fresh processes × 30 moves). The equivalent
old implementation showed deterministic cumulative differences of roughly
53,000–219,000 pixels per 30-frame scenario; these were editor presentation
artifacts, not exported PNG differences. For crop movement, forcing a single
complete damage region trades the nominal dirty area for predictable painting
and correct pixels. For a local new rectangle over 11 layers, the dirty area
shrinks to about 2.15%. Full ordinary paint improves modestly at 1× and much
more at fractional scales; the 1× layered full-paint stage regresses. None of
these ratios is a measured Wayland compositor FPS or drag-to-photon speedup.

## Regression tests and reproduction

The ordinary CPU proof test `retained_software_damage_matches_fresh_frame_at_fractional_scales`
uses a generated 2400×1600 nonuniform alpha image and alternates two framebuffer
slots. It checks every full pixel for 96 frames while cropping, adding a rectangle,
and dragging a horizontal line at 1/1.25/1.5/2×. Local damage must remain under 30%
and document edits must commit correctly. Separate actual widget proofs sample
projected pending rectangle/line stroke ink, check a moved redaction's candidate
outline and verify the old mask remains opaque until release. They also verify
cache refresh across crop commit, logical resize, same-size DPI changes and a
different-aspect replacement document with a persistent renderer and tree.

Build each source version using:

```sh
cd native/iced-editor
CARGO_PROFILE_RELEASE_LTO=false cargo test --locked --release --features proof --lib --no-run
```

Copy the resulting test executables to distinct paths (see Cargo's output).
Run the instrumented measurement on an idle host with the same 4K scene:

```sh
python benchmarks/compare_cpu_pipeline.py --input /path/to/desktop.png \
  --old /path/to/baseline-proof --new /path/to/candidate-proof \
  --cpu 8 --runs 3 --output /tmp/cpu-pipeline.json
```

Ordinary proof tests require no external fixture, native clipboard, display server
or physical hardware. The instrumented benchmark itself requires the explicitly
provided synthetic 4K fixture. Real native compositor tests at mixed-output DPI,
physical frame timings, and physical GPU validation remain release gates.
