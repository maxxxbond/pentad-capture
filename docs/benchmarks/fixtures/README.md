# Canonical public benchmark fixtures

These images contain only synthetic geometric desktop content; no personal desktop
or real capture. They are checked in as exact test inputs so local fonts and PNG
encoder versions do not change the checksum. Upstream generation logic for 4K is
`benchmarks/png_export.py::fixture(path, 'desktop')` (Cairo). The smaller input was
created by resampling that exact RGBA file to 1920 × 1080 with Pillow Lanczos,
using PNG compression level 6.

| File | Dimensions | SHA-256 |
| --- | --- | --- |
| `desktop-4k.png` | 3840 × 2160 | `0b8e4e0f0726456a69a461578fd6b0fd275072a7e0b22a274db10325b1c71079` |
| `desktop-1080.png` | 1920 × 1080 | `46283772439d71c786143e3f648a6975d7a850779319dfb209dcff498d9b738b` |

Use the same file within a paired comparison, and record its hash. 1080p is a
separate lower-source-size workload, not a proof of performance on low-end PCs.
