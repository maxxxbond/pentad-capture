"""Actual Qt widget presentation, adaptive sizing and original accessibility."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import cairo
from PySide6.QtCore import QPoint, QRect, Qt
from PySide6.QtGui import QFontInfo
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication, QPushButton

from pentad_capture.appearance import DARK, LIGHT, geist_family, system_tokens
from pentad_capture.gui import Window


class AppearanceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.image = Path(self.temp.name) / "sample.png"
        surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 800, 480)
        cairo.Context(surface).paint()
        surface.write_to_png(str(self.image))
        surface.finish()

    def create_window(self, appearance, image=None):
        with patch.dict("os.environ", {"PENTAD_CAPTURE_THEME": appearance}):
            window = Window(image)
        window.show()
        QTest.qWait(30)
        self.addCleanup(window.close)
        return window

    def test_shell_assets_and_theme_tokens(self):
        self.assertIn("Geist", geist_family())
        with patch.dict("os.environ", {"PENTAD_CAPTURE_THEME": "light"}):
            self.assertEqual(system_tokens(), LIGHT)
        with patch.dict("os.environ", {"PENTAD_CAPTURE_THEME": "dark"}):
            self.assertEqual(system_tokens(), DARK)
        for theme, tokens in (("dark", DARK), ("light", LIGHT)):
            w = self.create_window(theme, self.image)
            self.assertEqual(w.canvas._pentad_tokens, tokens)
            self.assertEqual(w.portal_btn.property("role"), "primary")
            self.assertFalse(w.portal_btn.icon().isNull())
            self.assertFalse(w.save_btn.icon().isNull())
            self.assertIn("Geist", QFontInfo(w.portal_btn.font()).family())
            self.assertEqual(QFontInfo(w.portal_btn.font()).pixelSize(), 14)
            w.close()

    def test_empty_discloses_edits_only_after_document(self):
        w = self.create_window("dark")
        self.assertFalse(w.undo_btn.isVisible())
        self.assertFalse(w.copy_btn.isVisible())
        self.assertFalse(w.cancel_btn.isVisible())
        self.assertTrue(w.portal_btn.isVisible())
        self.assertTrue(w.open_btn.isVisible())
        self.assertTrue(w.load_path(self.image))
        QTest.qWait(30)
        self.assertTrue(w.undo_btn.isVisible())
        self.assertTrue(w.copy_btn.isVisible())
        self.assertTrue(w.save_btn.isVisible())
        self.assertTrue(w.save_btn.isEnabled())

    def test_compact_toolbar_no_clipped_controls(self):
        w = self.create_window("dark", self.image)
        for width in (1080, 620, 480, 380):
            w.resize(width, 560)
            QTest.qWait(35)
            visible = [b for b in w.findChildren(QPushButton) if b.isVisible()]
            self.assertGreater(len(visible), 8)
            for button in visible:
                top_left = button.mapTo(w, QPoint(0, 0))
                geom = QRect(top_left, button.size())
                self.assertTrue(w.rect().contains(geom), (width, button.text(), geom, w.rect()))
                self.assertTrue(button.accessibleName(), button.text())
                self.assertTrue(button.toolTip(), button.text())
                self.assertGreaterEqual(button.height(), 32)
            for i, button in enumerate(visible):
                rect = QRect(button.mapTo(w, QPoint()), button.size())
                for other in visible[i + 1:]:
                    other_rect = QRect(other.mapTo(w, QPoint()), other.size())
                    self.assertFalse(rect.intersects(other_rect), (width, button.text(), other.text()))
            self.assertGreater(w.canvas.height(), 120)

    def test_density_changes_keep_actions_and_canvas(self):
        w = self.create_window("dark", self.image)
        # Repeated wide→compact→wide transitions must not lose actions or move a
        # checked tool into another mode. Labels remain available to AT and tests.
        rectangle = w.tool_buttons["rectangle"]
        QTest.mouseClick(rectangle, Qt.MouseButton.LeftButton)
        for width, compact in ((1080, False), (620, True), (380, True), (1080, False)):
            w.resize(width, 480 if compact else 740)
            QTest.qWait(40)
            self.assertEqual(rectangle.text(), "Rectangle")
            self.assertEqual(rectangle.accessibleName(), "Rectangle")
            self.assertEqual(rectangle._compact, compact)
            self.assertTrue(rectangle.isChecked())
            self.assertEqual(w.mode, "rectangle")
            self.assertGreaterEqual(w.canvas.height(), 285 if width == 620 else 200)
            self.assertTrue(all(b.isVisible() for b in w.tool_buttons.values()))
            for field in (w.size_control, w.delay_box, w.undo_btn, w.color_btn):
                self.assertTrue(field.isVisible())
                self.assertTrue(w.rect().contains(QRect(field.mapTo(w, QPoint()), field.size())))
            self.assertEqual(w.size_control.parentWidget().objectName(),
                             "pentadEditRow" if compact else "pentadToolbar")
        # No compact presentation changes a user's chosen numeric value.
        w.resize(620, 480)
        w.size_control.setValue(19)
        w.delay_box.setCurrentIndex(w.delay_box.count() - 1)
        w.resize(1080, 740)
        QTest.qWait(40)
        self.assertEqual(w.size_control.value(), 19)
        self.assertEqual(w.delay_box.currentData(), 10)

    def test_compact_spin_and_tool_are_operable(self):
        w = self.create_window("dark", self.image)
        w.resize(380, 480)
        QTest.qWait(40)
        brush = w.tool_buttons["brush"]
        # The glyph-only pushbutton is still a normal, clickable action.
        QTest.mouseClick(brush, Qt.MouseButton.LeftButton)
        self.assertEqual(w.mode, "brush")
        spin = w.size_control
        before = spin.value()
        spin.setFocus()
        QTest.keyClick(spin, Qt.Key.Key_Up)
        self.assertEqual(spin.value(), before + 1)
        # Clicking our styled arrow is still the native Qt spin subcontrol.
        QTest.mouseClick(spin, Qt.MouseButton.LeftButton,
                         pos=QPoint(spin.width() - 10, spin.height() // 4))
        self.assertEqual(spin.value(), before + 2)

    def test_tool_keyboard_activation_uses_existing_handler(self):
        w = self.create_window("dark", self.image)
        rectangle = next(b for b in w.tool_group.buttons() if b.text() == "Rectangle")
        rectangle.setFocus(Qt.FocusReason.TabFocusReason)
        QTest.keyClick(rectangle, Qt.Key.Key_Space)
        self.assertTrue(rectangle.isChecked())
        self.assertEqual(w.mode, "rectangle")


if __name__ == "__main__":
    unittest.main()
