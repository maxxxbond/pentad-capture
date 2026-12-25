"""Normal Qt Widgets window. No layer shell, shell daemon, or global grab."""
from __future__ import annotations
import argparse
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from PySide6.QtCore import QPointF,QProcess,QRectF,QTimer,Qt,Signal
from PySide6.QtGui import QColor,QImage,QPainter,QPen,QPixmap,QShortcut,QKeySequence
from PySide6.QtWidgets import (QApplication,QWidget,QLabel,QHBoxLayout,QVBoxLayout,QPushButton,QFileDialog,
                               QInputDialog,QButtonGroup,QDialog,QPlainTextEdit)
from .capture_job import native_available
from .model import Document
from .engine import pentad_screenshot as shot


class Canvas(QWidget):
    boxDrawn=Signal(object,object)
    def __init__(self):
        super().__init__()
        self.setMinimumSize(280,200)
        self.image=QPixmap()
        self.crop=None
        self.start=None
        self.end=None
        self.setCursor(Qt.CursorShape.CrossCursor)
    def set_image(self,image,crop=None):
        self.image=QPixmap.fromImage(image)
        self.crop=crop
        self.start=self.end=None
        self.update()
    def viewport(self):
        if self.image.isNull():
            return QRectF()
        ratio=min(self.width()/self.image.width(),self.height()/self.image.height())
        w,h=self.image.width()*ratio,self.image.height()*ratio
        return QRectF((self.width()-w)/2,(self.height()-h)/2,w,h)
    def image_point(self,p):
        r=self.viewport()
        if not self.crop or r.isEmpty():
            return None
        return (round(self.crop['x']+max(0,min(1,(p.x()-r.x())/r.width()))*self.crop['width']),
                round(self.crop['y']+max(0,min(1,(p.y()-r.y())/r.height()))*self.crop['height']))
    def paintEvent(self,event):
        p=QPainter(self)
        p.fillRect(self.rect(),QColor('#181c20'))
        if self.image.isNull():
            p.setPen(QColor('#adb6bf'))
            p.drawText(self.rect(),Qt.AlignmentFlag.AlignCenter,'Open a PNG or take a screenshot')
        else:
            p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
            p.drawPixmap(self.viewport(),self.image,QRectF(self.image.rect()))
            if self.start is not None and self.end is not None:
                p.setPen(QPen(QColor('#e8c76d'),2,Qt.PenStyle.DashLine))
                p.drawRect(QRectF(self.start,self.end).normalized().intersected(self.viewport()))
    def mousePressEvent(self,event):
        if event.button()==Qt.MouseButton.LeftButton and self.viewport().contains(event.position()) and self.crop:
            self.start=self.end=event.position()
            self.update()
    def mouseMoveEvent(self,event):
        if self.start is not None:
            self.end=event.position()
            self.update()
    def mouseReleaseEvent(self,event):
        if self.start is not None and event.button()==Qt.MouseButton.LeftButton:
            a,b=self.image_point(self.start),self.image_point(event.position())
            self.start=self.end=None
            self.update()
            if a and b:
                self.boxDrawn.emit(a,b)


class Window(QWidget):
    def __init__(self, path=None):
        super().__init__()
        self.setWindowTitle('Pentad Capture')
        self.resize(860,590)
        self.document=None
        self.preview=QImage()
        self.mode='crop'
        self.process=None
        self.job_temp=None
        self.job_kind=None
        self.cancelled=False
        self.close_after=False
        self.ocr_cli=self.find_ocr()
        layout=QVBoxLayout(self)
        layout.setContentsMargins(12,12,12,12)
        top=QHBoxLayout()
        self.open_btn=self.button(top,'Open PNG…',self.open_file)
        self.portal_btn=self.button(top,'Screenshot…',lambda:self.start_capture('portal'))
        self.portal_btn.setToolTip('Request an interactive screenshot from your desktop portal')
        self.portal_btn.setEnabled(bool(importlib.util.find_spec('gi')))
        self.native_btn=self.button(top,'Native output…',self.choose_native)
        self.native_btn.setVisible(native_available())
        top.addStretch(1)
        self.cancel_btn=self.button(top,'Cancel',self.cancel_job)
        layout.addLayout(top)
        tools=QHBoxLayout()
        self.tool_group=QButtonGroup(self)
        for label,mode in [('Crop','crop'),('Rectangle','rectangle'),('Arrow','arrow'),('Highlight','highlight'),('Redact','redact')]:
            b=self.button(tools,label,lambda checked=False,m=mode:self.switch_mode(m))
            b.setCheckable(True)
            self.tool_group.addButton(b)
            if mode=='crop': b.setChecked(True)
        tools.addStretch(1)
        self.undo_btn=self.button(tools,'Undo',self.undo)
        layout.addLayout(tools)
        self.canvas=Canvas()
        self.canvas.boxDrawn.connect(self.apply_box)
        layout.addWidget(self.canvas,1)
        bottom=QHBoxLayout()
        self.status=QLabel('No image')
        self.status.setWordWrap(True)
        bottom.addWidget(self.status,1)
        self.ocr_btn=self.button(bottom,'OCR',self.start_ocr)
        self.ocr_btn.setToolTip('Recognize text in the edited image using local Pentad Tools')
        self.copy_btn=self.button(bottom,'Copy image',self.copy)
        self.save_btn=self.button(bottom,'Save PNG…',self.save)
        layout.addLayout(bottom)
        QShortcut(QKeySequence('Ctrl+O'),self,activated=self.open_file)
        QShortcut(QKeySequence('Ctrl+Z'),self,activated=self.undo)
        QShortcut(QKeySequence('Ctrl+S'),self,activated=self.save)
        QShortcut(QKeySequence('Escape'),self,activated=self.cancel_job)
        self.refresh_buttons()
        if path:
            self.load_path(path)
    def button(self,layout,label,slot):
        b=QPushButton(label)
        b.setCursor(Qt.CursorShape.PointingHandCursor)
        b.clicked.connect(slot)
        layout.addWidget(b)
        return b
    @staticmethod
    def find_ocr():
        cli=shutil.which('pentad-tools')
        if not cli:
            return None
        try:
            p=subprocess.run([cli,'list'],capture_output=True,timeout=3,check=True)
            data=json.loads(p.stdout)
            if data.get('protocol') != 1:
                return None
            for op in data.get('operations',[]):
                if op.get('id')=='image.ocr' and not op.get('missing'):
                    return cli
        except (OSError,ValueError,TypeError,subprocess.SubprocessError):
            pass
        return None
    def refresh_buttons(self):
        busy=self.process is not None or self.job_temp is not None
        ready=self.document is not None and not busy and not self.preview.isNull()
        self.open_btn.setEnabled(not busy)
        self.portal_btn.setEnabled(not busy and bool(importlib.util.find_spec('gi')))
        self.native_btn.setEnabled(not busy and native_available())
        self.cancel_btn.setEnabled(busy)
        self.canvas.setEnabled(ready)
        for button in self.tool_group.buttons():
            button.setEnabled(ready)
        self.undo_btn.setEnabled(ready and bool(self.document.history))
        self.ocr_btn.setEnabled(ready and bool(self.ocr_cli))
        self.copy_btn.setEnabled(ready)
        self.save_btn.setEnabled(ready)
    def switch_mode(self,mode):
        self.mode=mode
    def open_file(self):
        if self.job_temp is not None:
            return
        path,_=QFileDialog.getOpenFileName(self,'Open screenshot','','PNG images (*.png)')
        if path:
            self.load_path(path)
    def load_path(self,path):
        new=None
        try:
            new=Document(path)
            image=QImage.fromData(new.render())
            if image.isNull():
                raise ValueError('Image cannot be decoded')
        except Exception as err:
            if new: new.close()
            self.status.setText(str(err)[:180])
            return False
        if self.document:
            self.document.close()
        self.document=new
        self.preview=image
        self.canvas.set_image(image,new.state['crop'])
        self.status.setText(f'{image.width()} × {image.height()}')
        self.refresh_buttons()
        return True
    def render(self):
        image=QImage.fromData(self.document.render())
        if image.isNull():
            raise ValueError('Image cannot be decoded')
        self.preview=image
        self.canvas.set_image(image,self.document.state['crop'])
        self.status.setText(f'{image.width()} × {image.height()}')
        self.refresh_buttons()
    def apply_box(self,a,b):
        if not self.document or self.job_temp is not None:
            return
        changed=False
        try:
            changed=self.document.box(self.mode,a,b)
            if changed: self.render()
        except Exception as err:
            if changed: self.document.undo()
            self.status.setText(str(err)[:180])
    def undo(self):
        if self.document and self.job_temp is None and self.document.undo():
            self.render()
    def copy(self):
        if not self.preview.isNull() and self.job_temp is None:
            QApplication.clipboard().setImage(self.preview)
            self.status.setText('Copied edited image')
    def save(self):
        if not self.document or self.job_temp is not None:
            return
        path=QFileDialog.getExistingDirectory(self,'Save screenshot in folder',str(Path.home()))
        if path: self.save_to(path)
    def save_to(self,path):
        try:
            if not self.document or self.job_temp is not None:
                raise ValueError('No editable image')
            result=self.document.save(path)
            self.status.setText(f'Saved {result.name}')
            return result
        except Exception as err:
            self.status.setText(str(err)[:180])
            return None
    def choose_native(self):
        if self.job_temp is not None or not native_available():
            return
        outputs=[s.name() for s in QApplication.screens() if s.name()]
        if not outputs:
            self.status.setText('No native outputs available');return
        output,ok=QInputDialog.getItem(self,'Capture native output','Capture this monitor now:',outputs,0,False)
        if ok: self.start_capture('native',output)
    def start_capture(self,backend,output=None):
        if self.job_temp is not None:
            return
        self.job_temp=tempfile.TemporaryDirectory(prefix='pentad-capture-job-')
        args=['-I',str(Path(__file__).with_name('capture_job.py')),backend,self.job_temp.name]
        if output is not None: args.append(output)
        self.job_kind='capture'
        self.cancelled=False
        self.status.setText('Waiting for screenshot…')
        self.refresh_buttons()
        self.showMinimized()
        # Avoid including this window in a direct native capture. The desktop controls final timing.
        job=self.job_temp
        QTimer.singleShot(180,lambda:self.launch(sys.executable,args) if self.job_temp is job else None)
    def start_ocr(self):
        if not self.document or self.job_temp is not None or not self.ocr_cli:
            return
        self.job_temp=tempfile.TemporaryDirectory(prefix='pentad-capture-ocr-')
        try:
            path=Path(self.job_temp.name)/'edited.png'
            with path.open('xb') as f:
                f.write(self.document.render())
            self.job_kind='ocr'
            self.cancelled=False
            self.refresh_buttons()
            self.status.setText('Recognizing edited image…')
            payload=json.dumps({'operation':'image.ocr','inputs':[path.as_uri()],'options':{}}).encode()
            self.launch(self.ocr_cli,['run','--protocol','1'],payload)
        except Exception as err:
            self.clear_job()
            self.status.setText(str(err)[:180])
    def launch(self,program,args,payload=None):
        if self.job_temp is None or self.cancelled:
            self.clear_job()
            return
        process=QProcess(self)
        self.process=process
        process.setProgram(program)
        process.setArguments(args)
        if payload is not None:
            def feed():
                process.write(payload)
                process.closeWriteChannel()
            process.started.connect(feed)
        process.errorOccurred.connect(lambda err:self.failed_to_start(process,err))
        process.finished.connect(lambda code,status:self.finished(process,code))
        process.start()
    def failed_to_start(self,process,err):
        if self.process is process and err==QProcess.ProcessError.FailedToStart:
            self.finished(process,1)
    def cancel_job(self):
        if self.job_temp is None: return
        self.cancelled=True
        if not self.process:
            self.clear_job()
            self.status.setText('Canceled')
            return
        process=self.process
        self.status.setText('Canceling…')
        process.terminate()
        QTimer.singleShot(9000,lambda:process.kill() if self.process is process else None)
    def clear_job(self):
        process=self.process
        kind=self.job_kind
        self.process=None
        if process: process.deleteLater()
        if self.job_temp: self.job_temp.cleanup()
        self.job_temp=None
        self.job_kind=None
        if kind=='capture': self.showNormal()
        self.refresh_buttons()
        if self.close_after: QTimer.singleShot(0,self.close)
    def finished(self,process,code):
        if self.process is not process: return
        kind=self.job_kind
        try:
            result=json.loads(bytes(process.readAllStandardOutput()))
            if not isinstance(result,dict): raise ValueError()
        except ValueError:
            result={'ok':False,'reason':'io','message':'Capture helper stopped without a valid result'}
        canceled=self.cancelled or result.get('reason')=='cancelled' or result.get('cancelled') is True
        if canceled:
            self.status.setText('Canceled')
        elif code==0 and result.get('ok') is True:
            if kind=='capture':
                self.load_path(Path(self.job_temp.name)/'source.png')
            elif kind=='ocr' and isinstance(result.get('text'),str):
                text=result['text']
                self.status.setText('OCR ready')
                self.ocr_result(text)
        else:
            self.status.setText(str(result.get('message') or result.get('reason') or 'Capture failed')[:180])
        self.clear_job()
    def ocr_result(self,text):
        dlg=QDialog(self)
        dlg.setWindowTitle('Recognized text')
        dlg.resize(480,360)
        layout=QVBoxLayout(dlg)
        result=QPlainTextEdit(text);result.setReadOnly(True)
        layout.addWidget(result,1)
        actions=QHBoxLayout();layout.addLayout(actions);actions.addStretch(1)
        self.button(actions,'Copy text',lambda:QApplication.clipboard().setText(text))
        self.button(actions,'Close',dlg.accept)
        dlg.show()
        dlg.setAttribute(Qt.WidgetAttribute.WA_DeleteOnClose)
    def closeEvent(self,event):
        if self.job_temp is not None:
            self.close_after=True
            self.cancel_job()
            event.ignore()
        else:
            if self.document:
                self.document.close()
                self.document=None
            event.accept()


def main(argv=None):
    parser=argparse.ArgumentParser(description='Local Pentad Capture editor')
    parser.add_argument('png',nargs='?')
    args=parser.parse_args(argv)
    app=QApplication([sys.argv[0]])
    app.setApplicationName('Pentad Capture')
    window=Window(args.png)
    window.show()
    return app.exec()

if __name__=='__main__':
    raise SystemExit(main())
