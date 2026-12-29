# Integrated renderer qualification: controlled 4K and 1080p

## Scope

These runs compare the existing Qt/Cairo 0.1.0rc1 reference with its native PNG
encoder, the previous Rust/iced editor (merged `c109173`) and the current
optimized candidate. They use the actual editor widgets and complete offscreen
RGBA readback after 30 crop drag mouse moves. They are **not native compositor
latency**. The final candidate remains experimental. Qt stays packaged.

The 4K reference and previous candidate appear in the same 15 rotated fresh
processes per build; the new 1080p workload uses 30 rotated fresh processes each
for Qt and optimized Rust. The source is the corresponding canonical synthetic
PNG, 1080×740 logical viewport at 1×, warmed active mouse press, normal OS cache,
same logical host CPU 8 (AMD EPYC 9V74 cloud VM). Rust optimized CPU proof
was built release with LTO disabled; proof executable SHA-256
`d6c672d412f38b4e9db716e9782fb72543b2e775efc371c759f20e285c064769`.
The old Rust proof hash is in the 4K JSON. Normal packaged builds, physical
compositor latency and actual older consumer Intel/AMD CPUs remain different
conditions. We do not extrapolate these cloud lab results to low-spec machines.

## Results

| Source | Implementation | n | Process-to-first RGBA median, min–max (ms) | Peak process RSS median (MiB) | Full repaint/readback median (ms) | Median of per-run p95 (ms) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 4K | Qt RC1 | 15 | 636.14 (546.9–1071.3) | 189.06 | 6.18 | 11.99 |
| 4K | Previous Rust | 15 | 99.39 (80.5–201.2) | 53.41 | 11.48 | 14.04 |
| 4K | Optimized Rust | 15 | 100.13 (81.1–141.1) | 53.41 | 11.36 | 15.74 |
| 1080p | Qt RC1 | 30 | 425.08 (350.9–793.3) | 117.91 | 4.32 | 6.30 |
| 1080p | Optimized Rust | 30 | 62.60 (55.5–214.9) | 29.62 | 11.57 | 15.84 |

Raw 4K and 1080p measurements:
[4K JSON](benchmarks/iced-gui-4k-cpu-optimized.json),
[1080p JSON](benchmarks/iced-gui-1080p-cpu-optimized.json).

The paired 4K result gives approximately 84% lower process-to-first-offscreen-RGBA
and 72% lower peak RSS than Qt. The final optimized Rust and previous Rust had
similar first-frame and RSS medians. The 1080p result gives approximately 85%
lower time and 75% lower RSS than Qt. Full-frame readback remains slower on
both source sizes. At 4K, previous/new Rust full readback is nearly the same
(11.48 → 11.36 ms), with an increased per-process p95 median (14.04 → 15.74 ms).
Do not choose the higher Qt startup value from an older test to inflate current
performance ratios. Each experiment reports its own raw distribution and n.

The [CPU stage profiler](CPU-RENDER-PROFILE.md) separately demonstrates that the
optimized production damage/cache path paints much less work for local edits and
retains correct pixels. Its single-/double-buffer simulations are not a direct
Qt comparison and cannot be substituted for measured native presentation. The
[GPU backend study](GPU-RENDERER.md) is software llvmpipe qualification only.

## Reproduction

Use the canonical images under `docs/benchmarks/fixtures/`; the same exact
SHA-256 is required within a pair. Build the optimized proof executable from the
reviewed source, `CARGO_PROFILE_RELEASE_LTO=false cargo test --locked --release
--features proof --lib --no-run`, and retain the reference Qt RC1 installation
including its optional native PNG encoder. For previous Rust use the old proof
binary from the known pre-optimization source. The older proof requires the 4K
fixture; do not make a claim about a missing previous-Rust 1080p run.

```sh
python benchmarks/compare_headless.py --input docs/benchmarks/fixtures/desktop-4k.png \
  --qt-python /path/to/qt-venv/bin/python --qt-pythonpath /path/to/reference-package \
  --iced-test-bin /path/to/optimized-proof --iced-baseline-bin /path/to/previous-proof \
  --cpu 8 --runs 15 --output /tmp/4k.json
python benchmarks/compare_headless.py --input docs/benchmarks/fixtures/desktop-1080.png \
  --qt-python /path/to/qt-venv/bin/python --qt-pythonpath /path/to/reference-package \
  --iced-test-bin /path/to/optimized-proof --cpu 8 --runs 30 --output /tmp/1080p.json
```

Run at idle; select a valid CPU on your host. A fresh process is not an artificially
cleared OS page cache. Peak process RSS is a high-water mark, not steady-state PSS.
For additional native testing on Hyprland use the explicit opt-in
[native window benchmark](benchmarks/native-startup-readme.md), which measures only
observed mapped-window time and sampled process-group memory, not photons.

## Validation

Final CPU-feature proof: 61 ordinary tests pass (44 library, 10 document,
7 layers), no failures, nine intentional opt-in ignores across suites. Two
additional actual local OCR/QR helper tests pass on synthetic edited data. 12
Python benchmark-tool tests pass on controlled input; their fake compositor
responses are not live session measurements. The CPU production release binary
builds, `--help` succeeds, no missing shared libraries reported by `ldd`.
The optional GPU+proof build succeeds and 43 ordinary GPU-feature library tests pass (the CPU-specific retained-buffer test is excluded in that feature configuration). The final software-backend matrix completes 48 fresh runs. Physical acquisition, clipboard, Pin,
mixed-output DPI, actual Intel/AMD/NVIDIA and competing-editor comparisons still
require their corresponding real-session runs. No new package is published.

## Recreate the infographic cards

Optional Pillow and the checked-in Geist font can render 16:9 and 9:16 images
using [`chart.py`](benchmarks/chart.py) for the paired Qt/Rust results and
[`retained_chart.py`](benchmarks/retained_chart.py) for the CPU damage and software
wgpu matrices. The bar scales begin at zero, and separate measurement types
are not shown on a combined axis. The retained plot reads `cpu-pipeline-summary.json`;
pass `--gpu` with `iced-backends-4k-optimized-software-gl.json` to plot the actual
software adapter qualification.
