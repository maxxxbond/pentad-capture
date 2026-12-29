# Native UI test image

`neutral.png` is the synthetic 1200×740 geometric sample used to prepare the
existing Qt editor screenshots. It contains shapes, color swatches, and the
words “Sample / Capture test image”. It is not a desktop capture.

The Rust UI tests load those pixels into the actual production editor. Set
`PENTAD_CAPTURE_PROOF_DIR` to an output directory if you want to write PNGs
of the native headless renderer's frames. The tests do not acquire a screen
or contact a system clipboard.
