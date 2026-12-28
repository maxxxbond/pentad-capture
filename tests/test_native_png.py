"""Preview and export share Cairo, while this optional codec only serializes its pixels."""
import io
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import cairo
from PySide6.QtGui import QImage

from pentad_capture.engine import native_png
from pentad_capture.model import Document


def reference(surface):
    out = io.BytesIO()
    surface.write_to_png(out)
    return out.getvalue()


def visible(data):
    q = QImage.fromData(data)
    assert not q.isNull()
    q = q.convertToFormat(QImage.Format.Format_RGBA8888)
    return q.width(), q.height(), bytes(q.constBits())


def metadata(data):
    chunks = []
    offset = 8
    while offset < len(data):
        n, kind = struct.unpack_from('>I4s', data, offset)
        if kind != b'IDAT':
            chunks.append((kind, data[offset+8:offset+8+n]))
        offset += n+12
    assert offset == len(data)
    return chunks


class FallbackTests(unittest.TestCase):
    def test_build_can_require_native(self):
        if os.environ.get('PENTAD_CAPTURE_REQUIRE_NATIVE_TEST') == '1':
            self.assertIsNotNone(native_png._library(), 'missing native codec in this build')

    def test_absence_uses_original_encoder(self):
        surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, 7, 9)
        with patch.object(native_png, '_library', return_value=None):
            self.assertIsNone(native_png.try_encode(surf))

    def test_unhandled_formats_and_budget_do_not_call_rust(self):
        with patch.object(native_png, '_library', side_effect=AssertionError('unexpected library access')):
            self.assertIsNone(native_png.try_encode(cairo.ImageSurface(cairo.FORMAT_A8, 8, 8)))
            with patch.object(native_png, 'MAX_NATIVE_PIXELS', 6):
                self.assertIsNone(native_png.try_encode(cairo.ImageSurface(cairo.FORMAT_ARGB32, 3, 3)))


@unittest.skipUnless(native_png._library(), 'pure Python build without the optional native PNG encoder')
class NativeTests(unittest.TestCase):
    def assertSame(self, a, b):
        self.assertEqual(metadata(a), metadata(b))
        self.assertEqual(visible(a), visible(b))

    def test_every_valid_premultiplied_channel_pair_and_each_color(self):
        w = h = 256
        s = cairo.ImageSurface(cairo.FORMAT_ARGB32, w, h)
        mv = s.get_data()
        for a in range(h):
            for i in range(w):
                r, g, b = min(i, a), (a - min(i, a)), min(i//2, a)
                j = a*s.get_stride()+i*4
                mv[j:j+4] = ((a << 24) | (r << 16) | (g << 8) | b).to_bytes(4, sys.byteorder)
        s.mark_dirty()
        self.assertSame(reference(s), native_png.try_encode(s))

    def test_small_opaque_transparent_and_odd_dimensions(self):
        for size in ((1,1), (3,17), (41,4)):
            for r,g,b,a in ((.8,.1,.4,1), (.2,.9,.4,.19), (.5,.7,.8,0)):
                with self.subTest(size=size, alpha=a):
                    s = cairo.ImageSurface(cairo.FORMAT_ARGB32, *size)
                    c = cairo.Context(s)
                    c.set_source_rgba(r,g,b,a)
                    c.paint()
                    self.assertSame(reference(s), native_png.try_encode(s))

    def test_public_document_render_and_save_keep_crop_and_solid_redaction(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            src = d/'source.png'
            s = cairo.ImageSurface(cairo.FORMAT_ARGB32,83,49)
            c = cairo.Context(s)
            c.set_source_rgba(.25,.5,.75,.49); c.paint()
            s.write_to_png(str(src)); original = src.read_bytes()
            doc = Document(src)
            self.addCleanup(doc.close)
            self.assertTrue(doc.box('crop',(4,7),(79,45)))
            self.assertTrue(doc.box('redact',(9,10),(40,35)))
            with patch.object(native_png, '_library', return_value=None):
                ref = doc.render()
            self.assertSame(ref, doc.render())
            result = doc.save(d).read_bytes()
            self.assertSame(ref, result)
            q = QImage.fromData(result)
            self.assertEqual((q.width(),q.height()),(75,38))
            px = q.pixelColor(14,14)
            self.assertEqual(px.alpha(),255)
            self.assertEqual(src.read_bytes(),original)
