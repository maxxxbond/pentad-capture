#!/usr/bin/env python3
"""Installed-product smoke test: create an allowed synthetic PNG, launch Qt and save a copy."""
from pathlib import Path
import tempfile
import cairo
from PySide6.QtWidgets import QApplication
from PySide6.QtTest import QTest
from pentad_capture.gui import Window
from pentad_capture.engine import pentad_screenshot as shot


def main():
    with tempfile.TemporaryDirectory(prefix="capture-package-smoke-") as folder:
        folder = Path(folder)
        path = folder / "input.png"
        image = cairo.ImageSurface(cairo.FORMAT_ARGB32, 96, 64)
        context = cairo.Context(image)
        context.set_source_rgb(0.25, 0.6, 0.8)
        context.paint()
        image.write_to_png(str(path))
        image.finish()
        source = path.read_bytes()
        app = QApplication([])
        window = Window(str(path))
        window.show()
        QTest.qWait(100)
        assert window.document is not None, "Failed to open image"
        # Invoke save through the actual editor; no host files or real screen acquisition.
        window.save_to(folder)
        outputs = list(folder.glob("Pentad-*.png"))
        assert len(outputs) == 1, outputs
        assert shot._png_size(outputs[0]) == (96, 64)
        assert path.read_bytes() == source, "Original was modified"
        window.close()
        app.processEvents()
    print("Installed Qt entry point, PNG open/export and data preservation passed")


if __name__ == "__main__":
    main()
