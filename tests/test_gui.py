import os,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
import cairo
from PySide6.QtWidgets import QApplication
from PySide6.QtCore import QPoint,Qt
from PySide6.QtTest import QTest
from pentad_capture.gui import Window
from pentad_capture.engine import pentad_screenshot as shot

class GuiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app=QApplication.instance() or QApplication([])
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.path=Path(self.tmp.name)/'original.png'
        s=cairo.ImageSurface(cairo.FORMAT_ARGB32,100,80)
        c=cairo.Context(s);c.set_source_rgb(1,1,1);c.paint();s.write_to_png(str(self.path));s.finish()
        self.w=Window();self.w.show();QTest.qWait(20);self.addCleanup(self.w.close)
    def drag(self,a,b):
        r=self.w.canvas.viewport();self.assertFalse(r.isEmpty())
        def pt(p):return QPoint(round(r.left()+r.width()*p[0]),round(r.top()+r.height()*p[1]))
        QTest.mousePress(self.w.canvas,Qt.MouseButton.LeftButton,pos=pt(a))
        QTest.mouseMove(self.w.canvas,pt(b))
        QTest.mouseRelease(self.w.canvas,Qt.MouseButton.LeftButton,pos=pt(b))
    def test_startup_import_edit_copy_save(self):
        self.assertFalse(self.w.save_btn.isEnabled())
        self.assertTrue(self.w.load_path(self.path));self.assertTrue(self.w.save_btn.isEnabled())
        self.drag((.1,.1),(.9,.9))
        expected=(self.w.preview.width(),self.w.preview.height())
        self.assertLess(expected[0],100);self.assertLess(expected[1],80)
        redact=next(x for x in self.w.tool_group.buttons() if x.text()=='Redact')
        QTest.mouseClick(redact,Qt.MouseButton.LeftButton)
        self.drag((.2,.2),(.6,.6))
        self.assertEqual(self.w.preview.pixelColor(expected[0]//3,expected[1]//3).red(),17)
        QTest.mouseClick(self.w.copy_btn,Qt.MouseButton.LeftButton)
        clip=self.app.clipboard().image()
        self.assertEqual(clip.size(),self.w.preview.size());self.assertEqual(clip.pixelColor(expected[0]//3,expected[1]//3).red(),17)
        with patch('pentad_capture.gui.QFileDialog.getExistingDirectory',return_value=self.tmp.name):
            QTest.mouseClick(self.w.save_btn,Qt.MouseButton.LeftButton)
        out=list(Path(self.tmp.name).glob('Pentad-*.png'));self.assertEqual(len(out),1)
        self.assertEqual(shot._png_size(out[0]),expected)
        self.assertEqual(shot._png_size(self.path),(100,80))
        QTest.mouseClick(self.w.undo_btn,Qt.MouseButton.LeftButton)
        self.assertEqual(self.w.preview.pixelColor(expected[0]//3,expected[1]//3).red(),255)
    def test_brush_preview_builds_segments_once_and_no_repaint_after_cap(self):
        from PySide6.QtCore import QEvent, QPointF
        from PySide6.QtGui import QMouseEvent, QPainterPath
        class CountingPath(QPainterPath):
            lines=0
            def lineTo(self,*args):
                CountingPath.lines+=1
                return super().lineTo(*args)

        self.assertTrue(self.w.load_path(self.path))
        self.w.switch_mode('brush')
        canvas=self.w.canvas
        view=canvas.viewport()
        def point(i):
            return QPointF(view.left()+10+i/100,view.top()+20+i/150)
        def send(kind,p):
            button=Qt.MouseButton.LeftButton if kind!=QEvent.Type.MouseMove else Qt.MouseButton.NoButton
            buttons=Qt.MouseButton.NoButton if kind==QEvent.Type.MouseButtonRelease else Qt.MouseButton.LeftButton
            event=QMouseEvent(kind,p,QPointF(canvas.mapToGlobal(p.toPoint())),button,buttons,Qt.KeyboardModifier.NoModifier)
            self.app.sendEvent(canvas,event)
        with patch('pentad_capture.gui.QPainterPath',CountingPath):
            send(QEvent.Type.MouseButtonPress,point(0))
            for i in range(1,21):send(QEvent.Type.MouseMove,point(i))
            first=canvas.grab().toImage()
            for _ in range(5):
                self.assertEqual(canvas.grab().toImage(),first)
            self.assertEqual(CountingPath.lines,20,'Only actual appended segments build the preview path')
            with patch.object(canvas,'update',wraps=canvas.update) as repaint:
                send(QEvent.Type.MouseMove,point(20))
                repaint.assert_not_called()
                for i in range(21,4096):send(QEvent.Type.MouseMove,point(i))
                self.assertEqual(len(canvas.points),4096)
                self.assertEqual(CountingPath.lines,4095)
                repaint.reset_mock()
                for i in range(4096,4110):send(QEvent.Type.MouseMove,point(i))
                repaint.assert_not_called()
                self.assertEqual(len(canvas.points),4096)
            committed=[]
            canvas.brushDrawn.connect(committed.append)
            release=QPointF(view.right()-20,view.bottom()-20)
            final_point=canvas.image_point(release)
            send(QEvent.Type.MouseButtonRelease,release)
            self.assertEqual(len(committed),1)
            self.assertEqual(len(committed[0]),4097)
            self.assertEqual(committed[0][-1],final_point)
            self.assertTrue(canvas._brush_path.isEmpty())
            self.assertEqual(canvas.points,[])
            send(QEvent.Type.MouseButtonPress,point(0));send(QEvent.Type.MouseMove,point(10))
            self.w.switch_mode('crop')
            self.assertIsNone(canvas.start)
            self.assertTrue(canvas._brush_path.isEmpty())
            self.w.switch_mode('brush')
            send(QEvent.Type.MouseButtonPress,point(0));send(QEvent.Type.MouseMove,point(10))
            self.assertTrue(self.w.load_path(self.path))
            self.assertIsNone(canvas.start)
            self.assertTrue(canvas._brush_path.isEmpty())
            send(QEvent.Type.MouseButtonRelease,release)
            self.assertEqual(len(committed),1,'A stale brush must not commit on the next document')
            self.assertEqual(self.w.document.state['annotations'],[])

    def test_bad_image_does_not_destroy_open_image(self):
        self.assertTrue(self.w.load_path(self.path))
        bad=Path(self.tmp.name)/'bad.png';bad.write_bytes(b'bad')
        self.assertFalse(self.w.load_path(bad))
        self.assertTrue(self.w.save_btn.isEnabled())
        self.assertEqual(self.w.document.state['width'],100)
    def test_canceled_delayed_capture_cannot_run_replacement(self):
        launches=[]
        with patch.object(self.w,'launch',side_effect=lambda p,args:launches.append(args)):
            self.w.start_capture('portal')
            self.w.cancel_job()
            self.w.start_capture('portal')
            QTest.qWait(240)
            self.assertEqual(len(launches),1)
            self.assertEqual(launches[0][-1],self.w.job_temp.name)
            self.w.cancel_job()
        self.assertIsNone(self.w.job_temp)

    @unittest.skipUnless(os.environ.get('PENTAD_CAPTURE_OCR_TEST')=='1','Optional installed Tools OCR integration')
    def test_real_tools_ocr_only_reads_edited_image(self):
        from unittest.mock import patch
        source=Path(self.tmp.name)/'ocr.png'
        s=cairo.ImageSurface(cairo.FORMAT_ARGB32,1000,320)
        c=cairo.Context(s);c.set_source_rgb(1,1,1);c.paint()
        c.set_source_rgb(0,0,0);c.select_font_face('Sans');c.set_font_size(54)
        c.move_to(50,85);c.show_text('VISIBLE TEXT')
        c.move_to(50,250);c.show_text('PRIVATE WORDS')
        s.write_to_png(str(source));s.finish()
        self.assertTrue(self.w.ocr_cli,'Tools OCR not advertised')
        self.assertTrue(self.w.load_path(source))
        self.w.apply_box((0,0),(1000,140))
        recognized=[]
        with patch.object(self.w,'ocr_result',side_effect=recognized.append):
            QTest.mouseClick(self.w.ocr_btn,Qt.MouseButton.LeftButton)
            for _ in range(150):
                if self.w.job_temp is None:break
                QTest.qWait(100)
        self.assertIsNone(self.w.job_temp)
        self.assertEqual(len(recognized),1,self.w.status.text())
        self.assertIn('VISIBLE TEXT',' '.join(recognized[0].upper().split()))
        self.assertNotIn('PRIVATE',recognized[0].upper())
