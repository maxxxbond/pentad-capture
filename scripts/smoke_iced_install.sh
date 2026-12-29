#!/usr/bin/env bash
# Real installed editor, synthetic PNG and clipboard on an isolated X11 Xvfb.
# Run under dbus-run-session + xvfb-run; no physical screen or user clipboard.
set -euo pipefail
binary=/usr/bin/pentad-capture-iced
work=$(mktemp -d)
pid=
wm=
cleanup() {
  if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  if [[ -n $wm ]]; then kill "$wm" 2>/dev/null || true; wait "$wm" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT
export PENTAD_CAPTURE_THEME=dark
export LC_ALL=C.UTF-8
unset WAYLAND_DISPLAY
export XDG_SESSION_TYPE=x11
export WINIT_UNIX_BACKEND=x11
# Use a minimal actual window manager rather than rely on unmanaged Xvfb windows.
openbox --sm-disable >"$work/wm.log" 2>&1 &
wm=$!
for ((n=0; n<30; n++)); do
  if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id #"; then break; fi
  sleep .1
done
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
  # PID is backend-independent and avoids requiring a UTF-8 title before the
  # first event loop. The later exact clipboard comparison proves the PNG loaded.
  wid=$(xdotool search --onlyvisible --pid "$pid" | head -n1 || true)
  if [[ -z $wid ]]; then wid=$(xdotool search --onlyvisible --name 'Pentad Capture' | head -n1 || true); fi
  [[ -n $wid ]] && break
  sleep .25
done
if [[ -z $wid ]]; then
  cat "$work/editor.log" "$work/wm.log"
  xwininfo -root -tree || true
  echo "Installed editor did not map a window" >&2; exit 1
fi
xdotool getwindowname "$wid" || true
if ! timeout 5 xdotool windowactivate --sync "$wid"; then timeout 5 xdotool windowfocus --sync "$wid"; fi
copied=
for ((n=0; n<40; n++)); do
  # Retry if the first input arrives before the asynchronous PNG load finishes.
  if (( n % 5 == 0 )); then xdotool key --clearmodifiers ctrl+c; fi
  if timeout 1 xclip -selection clipboard -t image/png -o >"$work/copied.png" 2>/dev/null && [[ -s "$work/copied.png" ]]; then
    copied=yes
    break
  fi
  sleep .25
done
if [[ -z $copied ]]; then
  cat "$work/editor.log" "$work/wm.log"
  xwininfo -root -tree || true
  xprop -id "$wid" || true
  echo "Installed editor clipboard transfer failed" >&2; exit 1
fi
python - "$work/sample.png" "$work/copied.png" <<'PY'
from PIL import Image
import sys
a, b = [Image.open(path).convert("RGBA") for path in sys.argv[1:]]
assert a.size == b.size and a.tobytes() == b.tobytes(), "Clipboard pixels differ"
PY
[[ $(sha256sum "$work/sample.png") == "$original" ]]
echo "Installed iced editor: real X11 window, synthetic PNG open, exact clipboard RGBA and source preservation passed"
