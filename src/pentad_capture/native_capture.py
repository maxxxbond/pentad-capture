"""Explicit native Wayland acquisition in logical compositor coordinates.

No capture is attempted until the user chose a mode. Window mode screenshots a
visible rectangular area, not an isolated window buffer. The compositor/grim
own the logical-to-pixel transform (including mixed output scales).
"""
from __future__ import annotations

import json
import os
import re
import selectors
import shutil
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

from .engine import pentad_screenshot as shot

FORMAT = '%x,%y %wx%h'
MAX_REPLY = 256 * 1024
MAX_WINDOWS = 128
SELECTION_TIME = 120
GEOMETRY = re.compile(rb'(-?[0-9]{1,6}),(-?[0-9]{1,6}) ([0-9]{1,6})x([0-9]{1,6})\n?\Z')


@dataclass(frozen=True)
class Rect:
    x: int
    y: int
    width: int
    height: int

    def __post_init__(self):
        if any(type(n) is not int for n in (self.x, self.y, self.width, self.height)):
            raise shot.RequestError('Invalid native selection geometry')
        if (abs(self.x) > 65536 or abs(self.y) > 65536 or
            not 1 <= self.width <= shot.MAX_DIMENSION or
            not 1 <= self.height <= shot.MAX_DIMENSION or
            self.width * self.height > shot.MAX_PIXELS):
            raise shot.RequestError('Selected area exceeds screenshot limits')

    def __str__(self):
        return f'{self.x},{self.y} {self.width}x{self.height}'


def parse_geometry(value: bytes) -> Rect:
    if len(value) > 96 or not (match := GEOMETRY.fullmatch(value)):
        raise shot.RequestError('Invalid region chooser response')
    return Rect(*(int(n) for n in match.groups()))


def bounded_command(argv: list[str], *, data: bytes = b'', limit: int = MAX_REPLY,
                    timeout: float = 4) -> tuple[int, bytes]:
    """Bound stdout *while reading*, never execute shell syntax, reap on cancel/timeout."""
    with tempfile.TemporaryFile() as input_file:
        input_file.write(data)
        input_file.seek(0)
        proc = subprocess.Popen(argv, stdin=input_file, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, start_new_session=True)
        deadline = time.monotonic() + timeout
        out = bytearray()
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(proc.stdout, selectors.EVENT_READ)
                while True:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not selector.select(remaining):
                        raise subprocess.TimeoutExpired(argv, timeout)
                    chunk = os.read(proc.stdout.fileno(), min(8192, limit + 1 - len(out)))
                    if not chunk:
                        break
                    out.extend(chunk)
                    if len(out) > limit:
                        raise shot.RequestError('Native selector response exceeds limits')
            remaining = max(0, deadline - time.monotonic())
            return proc.wait(timeout=remaining), bytes(out)
        except BaseException:
            shot._stop_process_group(proc)
            raise
        finally:
            proc.stdout.close()


def native_available(env=None, which=shutil.which):
    env = os.environ if env is None else env
    names = set(env.get('XDG_CURRENT_DESKTOP', '').lower().split(':'))
    known = bool(names & {'hyprland', 'niri', 'sway', 'mango', 'mangowc'}) or any(
        env.get(k) for k in ('HYPRLAND_INSTANCE_SIGNATURE', 'NIRI_SOCKET', 'SWAYSOCK', 'MANGO_INSTANCE_SIGNATURE'))
    return bool(known and env.get('WAYLAND_DISPLAY') and which('grim') and
                not env.get('FLATPAK_ID') and not Path('/.flatpak-info').exists())


def region_available(env=None, which=shutil.which):
    return native_available(env, which) and bool(which('slurp'))


def window_backend(env=None, which=shutil.which):
    env = os.environ if env is None else env
    if not region_available(env, which):
        return None
    if env.get('HYPRLAND_INSTANCE_SIGNATURE') and which('hyprctl') and not env.get('SWAYSOCK'):
        return 'hyprland'
    if env.get('SWAYSOCK') and which('swaymsg') and not env.get('HYPRLAND_INSTANCE_SIGNATURE'):
        return 'sway'
    # Niri's public windows response does not provide authoritative global
    # visible window bounds. Do not invent offsets or promise window mode.
    return None


def _json(argv):
    status, data = bounded_command(argv)
    if status:
        raise shot.RequestError('Could not inspect visible window geometry')
    try:
        return json.loads(data)
    except (UnicodeError, ValueError, RecursionError):
        raise shot.RequestError('Invalid compositor window response') from None


def _rect(values):
    try:
        return Rect(*values)
    except (TypeError, ValueError):
        return None


def hyprland_rects(clients, monitors):
    if not isinstance(clients, list) or not isinstance(monitors, list):
        raise shot.RequestError('Invalid Hyprland window list')
    active = {}
    for monitor in monitors:
        if not isinstance(monitor, dict) or type(monitor.get('id')) is not int:
            continue
        ids = set()
        for field in ('activeWorkspace', 'specialWorkspace'):
            ws = monitor.get(field)
            if isinstance(ws, dict) and type(ws.get('id')) is int and ws['id'] != 0:
                ids.add(ws['id'])
        active[monitor['id']] = ids
    rects = []
    for client in clients:
        if not isinstance(client, dict) or client.get('mapped') is not True or client.get('hidden') is not False:
            continue
        monitor = client.get('monitor')
        if type(monitor) is not int or monitor not in active:
            continue
        ws = client.get('workspace')
        if not isinstance(ws, dict) or type(ws.get('id')) is not int:
            continue
        if client.get('pinned') is not True and ws['id'] not in active[monitor]:
            continue
        at, size = client.get('at'), client.get('size')
        if isinstance(at, list) and isinstance(size, list) and len(at) == len(size) == 2:
            if rect := _rect(at + size):
                rects.append(rect)
    return _unique_rects(rects)


def sway_rects(tree):
    if not isinstance(tree, dict):
        raise shot.RequestError('Invalid Sway window tree')
    rects, todo = [], [tree]
    seen = 0
    while todo:
        node = todo.pop()
        seen += 1
        if seen > 8192:
            raise shot.RequestError('Compositor window list exceeds limits')
        if not isinstance(node, dict):
            continue
        if (node.get('type') in ('con', 'floating_con') and node.get('visible') is True
                and (isinstance(node.get('app_id'), str) or type(node.get('window')) is int)):
            geometry = node.get('rect')
            if isinstance(geometry, dict):
                if rect := _rect([geometry.get(k) for k in ('x', 'y', 'width', 'height')]):
                    rects.append(rect)
        for field in ('nodes', 'floating_nodes'):
            items = node.get(field)
            if isinstance(items, list):
                todo.extend(items)
    return _unique_rects(rects)


def _unique_rects(rects):
    unique = tuple(dict.fromkeys(rects))
    if len(unique) > MAX_WINDOWS:
        raise shot.RequestError('Too many visible windows; choose a region instead')
    return unique


def window_rects(backend):
    if backend == 'hyprland':
        return hyprland_rects(_json(['hyprctl', '-j', 'clients']), _json(['hyprctl', '-j', 'monitors']))
    if backend == 'sway':
        return sway_rects(_json(['swaymsg', '-t', 'get_tree', '-r']))
    raise shot.RequestError('Visible-window area capture is not available in this session')


def select_region():
    status, value = bounded_command(['slurp', '-f', FORMAT], limit=96, timeout=SELECTION_TIME)
    if status:
        raise shot.HelperCancelled('Region selection closed')
    return parse_geometry(value)


def select_window(backend):
    candidates = window_rects(backend)
    if not candidates:
        raise shot.RequestError('No visible window areas are available')
    data = ''.join(f'{rect}\n' for rect in candidates).encode('ascii')
    status, value = bounded_command(['slurp', '-r', '-f', FORMAT], data=data, limit=96, timeout=SELECTION_TIME)
    if status:
        raise shot.HelperCancelled('Window selection closed')
    rect = parse_geometry(value)
    # Slurp must choose a supplied exact rectangle. If it moved/disappeared,
    # refuse rather than silently capture another part of the screen.
    if rect not in candidates or rect not in window_rects(backend):
        raise shot.RequestError('Selected window area changed; choose again')
    return rect


def grab_scene(target: Path, rect: Rect | None = None, output: str | None = None):
    # No -o or geometry for explicit all-screen mode: grim takes the compositor
    # layout at its native capture scale. Do not guess spacing or resample.
    argv = ['grim', '-l', '0']
    if rect is not None and output is not None:
        raise shot.RequestError('Select either a region or one output')
    if rect is not None:
        argv.extend(['-g', str(rect)])
    elif output is not None:
        argv.extend(['-o', output])
    argv.append(str(target))
    result = shot._run_command(argv, timeout=shot.TIMEOUT, capture_output=False)
    if result.returncode:
        raise shot.RequestError('Native screenshot failed; this compositor may not support screencopy')
