"""Both image/png and Qt image consumers receive the canonical saved pixels."""
import io
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import cairo
from PySide6.QtCore import QBuffer,QByteArray,QIODevice,Qt
from PySide6.QtGui import QImage
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication,QPushButton

from pentad_capture.editor_widgets import copy_png_to_clipboard
from pentad_capture.gui import Window


class ClipboardParityTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app=QApplication.instance() or QApplication([])

    @staticmethod
    def all_channel_pairs_png():
        # One grayscale pixel for each of the 32,896 valid native premultiplied
        # channel/alpha pairs, placed in a 256×256 image. Compare Cairo's straight
        # PNG channels exactly, not only the visual result after premultiplication.
        side=256
        data=bytearray(side*side*4)
        for a in range(side):
            for p in range(a+1):
                struct.pack_into('=I',data,(a*side+p)*4,(a<<24)|(p<<16)|(p<<8)|p)
        surface=cairo.ImageSurface.create_for_data(data,cairo.FORMAT_ARGB32,side,side,side*4)
        output=io.BytesIO()
        surface.write_to_png(output);surface.finish()
        return output.getvalue()

    @staticmethod
    def qt_png(image):
        data=QByteArray()
        buffer=QBuffer(data)
        assert buffer.open(QIODevice.OpenModeFlag.WriteOnly)
        assert image.save(buffer,'PNG')
        return bytes(data)

    def test_all_valid_translucent_channels_exact_in_both_clipboard_formats(self):
        canonical=self.all_channel_pairs_png()
        copy_png_to_clipboard(canonical)
        clipboard=self.app.clipboard()
        mime=clipboard.mimeData()
        self.assertIn('image/png',mime.formats())
        self.assertEqual(bytes(mime.data('image/png')),canonical)
        self.assertTrue(mime.hasImage())
        actual=clipboard.image()
        self.assertEqual(actual.format(),QImage.Format.Format_ARGB32)
        exported=QImage.fromData(self.qt_png(actual))
        expected=QImage.fromData(canonical)
        for a in range(256):
            for p in range(a+1):
                pair=(p,a)
                self.assertEqual(actual.pixel(p,a),expected.pixel(p,a),pair)
                self.assertEqual(exported.pixel(p,a),expected.pixel(p,a),pair)

    def test_window_explicit_copy_and_pin_preserve_canonical_png(self):
        with tempfile.TemporaryDirectory() as d:
            path=Path(d)/'source.png'
            path.write_bytes(self.all_channel_pairs_png())
            self.app.clipboard().setText('previous')
            w=Window(str(path));w.show()
            try:
                self.assertIsNotNone(w.document)
                self.assertEqual(self.app.clipboard().text(),'previous')
                # Preview and edits neither encode PNG nor mutate the clipboard.
                with patch.object(w.document,'render',wraps=w.document.render) as render:
                    w.switch_mode('highlight')
                    w.apply_box((42,50),(200,230))
                    self.assertEqual(render.call_count,0)
                    self.assertEqual(self.app.clipboard().text(),'previous')
                    QTest.mouseClick(w.copy_btn,Qt.MouseButton.LeftButton)
                    self.assertEqual(render.call_count,1)
                    canonical=w.document.render()
                    self.assertEqual(bytes(self.app.clipboard().mimeData().data('image/png')),canonical)
                    self.assertEqual(self.app.clipboard().image(),QImage.fromData(canonical))
                self.app.clipboard().setText('previous')
                with patch.object(w.document,'render',wraps=w.document.render) as render:
                    pin=w.pin()
                    self.assertIsNotNone(pin)
                    self.assertEqual(render.call_count,1)
                    self.assertEqual(self.app.clipboard().text(),'previous')
                    w.undo()
                    self.assertEqual(render.call_count,1)
                    self.assertNotEqual(w.preview,pin.image)
                    # The pinned snapshot remains copyable without the editor.
                    w.close()
                    copy=next(b for b in pin.findChildren(QPushButton) if b.text()=='Copy image')
                    QTest.mouseClick(copy,Qt.MouseButton.LeftButton)
                    self.assertEqual(render.call_count,1)
                    self.assertEqual(bytes(self.app.clipboard().mimeData().data('image/png')),canonical)
                    self.assertEqual(self.app.clipboard().image(),QImage.fromData(canonical))
                    pin.close()
            finally:
                w.close()

    def test_decode_failure_keeps_previous_clipboard(self):
        self.app.clipboard().setText('previous')
        with self.assertRaises(ValueError):
            copy_png_to_clipboard(b'not a PNG')
        self.assertEqual(self.app.clipboard().text(),'previous')
