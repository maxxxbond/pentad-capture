# Rust/iced parity checklist

This checklist distinguishes the existing standalone Capture application from the
Pentad Shell screenshot experience. The new executable must keep local/offline
operation and explicit acquisition/export. A visible tool is not considered
ported until its actual pointer/keyboard workflow, exported pixels and undo
behavior are tested. Avoid presenting a placeholder for an unavailable feature.

## Editor: Shell reference

Reference: `quickshell/features/screenshot/ScreenshotToolbar.qml`,
`ScreenshotCanvas.qml`, `ScreenshotInspector.qml`, `ScreenshotLayers.qml`,
`ScreenshotEditor.qml` and `logic/screenshot.mjs` in Pentad Shell.

- **Selection:** selection/crop frame; eight resize handles, move, accurate
  logical → source pixel coordinates, outside dimming, independent export.
- **Drawing:** brush, translucent highlight, line/arrow preserving directional
  endpoints, rectangle, ellipse, editable text, numbered step, solid redact,
  blur/pixelate, focus/spotlight. Preserve source, ordering and alpha semantics.
- **Layers:** stable layer identity; visually topmost-first, selected layer,
  default/user label, rename, visibility, lock, stacking order, delete; undo/redo
  including layer mutations, not full-image bitmap snapshots. Hidden layers
  contribute no pixels; locked layers cannot be accidentally changed.
- **Inspector:** contextual color, stroke, size, line style and cap choices,
  text/step values; selection changes reflect stored layer properties. Controls
  must not show options that do nothing. Text entry/modal state captures relevant
  keys; Escape cancels an uncommitted gesture rather than modifying the document.
- **Dock:** original Pentad Shell symbols, with the verified shortcut in each hint; stable targets,
  disabled/selected/working status; move between edges, waterline between tool
  groups; compact overflow exposing actual actions without tiny hit areas.
- **Advanced canvas:** zoom/pan, selection of existing unlocked visible layers,
  path handles/bend editing, keyboard/Shift constraints, dimension label. These
  are separate parity items; correctly exporting a shape does not prove its
  complete interactive manipulation.
- **Actions:** explicit Open/New, Undo/Redo, Save PNG/Copy, close confirmation.

## Standalone Qt reference

Reference: `src/pentad_capture/model.py`, `gui.py`, `editor_widgets.py`,
`engine/pentad_screenshot.py`, `tools_client.py`, `native_capture.py`, `portal.py`.

- Local QR scan of the edited image (capability-dependent), decoded payload and
  bounds; do not auto-open links or automatically copy the decoded result.
- Local OCR through compatible Pentad Tools, explicit request, private temporary
  edited PNG, capability-dependent; no network or host escape.
- Pin edited preview in a separate window; compositor-specific always-on-top
  behavior must be described as such; pin is a snapshot, not an implicit export.
- Capture: interactive Screenshot Portal chooser, explicit grim/slurp when
  available, optional countdown (0/3/5/10 s), cancellation/denial terminal.
- Copy and Save use the same rendered pixels; do not overwrite originals or
  existing output files. Maintain the established exact Cairo goldens for
  earlier crop/redact/alpha paths.

## Shell integration, separate from the editor

The Shell also has Stash/Edit/OCR live text/translate/image-search/QR/pin, capture
history with thumbnails/OCR query, screenshot/record/long/color modes, and
compositor-specific capture overlays. These require explicit integrations and
live platform checks; they are not automatically available merely because the
Rust editor has a Layers panel. Recording/replay and scrolling capture were
explicitly outside the published standalone Capture RC1 scope.

## Current experimental implementation

- Implemented: all 11 annotation types render exported pixels; editable layers,
  visibility, lock, name, reorder via direct row drag or arrows, delete; text and
  line cap/dash controls; whole-layer movement, endpoint and bend manipulation;
  undo/redo; full/compact rail with visible actual shortcuts. Pending movement shows an outline until release,
  and pixelation commits on release (no full recomposition during drag).
- Implemented: explicit optional local QR/OCR (real synthetic helper tests), result
  copy only on request, and native Pin snapshot window (headless event-routing
  proof only). Source admission and Portal/grim fallback behavior unchanged.
- Remaining: independent drag placement of layer panel (currently automatically
  beside crop), zoom/pan **and selection size label**, capture countdown, full
  live compositor/display/clipboard/Pin validation and Shell-only actions listed
  above. Test scope, not the presence of a button, determines readiness.

## Acceptance

Retain current crop/redaction, exact PNG/alpha, cancellation, portal/clipboard,
source admission, optical alignment, keyboard/drag, narrow layout and
100/125/150/200% proof tests. Add per-operation core golden/pixel assertions,
ordered layer tests, actual widget interactions with no hidden edit/export and
narrow overflow checks. Record frame and export measurements against the same
4K fixture; note software headless versus live compositor limitations. A portable
core test does not establish that Windows/macOS acquisition is supported.
