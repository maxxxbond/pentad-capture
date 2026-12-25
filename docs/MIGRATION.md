# Capture as a standalone product

The original Pentad Shell remains unchanged at cut d919cbb. This repository owns
the standalone GUI and narrow acquisition paths. The current legacy renderer
and the extracted renderer are byte-identical with origin noted. Before replacing
the shell implementation, pin a reviewed release of the renderer from this repo
and run its original tests, then verify the shell frontend against that artifact.
Do not start a parallel independently-evolving fork of the algorithm.

- **Core**: our acquisition boundary follows its narrow inspect/explicit invoke/
  terminal outcome policy; the Python frontend doesn't need the JS dispatcher
  installed. The app can ask a supported acquisition provider; a failed action
  never implicitly invokes another. The portal provider uses the actual session
  D-Bus service and a pre-subscribed per-request path, verifies the returned
  handle, receives only its Response, and calls Close on pending request stop.
  The portal interface v2 is required; mismatched handles are rejected.
  The provider currently uses an empty parent window identifier (the chooser
  belongs to the desktop, not guaranteed modal to the minimized editor).
- **Tools**: identical public file operation contract. Capture asks the Tools
  v1 catalog and invokes image.ocr on its edited image. No Tools means a disabled
  OCR action, not an installed dependency added without the user.
- **Editor**: ordinary Qt window, private source immutable, editable crop and
  annotation state; both the actual preview PNG and export go through the
  pre-existing renderer. Rendering is synchronous at commit, not performed during
  each mouse move. Large image frame performance remains to be measured.
- **Future recording**: migrate existing recording and replay engines after an
  acquire-source interface is defined; portal ScreenCast + PipeWire for supported
  sessions, negotiate separate mic/system sources without claiming they are always
  available. Test explicit source chooser, stream loss, cancellation, finalize and
  audio track labels.
- **Long capture**: separate desktop acquisition from scrolling coordination and
  stitcher. Never inject scroll in a restricted session without a permitted API;
  manual scrolling is a fallback UI design to evaluate.
- **Next UI features**: reuse existing renderer types, port old editing contract
  tests; add QR/OCR/copy and export as exact edited image receipts. No global
  hooks in the first app.

Official portal specifications:
[Request](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html) and
[Screenshot](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Screenshot.html).
