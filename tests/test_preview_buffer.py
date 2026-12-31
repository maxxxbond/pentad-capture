"""QImage-owned Cairo rendering, lifetime and safe detached fallback."""
from pathlib import Path
import gc
import tempfile
import unittest
from unittest.mock import patch

import cairo
from PySide6.QtGui import QImage
from pentad_capture.model import Document
from pentad_capture import editor_widgets as widgets
from pentad_capture.engine import pentad_screenshot as shot


def detached_reference(document):
    surface = document.render_surface()
    try:
        return QImage(surface.get_data(),surface.get_width(),surface.get_height(),surface.get_stride(),
                      QImage.Format.Format_ARGB32_Premultiplied).copy()
    finally:
        surface.finish()


class PreviewBufferTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path=Path(self.temp.name)/'synthetic.png'
        surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,61,43)
        cr=cairo.Context(surface)
        cr.set_source_rgba(.2,.8,.5,.5);cr.paint()
        cr.set_source_rgba(.7,.1,.4,.35);cr.rectangle(3,5,21,17);cr.fill()
        surface.write_to_png(str(self.path));surface.finish()
        self.doc=Document(self.path);self.addCleanup(self.doc.close)

    def test_native_buffer_exact_pixels_after_edits_undo_and_close(self):
        self.doc.box('crop',(3,5),(56,38))  # odd 53-pixel stride
        self.doc.box('blur',(7,10),(40,30),stroke=3)
        self.doc.box('spotlight',(5,8),(43,32))
        self.doc.box('highlight',(7,10),(40,30))
        self.doc.box('redact',(12,12),(18,16))
        self.doc.brush([(10,25),(25,33)],stroke=3)
        self.doc.text((20,9),'Qt',size=8)
        canonical=self.doc.render()
        expected=detached_reference(self.doc)
        # Supported runtimes must take the direct path, never borrow a Cairo
        # buffer or silently fall back in this actual Qt/Cairo fixture.
        with patch.object(widgets,'_copied_preview',side_effect=AssertionError('unexpected fallback')):
            preview=widgets.preview_image(self.doc)
        self.assertEqual(preview,expected)
        self.assertEqual(preview.bytesPerLine(),53*4)
        self.assertEqual(self.doc.render(),canonical)
        before=bytes(preview.constBits())
        self.assertTrue(self.doc.undo())
        self.assertEqual(widgets.preview_image(self.doc),detached_reference(self.doc))
        self.doc.close()
        self.path.unlink()
        gc.collect()
        # Exercise implicit sharing/detachment and allocator reuse after the
        # Cairo surface and source document are both gone.
        for _ in range(20):
            junk=QImage(53,33,QImage.Format.Format_ARGB32_Premultiplied);junk.fill(0xffffffff)
        copy=QImage(preview);copy.fill(0)
        self.assertEqual(bytes(preview.constBits()),before)
        self.assertEqual(preview,expected)

    def test_source_paint_initializes_even_transparent_pixels(self):
        path=Path(self.temp.name)/'transparent.png'
        surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,27,19)
        cr=cairo.Context(surface)
        for i,alpha in enumerate((0,.01,.5,.99,1)):
            cr.set_source_rgba(.2,.8,.5,alpha)
            cr.rectangle(i*5,0,5,19);cr.fill()
        surface.write_to_png(str(path));surface.finish()
        doc=Document(path);self.addCleanup(doc.close)
        doc.box('crop',(1,2),(26,18))
        expected=detached_reference(doc)
        image=None
        def poisoned(width,height):
            nonlocal image
            image=QImage(width,height,QImage.Format.Format_ARGB32_Premultiplied)
            image.fill(0xAAAAAAAA)  # all pixels nonzero, including alpha
            return widgets._qt_surface(image,width,height)
        output=doc.render_surface(surface_factory=poisoned)
        output.finish();del output
        self.assertEqual(bytes(image.constBits()),bytes(expected.constBits()))
        self.assertEqual(image.pixelColor(0,0).alpha(),0)
        self.assertEqual(image.pixelColor(24,0).alpha(),0)
        self.assertEqual(widgets.preview_image(doc),expected)

    def test_incompatible_buffer_uses_detached_reference(self):
        expected=detached_reference(self.doc)
        with patch.object(widgets,'_qt_surface',side_effect=widgets._PreviewBufferUnavailable()), \
             patch.object(widgets,'_copied_preview',wraps=widgets._copied_preview) as fallback:
            self.assertEqual(widgets.preview_image(self.doc),expected)
            fallback.assert_called_once_with(self.doc)

    def test_render_failure_does_not_retry_or_publish_partial_preview(self):
        self.doc.box('rectangle',(3,5),(30,28))
        before=widgets.preview_image(self.doc)
        self.doc.box('highlight',(10,10),(35,30))
        with patch.object(shot,'_draw_annotation',side_effect=ValueError('fixture')) as draw, \
             patch.object(widgets,'_copied_preview',side_effect=AssertionError('must not retry')):
            with self.assertRaisesRegex(ValueError,'fixture'):
                widgets.preview_image(self.doc)
            draw.assert_called_once()
        self.assertTrue(self.doc.undo())
        self.assertEqual(widgets.preview_image(self.doc),before)
