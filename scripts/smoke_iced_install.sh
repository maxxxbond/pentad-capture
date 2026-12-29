#!/usr/bin/env bash
# Real installed editor, synthetic PNG and clipboard on an isolated X11 Xvfb.
# Run under dbus-run-session + xvfb-run; no physical screen or user clipboard.
set -euo pipefail
binary=/usr/bin/pentad-capture-iced
work=$(mktemp -d)
pid=
cleanup() {
  if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT
export PENTAD_CAPTURE_THEME=dark
unset WAYLAND_DISPLAY
export WINIT_UNIX_BACKEND=x11
python - "$work/sample.png" <<'PY'
from PIL import Image
import sys
im = Image.new("RGBA", (96, 64))
im.putdata([(x * 2, y * 3, (x + y) % 256, 255) for y in range(64) for x in range(96)])
im.save(sys.argv[1])
PY
original=$(sha256sum "$work/sample.png")
"$binary" --help | grep -q 'pentad-capture-iced'
"$binary" "$work/sample.png" >"$work/editor.log" 2>&1 &
pid=$!
wid=
for ((n=0; n<120; n++)); do
  if ! kill -0 "$pid" 2>/dev/null; then cat "$work/editor.log"; exit 1; fi
  # The filename is added to the title only after the actual image loads.
  wid=$(xdotool search --onlyvisible --name '^sample\.png · Pentad Capture$' | head -n1 || true)
  [[ -n $wid ]] && break
  sleep .25
done
if [[ -z $wid ]]; then cat "$work/editor.log"; echo "Installed editor did not open fixture" >&2; exit 1; fi
xdotool windowfocus --sync "$wid"
xdotool key --clearmodifiers ctrl+c
copied=
for ((n=0; n<40; n++)); do
  if timeout 1 xclip -selection clipboard -t image/png -o >"$work/copied.png" 2>/dev/null && [[ -s "$work/copied.png" ]]; then
    copied=yes
    break
  fi
  sleep .25
done
if [[ -z $copied ]]; then cat "$work/editor.log"; echo "Installed editor clipboard transfer failed" >&2; exit 1; fi
python - "$work/sample.png" "$work/copied.png" <<'PY'
from PIL import Image
import sys
a, b = [Image.open(path).convert("RGBA") for path in sys.argv[1:]]
assert a.size == b.size and a.tobytes() == b.tobytes(), "Clipboard pixels differ"
PY
[[ $(sha256sum "$work/sample.png") == "$original" ]]
echo "Installed iced editor: real X11 window, synthetic PNG open, exact clipboard RGBA and source preservation passed"
