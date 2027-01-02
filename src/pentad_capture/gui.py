"""Normal Qt Widgets window. No layer shell, shell daemon, or global grab."""
from __future__ import annotations
import argparse
import importlib.util
import json
from pathlib import Path
import sys
import tempfile

from PySide6.QtCore import QPointF,QProcess,QRectF,QTimer,Qt,Signal
from PySide6.QtGui import QColor,QIcon,QImage,QPainter,QPainterPath,QPen,QPixmap,QShortcut,QKeySequence
from PySide6.QtWidgets import (QApplication,QWidget,QLabel,QHBoxLayout,QVBoxLayout,QPushButton,QFileDialog,
                               QInputDialog,QButtonGroup,QDialog,QPlainTextEdit,QComboBox,QColorDialog,QSpinBox,QListWidget)
from .capture_job import native_available, region_available, window_backend
from .appearance import CaptureButton, paint_canvas_background, setup_window
from .model import Document
from .editor_widgets import PinnedImage, copy_png_to_clipboard, preview_image
from .engine import pentad_screenshot as shot
from .tools_client import discover_tools, qr_request, qr_codes, MAX_REPLY


class Canvas(QWidget):
    boxDrawn=Signal(object,object)
    brushDrawn=Signal(object)
    def __init__(self):
        super().__init__()
        self.setMinimumSize(280,200)
        self.image=QPixmap()
        self.crop=None
        self.start=None
        self.end=None
        self.mode='crop'
        self.stroke=4
        self.ink=QColor('#e45d63')
        self.points=[]
        # Only the current gesture owns this transient preview path.
        # points remains the document-space conversion source on release.
        self._brush_path=QPainterPath()
        self.qr_bounds=[]
        self.setCursor(Qt.CursorShape.CrossCursor)
    def set_image(self,image,crop=None):
        self.image=QPixmap.fromImage(image)
        self.crop=crop
        self.clear_gesture()
        self.qr_bounds=[]
        self.update()
    def clear_gesture(self):
        self.start=self.end=None
        self.points=[]
        self._brush_path=QPainterPath()
    def viewport(self):
        if self.image.isNull():
            return QRectF()
        margin=16
        ratio=min(max(1,self.width()-margin*2)/self.image.width(),max(1,self.height()-margin*2)/self.image.height())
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
        paint_canvas_background(self,p)
        if not self.image.isNull():
            p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
            p.drawPixmap(self.viewport(),self.image,QRectF(self.image.rect()))
            if self.qr_bounds:
                view=self.viewport()
                p.setPen(QPen(QColor(160,170,165,220),1))
                p.setBrush(Qt.BrushStyle.NoBrush)
                p.setClipRect(view)
                for x1,y1,x2,y2 in self.qr_bounds:
                    x=view.x()+x1*view.width()/self.image.width()
                    y=view.y()+y1*view.height()/self.image.height()
                    w=(x2-x1)*view.width()/self.image.width()
                    h=(y2-y1)*view.height()/self.image.height()
                    p.drawRect(QRectF(x,y,w,h))
                p.setClipping(False)
            if self.start is not None and self.end is not None:
                p.setClipRect(self.viewport())
                if self.mode == 'brush':
                    width=max(1,self.stroke*self.viewport().width()/max(1,self.crop['width']))
                    p.setPen(QPen(self.ink,width,Qt.PenStyle.SolidLine,Qt.PenCapStyle.RoundCap,Qt.PenJoinStyle.RoundJoin))
                    p.drawPath(self._brush_path)
                else:
                    p.setPen(QPen(QColor('#e8c76d'),2,Qt.PenStyle.DashLine))
                    if self.mode in ('arrow','line'):
                        p.drawLine(self.start,self.end)
                    elif self.mode not in ('text','step'):
                        p.drawRect(QRectF(self.start,self.end).normalized())
    def mousePressEvent(self,event):
        # QR/crop and other edge-to-edge edits must work at fractional Qt viewport edges.
        # A rounded device-pixel click can be half a logical pixel outside; image_point clamps it.
        if event.button()==Qt.MouseButton.LeftButton and self.crop and self.viewport().adjusted(-0.51,-0.51,0.51,0.51).contains(event.position()):
            self.start=self.end=event.position()
            self.points=[self.start]
            self._brush_path=QPainterPath(self.start)
            self.update()
    def mouseMoveEvent(self,event):
        if self.start is not None:
            previous=self.end
            self.end=event.position()
            if self.mode=='brush':
                # The visible preview is unchanged at the point cap or on
                # repeated positions; the release endpoint is still committed.
                if len(self.points)<4096 and self.points[-1]!=self.end:
                    self.points.append(self.end)
                    self._brush_path.lineTo(self.end)
                    self.update()
            elif self.end!=previous:
                self.update()
    def mouseReleaseEvent(self,event):
        if self.start is not None and event.button()==Qt.MouseButton.LeftButton:
            a,b=self.image_point(self.start),self.image_point(event.position())
            points=[self.image_point(p) for p in self.points]
            self.clear_gesture()
            self.update()
            if a is not None and b is not None:
                if self.mode=='brush':
                    if points[-1]!=b: points.append(b)
                    self.brushDrawn.emit(points)
                else:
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
        self.ocr_cli,self.qr_cli=discover_tools()
        self.ink='#e45d63'
        self.mode_colors={}
        self.mode_sizes={}
        self._pins=set()
        layout=QVBoxLayout(self)
        layout.setContentsMargins(12,12,12,12)
        top=QHBoxLayout()
        self.open_btn=self.button(top,'Open PNG…',self.open_file)
        self.portal_btn=self.button(top,'Screenshot…',lambda:self.request_mode('portal'))
        self.portal_btn.setToolTip('Your desktop chooses the available screenshot modes. Install PyGObject and a Screenshot portal backend if unavailable.')
        self.portal_btn.setEnabled(bool(importlib.util.find_spec('gi')))
        self.native_btn=self.button(top,'Native capture…',self.choose_native)
        self.native_btn.setToolTip('Explicit Wayland native capture (requires grim; selection modes also need slurp)')
        self.native_btn.setVisible(native_available())
        self.delay_box=QComboBox()
        self.delay_box.setAccessibleName('Capture delay')
        self.delay_box.setToolTip('Delay before the capture request or chooser opens')
        for seconds,text in ((0,'No delay'),(3,'3 seconds'),(5,'5 seconds'),(10,'10 seconds')):
            self.delay_box.addItem(text,seconds)
        top.addWidget(self.delay_box)
        top.addStretch(1)
        self.cancel_btn=self.button(top,'Cancel',self.cancel_job)
        layout.addLayout(top)
        self.tool_group=QButtonGroup(self)
        self.tool_buttons={}
        for index,group in enumerate([
            [('Crop','crop'),('Rectangle','rectangle'),('Ellipse','ellipse'),('Arrow','arrow'),('Line','line'),('Brush','brush')],
            [('Text','text'),('Step','step'),('Highlight','highlight'),('Redact','redact'),('Blur','blur'),('Spotlight','spotlight')],
        ]):
            tools=QHBoxLayout()
            for label,mode in group:
                b=self.button(tools,label,lambda checked=False,m=mode:self.switch_mode(m))
                b.setCheckable(True)
                self.tool_group.addButton(b)
                self.tool_buttons[mode]=b
                if mode=='crop': b.setChecked(True)
            tools.addStretch(1)
            if index==0:
                self.undo_btn=self.button(tools,'Undo',self.undo)
            else:
                self.color_btn=self.button(tools,'Color',self.choose_color)
                self.color_btn.setToolTip('Annotation color')
                self.size_control=QSpinBox()
                self.size_control.setRange(1,100)
                self.size_control.setValue(4)
                self.size_control.setSuffix(' px')
                self.size_control.setToolTip('Stroke size in image pixels; also controls text and numbered markers')
                self.size_control.setAccessibleName('Annotation size')
                tools.addWidget(self.size_control)
            layout.addLayout(tools)
        self.canvas=Canvas()
        self.canvas.boxDrawn.connect(self.apply_box)
        self.canvas.brushDrawn.connect(self.apply_brush)
        self.size_control.valueChanged.connect(self.update_ink)
        self.update_ink()
        layout.addWidget(self.canvas,1)
        bottom=QHBoxLayout()
        self.status=QLabel('No image')
        self.status.setWordWrap(True)
        bottom.addWidget(self.status,1)
        self.ocr_btn=self.button(bottom,'OCR',self.start_ocr)
        self.ocr_btn.setToolTip('Recognize text in the edited image using local Pentad Tools')
        self.qr_btn=self.button(bottom,'Scan QR',self.start_qr)
        self.qr_btn.setToolTip('Decode QR codes locally with Pentad Tools and ZBar')
        self.pin_btn=self.button(bottom,'Pin',self.pin)
        self.pin_btn.setToolTip('Open edited image in a separate floating window')
        self.copy_btn=self.button(bottom,'Copy image',self.copy)
        self.save_btn=self.button(bottom,'Save PNG…',self.save)
        layout.addLayout(bottom)
        QShortcut(QKeySequence('Ctrl+O'),self,activated=self.open_file)
        QShortcut(QKeySequence('Ctrl+Z'),self,activated=self.undo)
        QShortcut(QKeySequence('Ctrl+S'),self,activated=self.save)
        QShortcut(QKeySequence('Ctrl+C'),self,activated=self.copy)
        QShortcut(QKeySequence('Escape'),self,activated=self.cancel_job)
        setup_window(self)
        self.refresh_buttons()
        if path:
            self.load_path(path)
    def button(self,layout,label,slot):
        b=CaptureButton(label)
        b.setCursor(Qt.CursorShape.PointingHandCursor)
        b.clicked.connect(slot)
        layout.addWidget(b)
        return b
    def refresh_buttons(self):
        busy=self.process is not None or self.job_temp is not None
        ready=self.document is not None and not busy and not self.preview.isNull()
        self.open_btn.setEnabled(not busy)
        self.portal_btn.setEnabled(not busy and bool(importlib.util.find_spec('gi')))
        self.native_btn.setEnabled(not busy and native_available())
        self.delay_box.setEnabled(not busy)
        self.cancel_btn.setEnabled(busy)
        self.canvas.setEnabled(ready)
        for button in self.tool_group.buttons():
            button.setEnabled(ready)
        self.undo_btn.setEnabled(ready and bool(self.document.history))
        self.ocr_btn.setEnabled(ready and bool(self.ocr_cli))
        self.ocr_btn.setToolTip('Recognize edited image text locally' if self.ocr_cli else 'OCR requires Pentad Tools with local Tesseract')
        self.qr_btn.setToolTip('Decode edited image codes locally with Pentad Tools' if self.qr_cli else 'QR requires a compatible Pentad Tools with ZBar; relaunch after installation')
        self.qr_btn.setEnabled(ready and bool(self.qr_cli))
        self.pin_btn.setEnabled(ready)
        self.color_btn.setEnabled(ready and self.mode not in ('crop','redact','blur','spotlight'))
        self.size_control.setEnabled(ready and self.mode not in ('crop','redact','highlight','spotlight'))
        self.copy_btn.setEnabled(ready)
        self.save_btn.setEnabled(ready)
    def switch_mode(self,mode):
        if mode not in self.tool_buttons:
            return
        self.mode=mode
        self.canvas.mode=mode
        self.tool_buttons[mode].setChecked(True)
        self.ink=self.mode_colors.get(mode,{'highlight':'#ffdd65','redact':'#111111'}.get(mode,'#e45d63'))
        default={'text':24,'step':32}.get(mode,4)
        lower,upper={'text':(6,256),'step':(16,256),'blur':(2,21)}.get(mode,(1,100))
        self.size_control.blockSignals(True)
        self.size_control.setRange(lower,upper)
        self.size_control.setSuffix('' if mode=='blur' else ' px')
        self.size_control.setToolTip({'text':'Font size in image pixels','step':'Marker diameter in image pixels',
            'blur':'Pixelation strength (block width = 3 × value)'}.get(mode,'Stroke width in image pixels'))
        self.size_control.setValue(self.mode_sizes.get(mode,default))
        self.size_control.blockSignals(False)
        self.update_ink()
        self.refresh_buttons()
        self.canvas.clear_gesture()
        self.canvas.update()
    def choose_color(self):
        color=QColorDialog.getColor(QColor(self.ink),self,'Annotation color')
        if color.isValid():
            self.ink=color.name()
            self.mode_colors[self.mode]=self.ink
            self.update_ink()
    def update_ink(self,_=None):
        ink=QColor(self.ink)
        image=QPixmap(16,16);image.fill(ink)
        self.color_btn.setIcon(QIcon(image))
        self.canvas.ink=ink
        self.canvas.stroke=self.size_control.value()
        self.mode_sizes[self.mode]=self.canvas.stroke
        self.canvas.update()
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
            image=preview_image(new)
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
        image=preview_image(self.document)
        if image.isNull():
            raise ValueError('Image cannot be decoded')
        self.preview=image
        self.canvas.set_image(image,self.document.state['crop'])
        self.status.setText(f'{image.width()} × {image.height()}')
        self.refresh_buttons()
    def apply_edit(self,operation):
        if not self.document or self.job_temp is not None:
            return
        old_state=self.document.state
        old_history=list(self.document.history)
        try:
            if operation():
                self.render()
        except Exception as err:
            # Preserve the last successful image and edit history on any render failure.
            self.document.state=old_state
            self.document.history=old_history
            self.status.setText(str(err)[:180])
            self.refresh_buttons()
    def apply_box(self,a,b):
        if not self.document or self.job_temp is not None:
            return
        size=self.size_control.value()
        if self.mode=='text':
            value,ok=QInputDialog.getMultiLineText(self,'Add text','Text at the selected point:')
            if ok:
                self.apply_edit(lambda:self.document.text(a,value,self.ink,size))
        elif self.mode=='step':
            self.apply_edit(lambda:self.document.step(a,self.ink,size))
        elif self.mode!='brush':
            self.apply_edit(lambda:self.document.box(self.mode,a,b,self.ink,size))
    def apply_brush(self,points):
        self.apply_edit(lambda:self.document.brush(points,self.ink,self.size_control.value()))
    def undo(self):
        if self.document and self.job_temp is None:
            self.apply_edit(self.document.undo)
    def copy(self):
        if self.document and not self.preview.isNull() and self.job_temp is None:
            try:
                copy_png_to_clipboard(self.document.render())
                self.status.setText('Copied edited image')
            except Exception as err:
                self.status.setText(str(err)[:180])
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
    def pin(self):
        if self.preview.isNull() or self.job_temp is not None:
            return
        pixels=sum(p.image.width()*p.image.height() for p in self._pins)
        if len(self._pins)>=8 or pixels+self.preview.width()*self.preview.height()>shot.MAX_PIXELS:
            self.status.setText('Close an existing pin to free room for another image')
            return
        try:
            # Pin is an explicit snapshot action. Keep its exact PNG for future
            # Copy even after the document is replaced, edited or closed.
            window=PinnedImage(self.preview,self.document.render())
        except Exception as err:
            self.status.setText(str(err)[:180])
            return
        self._pins.add(window)
        window.destroyed.connect(lambda _=None:self._pins.discard(window))
        window.show()
        self.status.setText('Pinned edited image')
        return window
    def start_qr(self):
        if not self.document or self.job_temp is not None:
            return
        if not self.qr_cli:
            self.status.setText('QR scan unavailable • Install compatible Pentad Tools and ZBar, then relaunch')
            return
        self.canvas.qr_bounds=[]
        self.canvas.update()
        self.job_temp=tempfile.TemporaryDirectory(prefix='pentad-capture-qr-')
        try:
            path=Path(self.job_temp.name)/'edited.png'
            with path.open('xb') as f:
                f.write(self.document.render())
            self.job_kind='qr'
            self.cancelled=False
            self.refresh_buttons()
            self.status.setText('Scanning edited image…')
            self.launch(self.qr_cli,['run','--protocol','1'],qr_request(path))
        except Exception as err:
            self.clear_job()
            self.status.setText(str(err)[:180])
    def qr_result(self,codes):
        if not codes:
            self.status.setText('No QR codes found in the edited image')
            return
        bounds=[]
        for code in codes:
            box=code.get('bounds')
            if (isinstance(box,list) and len(box)==4 and all(type(v) is int for v in box)
                    and 0<=box[0]<box[2]<=self.preview.width() and 0<=box[1]<box[3]<=self.preview.height()):
                bounds.append(box)
        self.canvas.qr_bounds=bounds
        self.canvas.update()
        texts=[code['text'] if isinstance(code.get('text'),str) else code['dataBase64'] for code in codes]
        binary=[code.get('text') is None for code in codes]
        dlg=QDialog(self)
        dlg.setWindowTitle('Decoded QR codes')
        dlg.resize(480,360)
        layout=QVBoxLayout(dlg)
        note=QLabel('Decoded locally. Review the content; no links are opened.')
        note.setWordWrap(True)
        layout.addWidget(note)
        items=QListWidget()
        items.setAccessibleName('Decoded QR codes')
        for i in range(len(codes)):
            items.addItem(f'QR code {i+1}' + (' (binary)' if binary[i] else ''))
        layout.addWidget(items)
        result=QPlainTextEdit()
        result.setAccessibleName('Decoded QR payload')
        result.setReadOnly(True)
        layout.addWidget(result,1)
        actions=QHBoxLayout();layout.addLayout(actions);actions.addStretch(1)
        copy=self.button(actions,'Copy code text',lambda:QApplication.clipboard().setText(texts[items.currentRow()]) if items.currentRow()>=0 else None)
        copy.setToolTip('Copy complete decoded text or the explicitly labeled Base64 payload')
        def selected(index):
            if 0<=index<len(codes):
                copy.setText('Copy Base64 payload' if binary[index] else 'Copy code text')
                # Render invisible control / formatting chars explicitly instead of concealing them.
                import unicodedata
                result.setPlainText(''.join(f'\\u{ord(c):04x}' if unicodedata.category(c) in ('Cc','Cf') and c not in '\n\t' else c for c in texts[index]))
        items.currentRowChanged.connect(selected)
        items.setCurrentRow(0)
        self.button(actions,'Close',dlg.accept)
        dlg.setAttribute(Qt.WidgetAttribute.WA_DeleteOnClose)
        dlg.show()
        return dlg
    def choose_native(self):
        if self.job_temp is not None or not native_available():
            return
        modes=[('Screen','screen'),('All displays','all')]
        if region_available(): modes.insert(0,('Region','region'))
        if window_backend(): modes.insert(1,('Window area (visible pixels)','window'))
        choice,ok=QInputDialog.getItem(self,'Native capture','Choose what to capture:',
                                      [m[0] for m in modes],0,False)
        if ok: self.request_mode(dict(modes)[choice])
    def request_mode(self,mode,output=None,delay=None):
        if self.job_temp is not None:
            return False
        if mode=='portal':
            if not importlib.util.find_spec('gi'):
                self.status.setText('Screenshot portal requires PyGObject. Install it and a desktop screenshot portal backend.')
                return False
            backend='portal'
        else:
            if not native_available():
                self.status.setText('Native capture is unavailable. Use Screenshot… to request your desktop chooser separately.')
                return False
            if mode=='region' and not region_available():
                self.status.setText('Native region capture requires slurp. Install it or try Screenshot… separately.')
                return False
            if mode=='window' and not window_backend():
                self.status.setText('Native window area needs Hyprland or Sway and slurp. Try Screenshot… separately.')
                return False
            if mode=='screen':
                outputs=list(dict.fromkeys(screen.name() for screen in QApplication.screens() if screen.name()))
                if not outputs:
                    self.status.setText('No native outputs available')
                    return False
                if output is None:
                    output,ok=QInputDialog.getItem(self,'Capture native output','Capture this monitor:',outputs,0,False)
                    if not ok: return False
                if output not in outputs:
                    self.status.setText('Requested monitor is no longer available. Choose again.')
                    return False
                backend='native'
            else:
                backend={'region':'native-region','window':'native-window','all':'native-all'}.get(mode)
                if backend is None:
                    self.status.setText('Unknown capture mode')
                    return False
        self.start_capture(backend,output,delay=delay)
        return True
    def start_capture(self,backend,output=None,delay=None):
        if self.job_temp is not None:
            return
        self.job_temp=tempfile.TemporaryDirectory(prefix='pentad-capture-job-')
        args=['-I',str(Path(__file__).with_name('capture_job.py')),backend,self.job_temp.name]
        if output is not None: args.append(output)
        self.job_kind='capture'
        self.cancelled=False
        self.refresh_buttons()
        job=self.job_temp
        seconds=self.delay_box.currentData() if delay is None else delay
        def begin():
            if self.job_temp is not job: return
            self.status.setText('Waiting for screenshot…')
            self.step_aside()
            # Avoid including our editor in a native capture. Desktop controls final timing.
            QTimer.singleShot(180,lambda:self.launch(sys.executable,args) if self.job_temp is job else None)
        def countdown(n):
            if self.job_temp is not job: return
            if n<=0: begin(); return
            self.status.setText(f'Screenshot in {n} s — Esc to cancel')
            QTimer.singleShot(1000,lambda:countdown(n-1))
        countdown(int(seconds or 0))
    def step_aside(self):
        # A Wayland window can minimize itself but cannot undo it, so unmap it there.
        if QApplication.platformName().startswith('wayland'):
            QApplication.setQuitOnLastWindowClosed(False)
            self.hide()
        else: self.showMinimized()
    def step_back(self):
        if self.isMinimized(): self.showNormal()
        else: self.show()
        QApplication.setQuitOnLastWindowClosed(True)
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
        if kind=='capture': self.step_back()
        self.refresh_buttons()
        if self.close_after: QTimer.singleShot(0,self.close)
    def finished(self,process,code):
        if self.process is not process: return
        kind=self.job_kind
        try:
            raw=bytes(process.readAllStandardOutput())
            if kind=='qr' and len(raw)>MAX_REPLY: raise ValueError()
            result=json.loads(raw)
            if not isinstance(result,dict): raise ValueError()
        except (ValueError,RecursionError):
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
            elif kind=='qr':
                try:
                    codes=qr_codes(result)
                    self.status.setText('QR scan complete (result limit reached)' if result['truncated'] else 'QR scan complete')
                    self.qr_result(codes)
                except (ValueError,UnicodeError):
                    self.status.setText('Invalid Tools QR response')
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
    parser.add_argument('png',nargs='?',help='Open an existing PNG')
    parser.add_argument('--capture',choices=('portal','region','screen','window','all'),
                        help='Open an explicit capture mode; window means visible window area')
    parser.add_argument('--output',help='Exact native output name with --capture screen')
    parser.add_argument('--delay',type=int,choices=range(11),default=0,metavar='SECONDS',
                        help='Wait 0 to 10 seconds before the screenshot request')
    args=parser.parse_args(argv)
    if args.png and args.capture: parser.error('Choose an image or a capture mode, not both')
    if args.output is not None and args.capture!='screen': parser.error('--output requires --capture screen')
    if args.delay and not args.capture: parser.error('--delay requires --capture')
    app=QApplication([sys.argv[0]])
    app.setApplicationName('Pentad Capture')
    app.setDesktopFileName('com.github.maxxxbond.PentadCapture')
    window=Window(args.png)
    window.show()
    if args.capture:
        QTimer.singleShot(0,lambda:window.request_mode(args.capture,args.output,args.delay))
    return app.exec()

if __name__=='__main__':
    raise SystemExit(main())
