#!/usr/bin/env python3
"""Qt/Cairo reference for the iced production-view headless benchmark.

Uses a private offscreen Qt window, never a compositor, screen capture or real
clipboard. Measures the real Window's first 1080x740 RGBA frame and the input
and full-repaint cost of 30 crop drag mouse moves. No PNG encoding in repaint.
Run in a fresh process for each first-frame/RSS sample; use the same local 4K or 1080p PNG
as the iced proof. Set PYTHONPATH to the reference RC1 installation (including
its optional native encoder) when comparing packaged behavior.
"""
import argparse
import json
import os
import resource
import statistics
import sys
import tempfile
import time
from pathlib import Path


def measure(source: Path, count: int, state: Path):
    for key in ('DISPLAY', 'WAYLAND_DISPLAY', 'HYPRLAND_INSTANCE_SIGNATURE',
                'SWAYSOCK', 'I3SOCK', 'DBUS_SESSION_BUS_ADDRESS'):
        os.environ.pop(key, None)
    os.environ.update(QT_QPA_PLATFORM='offscreen', QT_SCALE_FACTOR='1',
                      PENTAD_CAPTURE_THEME='dark')
    for key in ('HOME', 'XDG_RUNTIME_DIR', 'XDG_CONFIG_HOME', 'XDG_CACHE_HOME',
                'XDG_STATE_HOME', 'XDG_DATA_HOME'):
        folder = state / key
        folder.mkdir(mode=0o700)
        os.environ[key] = str(folder)
    from PySide6.QtCore import QEvent, QPointF, Qt
    from PySide6.QtGui import QImage, QMouseEvent
    from PySide6.QtWidgets import QApplication
    from pentad_capture.gui import Window
    from pentad_capture.engine import native_png

    def elapsed(start):
        return (time.perf_counter_ns() - start) / 1e6

    def frame(w):
        image = w.grab().toImage().convertToFormat(QImage.Format.Format_RGBA8888)
        if image.isNull():
            raise RuntimeError('No offscreen frame')
        pixels = bytes(image.constBits())
        assert len(pixels) == image.width() * image.height() * 4
        return pixels

    start = time.perf_counter_ns()
    app = QApplication(['capture-qt-headless-benchmark'])
    w = Window()
    w.resize(1080, 740)
    if not w.load_path(str(source)):
        raise RuntimeError(w.status.text())
    w.show()
    w._pentad_appearance.update_visibility()
    app.processEvents()
    first = frame(w)
    first_ms = elapsed(start)
    if os.environ.get("PENTAD_BENCH_READY") == "1":
        print("PENTAD_READY", flush=True)
    dims = (w.document.state['width'], w.document.state['height'])
    assert dims in ((3840, 2160), (1920, 1080))
    assert w.size().width() == 1080 and w.size().height() == 740
    assert len(first) == 1080 * 740 * 4
    w.switch_mode('crop')
    viewport = w.canvas.viewport()
    x = viewport.x() + viewport.width() * 600.25/3840
    y = viewport.y() + viewport.height() * 420.25/2160

    def event(kind, px, py, button):
        p = QPointF(px, py)
        screen = QPointF(w.canvas.mapToGlobal(p.toPoint()))
        return QMouseEvent(kind, p, screen, button, Qt.MouseButton.LeftButton,
                           Qt.KeyboardModifier.NoModifier)

    app.sendEvent(w.canvas, event(QEvent.Type.MouseButtonPress, x, y,
                                  Qt.MouseButton.LeftButton))
    assert w.canvas.start is not None
    frame(w)  # Warm the renderer before timed pointer moves.
    dispatch, repaint = [], []
    for i in range(count):
        px = viewport.x() + viewport.width() * (2200.25 + (i % 5) * 24)/3840
        py = viewport.y() + viewport.height() * (1320.25 + (i % 7) * 14)/2160
        ev = event(QEvent.Type.MouseMove, px, py, Qt.MouseButton.NoButton)
        t = time.perf_counter_ns()
        app.sendEvent(w.canvas, ev)
        dispatch.append(elapsed(t))
        pixels = frame(w)
        repaint.append(elapsed(t))
        assert w.canvas.end == QPointF(px, py) and len(pixels) == len(first)
    # No release/commit is needed here; avoid side effects, undo cost is separate.
    w.canvas.start = w.canvas.end = None
    w.close()
    app.processEvents()
    def stats(rows):
        return dict(median_ms=statistics.median(rows), min_ms=min(rows),
                    max_ms=max(rows), p95_ms=sorted(rows)[round((len(rows)-1)*.95)])
    return dict(backend='Qt offscreen', mode='headless_no_compositor',
                native_png=bool(native_png._library()), viewport=[1080,740],
                input_size=list(dims), scale=1, first_frame_ms=first_ms,
                dispatch=stats(dispatch), dispatch_repaint=stats(repaint),
                process_peak_rss_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('input', type=Path)
    p.add_argument('--moves', type=int, default=30)
    args = p.parse_args()
    if args.moves < 1:
        p.error('--moves must be positive')
    with tempfile.TemporaryDirectory(prefix='pentad-qt-bench-') as td:
        print(json.dumps(measure(args.input.resolve(), args.moves, Path(td))), flush=True)
