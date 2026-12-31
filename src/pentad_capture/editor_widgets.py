"""Image presentation helpers; no desktop/window discovery, persistence, or network."""
import cairo

from PySide6.QtCore import Qt
from PySide6.QtGui import QImage,QPixmap,QStandardItemModel
from PySide6.QtWidgets import QApplication,QWidget,QLabel,QHBoxLayout,QVBoxLayout,QPushButton,QSizePolicy


def _copied_preview(document):
    """Compatibility path: detach a borrowed Cairo surface before release."""
    surface = document.render_surface()
    try:
        image = QImage(surface.get_data(),surface.get_width(),surface.get_height(),surface.get_stride(),
                       QImage.Format.Format_ARGB32_Premultiplied)
        return image.copy()
    finally:
        surface.finish()


class _PreviewBufferUnavailable(Exception):
    pass


def _qt_surface(image, width, height):
    # Both formats are native-order premultiplied ARGB32. A fresh QImage
    # owns its pixels; require the packed stride. The renderer initializes
    # every pixel with SOURCE before any overlay.
    stride = image.bytesPerLine()
    if stride != width * 4 or image.sizeInBytes() != stride * height:
        raise _PreviewBufferUnavailable()
    try:
        return cairo.ImageSurface.create_for_data(image.bits(),cairo.FORMAT_ARGB32,width,height,stride)
    except (TypeError,ValueError,BufferError):
        raise _PreviewBufferUnavailable() from None


def preview_image(document):
    """Render into fresh Qt-owned pixels; never return a borrowed Cairo buffer."""
    image = None
    def allocate(width,height):
        nonlocal image
        image = QImage(width,height,QImage.Format.Format_ARGB32_Premultiplied)
        if image.isNull():
            raise MemoryError('Could not allocate edited image preview')
        return _qt_surface(image,width,height)
    try:
        surface = document.render_surface(surface_factory=allocate)
    except _PreviewBufferUnavailable:
        # Only allocation/buffer compatibility can take the old detached
        # path. A render failure itself must not retry or publish pixels.
        image = None
    else:
        surface.finish()
        del surface  # Release Cairo's buffer export before sharing the QImage.
        return image
    return _copied_preview(document)


def copy_png_to_clipboard(png):
    """Offer canonical PNG bytes and a straight image for Qt-native consumers.

    The fast canvas preview uses premultiplied ARGB32; letting Qt encode that
    representation can round translucent channels differently from Cairo.
    Decode the already-rendered PNG only for an explicit clipboard action.
    """
    image=QImage.fromData(png,'PNG')
    if image.isNull():
        raise ValueError('Edited PNG cannot be decoded')
    if image.format() not in (QImage.Format.Format_ARGB32,QImage.Format.Format_RGB32):
        image=image.convertToFormat(QImage.Format.Format_ARGB32)
    if image.isNull():
        raise ValueError('Edited PNG cannot be decoded')
    # A C++-created QMimeData avoids a PySide6 ownership/destruction crash
    # (reproduced with Python-created QMimeData on Qt offscreen/minimal).
    # QStandardItemModel's documented mimeData() creates a transferable object,
    # just as for drag-and-drop. Strip the temporary model's formats before
    # handing ownership to QClipboard; never mutate clipboard-owned data.
    factory=QStandardItemModel(1,1)
    index=factory.index(0,0)
    factory.setData(index,'')
    mime=factory.mimeData([index])
    if mime is None:
        raise ValueError('Could not create image clipboard data')
    mime.clear()
    mime.setData('image/png',png)
    mime.setImageData(image)
    QApplication.clipboard().setMimeData(mime)


class PinnedImage(QWidget):
    """An ordinary top-level window asking the compositor to stay above others."""
    def __init__(self,image,png):
        super().__init__(None,Qt.WindowType.Window|Qt.WindowType.WindowStaysOnTopHint)
        self.setAttribute(Qt.WidgetAttribute.WA_DeleteOnClose)
        self.setWindowTitle('Pentad Capture • Pin')
        self.image=image.copy()
        self.png=png
        layout=QVBoxLayout(self)
        layout.setContentsMargins(8,8,8,8)
        row=QHBoxLayout()
        label=QLabel(f'{image.width()} × {image.height()}')
        row.addWidget(label);row.addStretch(1)
        copy=QPushButton('Copy image')
        copy.clicked.connect(self.copy_image)
        row.addWidget(copy)
        close=QPushButton('Close')
        close.clicked.connect(self.close)
        row.addWidget(close);layout.addLayout(row)
        self.content=QLabel()
        self.content.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.content.setMinimumSize(120,80)
        self.content.setSizePolicy(QSizePolicy.Policy.Ignored,QSizePolicy.Policy.Ignored)
        layout.addWidget(self.content,1)
        screen=QApplication.primaryScreen()
        maxw,maxh=(600,400) if screen is None else (max(200,int(screen.availableGeometry().width()*.48)),
                                                      max(160,int(screen.availableGeometry().height()*.48)))
        shown=self.image.scaled(maxw,maxh,Qt.AspectRatioMode.KeepAspectRatio,Qt.TransformationMode.SmoothTransformation)
        self.content.setPixmap(QPixmap.fromImage(shown))
        self.resize(max(240,shown.width()+16),max(120,shown.height()+54))
    def copy_image(self):
        copy_png_to_clipboard(self.png)

    def resizeEvent(self,event):
        super().resizeEvent(event)
        if hasattr(self,'content') and not self.image.isNull():
            shown=self.image.scaled(self.content.size(),Qt.AspectRatioMode.KeepAspectRatio,Qt.TransformationMode.SmoothTransformation)
            self.content.setPixmap(QPixmap.fromImage(shown))
