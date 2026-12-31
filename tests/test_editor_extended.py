"""Standalone editor interaction and pixel parity, plus opt-in actual QR decoder."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import cairo
from PySide6.QtCore import QPoint,Qt
from PySide6.QtGui import QImage
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication,QPushButton,QPlainTextEdit

from pentad_capture.gui import Window
from pentad_capture.model import Document
from pentad_capture.editor_widgets import preview_image
from pentad_capture.tools_client import qr_request, qr_codes


class ExtendedEditorTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app=QApplication.instance() or QApplication([])

    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory=Path(self.temp.name)
        self.source=self.directory/'sample.png'
        image=cairo.ImageSurface(cairo.FORMAT_ARGB32,240,160)
        cr=cairo.Context(image);cr.set_source_rgb(1,1,1);cr.paint()
        for x in range(168,222,2):
            cr.set_source_rgb(.05,.05,.05)
            cr.rectangle(x,100,1,44);cr.fill()
        image.write_to_png(str(self.source));image.finish()
        self.digest=hashlib.sha256(self.source.read_bytes()).digest()
        self.w=Window();self.w.show();QTest.qWait(20)
        self.addCleanup(self.w.close)
        self.assertTrue(self.w.load_path(self.source))

    def click_tool(self,mode):
        QTest.mouseClick(self.w.tool_buttons[mode],Qt.MouseButton.LeftButton)
        self.assertEqual(self.w.mode,mode)

    def pos(self,x,y):
        r=self.w.canvas.viewport()
        crop=self.w.document.state['crop']
        return QPoint(round(r.left()+r.width()*(x-crop['x'])/crop['width']),
                      round(r.top()+r.height()*(y-crop['y'])/crop['height']))

    def path(self,*points):
        QTest.mousePress(self.w.canvas,Qt.MouseButton.LeftButton,pos=self.pos(*points[0]))
        for point in points[1:]:
            QTest.mouseMove(self.w.canvas,self.pos(*point))
        QTest.mouseRelease(self.w.canvas,Qt.MouseButton.LeftButton,pos=self.pos(*points[-1]))

    def assert_preview_matches_png(self):
        saved=QImage.fromData(self.w.document.render()).convertToFormat(QImage.Format.Format_ARGB32_Premultiplied)
        self.assertEqual(self.w.preview,saved)

    def test_brush_text_steps_pixelate_and_export(self):
        self.click_tool('brush')
        self.w.size_control.setValue(8)
        self.path((20,20),(35,40),(60,20))
        annotation=self.w.document.state['annotations'][-1]
        self.assertEqual(annotation['type'],'brush')
        self.assertGreaterEqual(len(annotation['points']),3)
        self.assertNotEqual(self.w.preview.pixelColor(35,40).name(),'#ffffff')
        self.click_tool('text')
        self.assertEqual(self.w.size_control.value(),24)
        with patch('pentad_capture.gui.QInputDialog.getMultiLineText',return_value=('Text\nТест',True)):
            self.path((85,15))
        self.assertEqual(self.w.document.state['annotations'][-1]['text'],'Text\nТест')
        self.assertTrue(any(self.w.preview.pixelColor(x,y).name()!='#ffffff' for x in range(85,145) for y in range(17,70)))
        self.click_tool('step')
        self.path((30,105));self.path((75,105))
        self.assertEqual([a['number'] for a in self.w.document.state['annotations'] if a['type']=='step'],[1,2])
        QTest.mouseClick(self.w.undo_btn,Qt.MouseButton.LeftButton)
        self.path((100,105))
        self.assertEqual([a['number'] for a in self.w.document.state['annotations'] if a['type']=='step'],[1,2])
        self.click_tool('blur')
        self.path((167,98),(223,145))
        self.assertEqual(self.w.document.state['annotations'][-1]['type'],'blur')
        self.assertEqual(self.w.preview.pixelColor(180,120).name(),self.w.preview.pixelColor(181,120).name())
        self.click_tool('crop')
        self.path((10,5),(230,150))
        self.assertLess(self.w.preview.width(),240)
        self.assert_preview_matches_png()
        out=self.w.save_to(self.directory)
        self.assertIsNotNone(out)
        self.assertEqual(QImage(str(out)).size(),self.w.preview.size())
        self.assertEqual(hashlib.sha256(self.source.read_bytes()).digest(),self.digest)

    def test_failed_edit_preserves_history_and_visible_image(self):
        self.click_tool('brush')
        self.path((30,30))
        old=self.w.preview.copy()
        annotations=len(self.w.document.state['annotations'])
        history=list(self.w.document.history)
        with patch.object(self.w,'render',side_effect=ValueError('fixture')):
            QTest.mouseClick(self.w.undo_btn,Qt.MouseButton.LeftButton)
        self.assertEqual(len(self.w.document.state['annotations']),annotations)
        self.assertEqual(self.w.document.history,history)
        self.assertEqual(self.w.preview,old)
        self.assertIn('fixture',self.w.status.text())

    def test_pin_is_edited_snapshot_and_no_implicit_copy(self):
        self.click_tool('redact');self.path((15,18),(70,55))
        self.app.clipboard().setText('previous')
        QTest.mouseClick(self.w.pin_btn,Qt.MouseButton.LeftButton)
        self.assertEqual(len(self.w._pins),1)
        pin=next(iter(self.w._pins))
        self.addCleanup(pin.close)
        self.assertTrue(pin.isWindow())
        self.assertTrue(pin.windowFlags()&Qt.WindowType.WindowStaysOnTopHint)
        self.assertEqual(pin.image,self.w.preview)
        self.assertEqual(self.app.clipboard().text(),'previous')
        QTest.mouseClick(self.w.undo_btn,Qt.MouseButton.LeftButton)
        self.assertNotEqual(pin.image,self.w.preview)
        QTest.mouseClick(next(b for b in pin.findChildren(QPushButton) if b.text()=='Copy image'),Qt.MouseButton.LeftButton)
        self.assertEqual(self.app.clipboard().image().pixelColor(30,30).red(),17)

    def test_missing_qr_is_explicit_and_never_starts_job(self):
        self.app.clipboard().setText('unchanged')
        self.w.qr_cli=None
        self.w.refresh_buttons()
        self.assertFalse(self.w.qr_btn.isEnabled())
        self.w.start_qr()
        self.assertIn('Install compatible Pentad Tools',self.w.status.text())
        self.assertIsNone(self.w.job_temp)
        self.assertEqual(self.app.clipboard().text(),'unchanged')

    def test_qr_fixture_only_valid_bounds_overlay_and_explicit_copy(self):
        self.app.clipboard().setText('unchanged')
        real={'text':'https://example.test/receipt','bounds':[10,20,60,70]}
        unknown={'text':'Second','bounds':[0,0,500,500]}
        dlg=self.w.qr_result([real,unknown])
        self.addCleanup(dlg.close)
        QTest.qWait(10)
        self.assertEqual(self.w.canvas.qr_bounds,[[10,20,60,70]])
        self.assertEqual(dlg.findChild(QPlainTextEdit).toPlainText(),real['text'])
        self.assertEqual(self.app.clipboard().text(),'unchanged')
        QTest.mouseClick(next(b for b in dlg.findChildren(QPushButton) if b.text()=='Copy code text'),Qt.MouseButton.LeftButton)
        self.assertEqual(self.app.clipboard().text(),real['text'])
        dlg.close()
        self.click_tool('brush');self.path((30,30),(45,45))
        self.assertFalse(self.w.canvas.qr_bounds)

    def test_binary_qr_copy_is_explicit_and_labeled(self):
        self.app.clipboard().setText('unchanged')
        dialog=self.w.qr_result([{'text':None,'dataBase64':'AP+A','bounds':None}])
        self.addCleanup(dialog.close)
        self.assertEqual(dialog.findChild(QPlainTextEdit).toPlainText(),'AP+A')
        self.assertEqual(self.app.clipboard().text(),'unchanged')
        QTest.mouseClick(next(b for b in dialog.findChildren(QPushButton) if b.text()=='Copy Base64 payload'),Qt.MouseButton.LeftButton)
        self.assertEqual(self.app.clipboard().text(),'AP+A')

    @unittest.skipUnless(os.environ.get('PENTAD_CAPTURE_QR_TEST') == '1' or (shutil.which('zbarimg') and shutil.which('qrencode')), 'Optional ZBar/qrencode integration')
    def test_real_qr_job_scans_edited_crop_and_never_auto_copies(self):
        required = os.environ.get('PENTAD_CAPTURE_QR_TEST') == '1'
        if required:
            self.assertTrue(shutil.which('zbarimg'), 'Required ZBar decoder missing')
            self.assertTrue(shutil.which('qrencode'), 'Required QR fixture encoder missing')
            self.assertTrue(self.w.qr_cli, 'Pinned compatible Tools QR owner is not advertised')
        # Two actual decodable symbols, plus a decorative square. Crop one symbol out.
        for name,value in [('one','https://example.test/public'),('two','NEVER DECODE OUTSIDE CROP')]:
            subprocess.run(['qrencode','-s','6','-o',str(self.directory/(name+'.png')),value],check=True)
        surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,600,300)
        cr=cairo.Context(surface);cr.set_source_rgb(1,1,1);cr.paint()
        for name,x in [('one',4),('two',320)]:
            qr=cairo.ImageSurface.create_from_png(str(self.directory/(name+'.png')))
            cr.set_source_surface(qr,x,12);cr.paint();qr.finish()
        cr.set_source_rgb(0,0,0);cr.rectangle(260,30,35,35);cr.fill()
        picture=self.directory/'codes.png'
        surface.write_to_png(str(picture));surface.finish()
        if not self.w.qr_cli:
            self.skipTest('Compatible Tools QR owner is not installed')
        decoded=subprocess.run([self.w.qr_cli,'run','--protocol','1'],input=qr_request(picture),capture_output=True,timeout=10,check=True)
        self.assertEqual({code['text'] for code in qr_codes(json.loads(decoded.stdout))},{'https://example.test/public','NEVER DECODE OUTSIDE CROP'})
        self.assertTrue(self.w.load_path(picture))
        self.click_tool('crop')
        self.path((0,0),(300,296))
        # Ensure the actual GUI crop succeeded before offering its pixels to QR.
        self.assertLess(self.w.preview.width(), 320)
        self.assertGreater(self.w.preview.width(), 290)
        result=[]
        self.app.clipboard().setText('unchanged')
        with patch.object(self.w,'qr_result',side_effect=result.append):
            QTest.mouseClick(self.w.qr_btn,Qt.MouseButton.LeftButton)
            for _ in range(100):
                if self.w.job_temp is None:
                    break
                QTest.qWait(100)
        self.assertIsNone(self.w.job_temp)
        self.assertEqual(len(result),1,self.w.status.text())
        self.assertEqual([x['text'] for x in result[0]],['https://example.test/public'])
        self.assertTrue(result[0][0]['bounds'])
        self.assertEqual(self.app.clipboard().text(),'unchanged')


class QRParserTest(unittest.TestCase):
    def test_translucent_document_preview_exact_pixel_parity(self):
        with tempfile.TemporaryDirectory() as d:
            png=Path(d)/'alpha.png'
            s=cairo.ImageSurface(cairo.FORMAT_ARGB32,60,40)
            c=cairo.Context(s);c.set_source_rgba(.2,.8,.5,.5);c.paint()
            s.write_to_png(str(png));s.finish()
            document=Document(png)
            try:
                document.box('highlight',(7,10),(40,30))
                document.brush([(10,25),(25,33)],stroke=3)
                preview=preview_image(document)
                expected=QImage.fromData(document.render()).convertToFormat(QImage.Format.Format_ARGB32_Premultiplied)
                self.assertEqual(preview,expected)
            finally:
                document.close()
