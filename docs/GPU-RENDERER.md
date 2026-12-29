# Experimental render-backend qualification

The existing `gpu` Cargo feature enables iced's wgpu backend **in addition to**
tiny-skia. It is not the default build. The editor document and full-resolution
PNG export still use the same Rust compositor; selecting a UI renderer does not
turn image encoding into a GPU operation. There is no reason to switch the default
on the strength of software-GPU numbers alone.

## Build and manually select a backend

```sh
cd native/iced-editor
cargo build --locked --release --features gpu
# Explicit wgpu, with tiny-skia available if that backend cannot initialize:
ICED_BACKEND=wgpu,tiny-skia target/release/pentad-capture-iced /path/to/local.png
# Force tiny-skia with exactly the same application build:
ICED_BACKEND=tiny-skia target/release/pentad-capture-iced /path/to/local.png
```

These are iced 0.14's existing backend-selection variables, not a new Capture
renderer selector. An explicit `ICED_BACKEND=wgpu` is deliberately strict;
`WGPU_BACKEND=vulkan` or `gl` can restrict wgpu's graphics API for diagnosis.
Initialization success is not a guarantee of working capture, swapchain, driver
stability, clipboard or mixed-DPI presentation.

## Reproduce the offscreen comparison

Use the existing synthetic 3840 × 2160 benchmark PNG (the runner reports its SHA256)
and a release **test executable** compiled from the source under test:

```sh
cd native/iced-editor
CARGO_PROFILE_RELEASE_LTO=false cargo test --locked --release --features gpu,proof --lib --no-run
# Use the exact test executable path printed by cargo, not the normal app binary.
cd ../..
python3 docs/benchmarks/compare_iced_backends.py \
  --test-bin /path/to/pentad_capture_iced-TEST-HASH \
  --input /path/to/synthetic-desktop.png \
  --output /path/to/backend-matrix.json --cpus 6,7 --wgpu-backend vulkan
```

For **software Mesa** qualification on a machine without a hardware GPU, pass
`--wgpu-backend gl --software` instead; it explicitly selects Mesa surfaceless EGL
and sets `LIBGL_ALWAYS_SOFTWARE=1`. The runner separately invokes the adapter
probe using the same instance and adapter options as iced's `Headless::new`; it
reports device class and adapter identity, and rejects `--software` unless the probe
confirms a CPU/software adapter. Where several adapters are available, record the list and selected
adapter; physical-device claims need real hardware and a production window.

Each comparison uses the **same executable** for both explicit renderer choices,
asserting `Renderer::name()` so an unavailable wgpu path cannot silently register
a tiny-skia sample. The actual editor widget tree processes the same 30 crop drag
moves, using a fresh renderer per process and preserving its cache across the
crop tool selection. Workloads are zero or eleven committed visible layer types
(the layer fixture matches `tests/layer_bench.rs`); logical viewport 1080 × 740,
1/1.25/1.5/2× sampling scale. Set window-scale state before the first frame and
verify the crop commits while the layer count is preserved. The run rotates
backend order by repetition, takes each process's median and nearest-rank p95
from all 30 events, and reports the median of those per-process statistics.
The raw per-event values, input/proof executable hashes, CPU affinity, backend,
adapter evidence, process-to-first-RGBA, and measured peak process RSS are
preserved in JSON. The first render includes document open/scene construction;
peak RSS is sampled during drag before crop commit. Page caches are normal;
software shader caches are initially empty and shared across the matrix.

This intentionally uses full offscreen RGBA screenshots for each pointer move.
It is not a native `present()` path or display-frame timing. In locked
iced_tiny_skia 0.14.1, the native `window/compositor.rs::present` compares surface
buffer age and layer damage and draws affected regions; the headless screenshot
function instead allocates a complete pixel buffer and mask, renders the entire
frame, and converts all pixels to RGBA. In iced_wgpu 0.14.0, the headless screenshot
creates a source texture and mapped output buffer, submits the GPU commands,
waits for the submission, and reads back the bytes. The locked wgpu `Headless::new`
also chooses MSAA×4, whereas Capture's normal daemon uses the default native
GPU antialiasing setting (off). Native wgpu surface presentation does not use this
full readback. This is a measurement of one
specific **fully synchronized offscreen task**, not a frame-rate prediction.

## Baseline software-adapter findings (December 29, 2026)

[Raw evidence](benchmarks/iced-backends-4k-software-gl.json): the production
baseline in merged `c109173` (before the subsequent CPU optimization) was built
as a release `gpu,proof` test with LTO disabled; the only additional source was
the test harness. The actual wgpu probe enumerated one adapter, llvmpipe
(LLVM 19.1.7, 256-bit), `DeviceType::Cpu`, GL backend, Mesa 25.0.7 with OpenGL
4.5 Core Profile. `/dev/dri` was absent. The two compared renderers therefore
both ran on CPU cores 6 and 7 (AMD EPYC 9V74), with no hardware GPU. All 80
fresh test processes passed; 5 per case, 30 measured moves per process,
2,400 per-event timings. The GPU-enabled release proof also passed 41 ordinary
library tests (7 intentionally ignored). The separately built 31 MiB
GPU-feature production executable starts successfully with `--help`; no native
window or physical GPU is claimed in this run.

| Scale | Visible layers | tiny-skia p50 / p95 ms | wgpu llvmpipe p50 / p95 ms | RSS tiny-skia / wgpu MiB |
| --- | ---: | ---: | ---: | ---: |
| 1× | 0 | 15.54 / 16.39 | 36.47 / 62.89 | 54.8 / 197.5 |
| 1× | 11 | 11.55 / 16.86 | 38.77 / 52.00 | 55.2 / 198.8 |
| 1.25× | 0 | 31.56 / 46.32 | 60.52 / 74.01 | 85.4 / 281.8 |
| 1.25× | 11 | 23.54 / 26.46 | 61.79 / 92.74 | 61.8 / 219.0 |
| 1.5× | 0 | 47.60 / 60.37 | 87.80 / 100.20 | 90.0 / 297.0 |
| 1.5× | 11 | 28.33 / 36.58 | 85.52 / 112.94 | 70.1 / 246.8 |
| 2× | 0 | 85.08 / 123.32 | 159.01 / 231.59 | 102.1 / 352.1 |
| 2× | 11 | 55.46 / 86.60 | 159.95 / 246.92 | 88.7 / 317.4 |

At 1× plain crop, process-to-first-RGBA was 117 ms tiny-skia versus 311 ms
wgpu/llvmpipe; 54.8 versus 197.5 MiB peak process RSS. These are medians, not
physical GPU VRAM or compositor latency. Software wgpu loses on all eight
median snapshot cases, and uses more process memory. That does not predict
hardware wgpu (its work here is performed by Mesa software), so the conclusion
is to preserve tiny-skia as default/fallback and require actual GPU desktop
measurements before changing defaults. The old plain preview's scale-dependent
fallback can also explain why the 11-layer path sometimes renders faster in
this specific benchmark: the committed layers use a bounded cached composite,
whereas the baseline fractional-scale original can use the full source raster.
This is not evidence that adding layers inherently accelerates edits.

## Integrated optimized-source software comparison

After the CPU optimization, the exact integrated GPU+proof executable was
rerun separately on the same canonical 4K scene, 3 fresh processes per
condition; all 48 processes and 1,440 measured pointer moves completed. The
adapter probe again identified the single llvmpipe CPU/GL adapter. The
[optimized-source raw JSON](benchmarks/iced-backends-4k-optimized-software-gl.json)
contains its executable/source identity, adapter details and event samples.
Do not use the pre-optimization numbers as the optimized candidate's results.

| Scale | Visible layers | tiny-skia p50 full readback (ms) | wgpu llvmpipe p50 full readback (ms) | RSS tiny-skia / wgpu (MiB) |
| --- | ---: | ---: | ---: | ---: |
| 1× | 0 | 12.11 | 40.71 | 54.2 / 200.2 |
| 1× | 11 | 10.62 | 43.14 | 54.8 / 200.6 |
| 1.25× | 0 | 18.10 | 58.87 | 60.5 / 218.5 |
| 1.25× | 11 | 19.96 | 67.09 | 61.3 / 218.9 |
| 1.5× | 0 | 28.04 | 88.23 | 68.8 / 245.2 |
| 1.5× | 11 | 30.07 | 97.39 | 69.5 / 246.7 |
| 2× | 0 | 47.11 | 151.48 | 89.8 / 317.5 |
| 2× | 11 | 51.31 | 167.49 | 88.3 / 317.1 |

The optimized CPU backend still outperforms software wgpu on this fully
synchronized offscreen test at all eight conditions. This does not predict a
physical GPU or normal compositor presentation. The default remains tiny-skia.

## Release gates

Report warm and fresh-process startup, incremental native CPU/GPU presentation,
p95 and worst-case interaction time, application RAM and (separately) GPU memory,
export time and exact output pixels on hardware. Test actual Intel/AMD/NVIDIA
where available, including both fractional and 2× scales, 4K screenshots and heavy
layer scenes; keep a software path for unavailable or broken adapters. Only publish
performance claims corresponding to the measured device and scenario. Headless
or virtual-compositor measurements cannot establish input-to-photon performance.
