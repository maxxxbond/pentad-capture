"""Standalone Capture presentation.

The editor remains a regular Qt window. These tokens and symbols mirror the
Pentad Shell design system without depending on Quickshell or a desktop theme.
The widget actions, signals, and document are owned by the editor, not here.
"""
from __future__ import annotations

from dataclasses import dataclass
from functools import lru_cache
import os
from pathlib import Path

from PySide6.QtCore import QByteArray, QEvent, QObject, QPointF, QRect, QRectF, QSize, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QFontDatabase, QIcon, QPainter, QPalette, QPixmap
from PySide6.QtSvg import QSvgRenderer
from PySide6.QtWidgets import (QApplication, QHBoxLayout, QLabel, QLayout, QPushButton, QSizePolicy, QSpacerItem,
                               QStyle, QStyleOptionButton, QStylePainter, QWidget)


ASSETS = Path(__file__).with_name("assets")


@dataclass(frozen=True)
class Tokens:
    surface: str
    raised: str
    overlay: str
    text: str
    muted: str
    faint: str
    matte: str
    accent: str
    on_accent: str
    hover: str
    focus: str
    selected: str
    selected_focus: str
    outline: str


DARK = Tokens(
    "#0D0F0D", "#191D18", "#242A22", "#F2F4F1", "#B1B9AD", "#727B6F",
    "#141914", "#869677", "#101710", "#2D362B", "#3A4736", "#3C5037",
    "#486343", "#52604D",
)
LIGHT = Tokens(
    "#F9FAF7", "#EEF0EA", "#E2E6DD", "#161A15", "#555E51", "#727A6E",
    "#E4E8DE", "#3E4A37", "#FFFFFF", "#D7DED2", "#CEDBC8", "#D4E1CD",
    "#BDD2B6", "#A4AE9D",
)


def system_tokens() -> Tokens:
    requested = os.environ.get("PENTAD_CAPTURE_THEME", "system").casefold()
    if requested == "dark":
        return DARK
    if requested == "light":
        return LIGHT
    app = QApplication.instance()
    if app is None:
        return DARK
    hints = app.styleHints()
    if hasattr(hints, "colorScheme"):
        scheme = hints.colorScheme()
        if scheme == Qt.ColorScheme.Dark:
            return DARK
        if scheme == Qt.ColorScheme.Light:
            return LIGHT
    return DARK if app.palette().color(QPalette.ColorRole.Window).lightness() < 128 else LIGHT


@lru_cache(maxsize=1)
def geist_family() -> str:
    file = ASSETS / "fonts" / "Geist-Variable.ttf"
    font_id = QFontDatabase.addApplicationFont(str(file))
    families = QFontDatabase.applicationFontFamilies(font_id) if font_id >= 0 else []
    return families[0] if families else QApplication.font().family()


@lru_cache(maxsize=180)
def _glyph(name: str, color: str, size: int = 18) -> QPixmap:
    """Rasterize the unchanged shell glyph at 2x and tint with the active token."""
    renderer = QSvgRenderer(QByteArray((ASSETS / "icons" / f"{name}.svg").read_bytes()))
    pixmap = QPixmap(size * 2, size * 2)
    pixmap.fill(Qt.GlobalColor.transparent)
    painter = QPainter(pixmap)
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    renderer.render(painter, QRectF(0, 0, size * 2, size * 2))
    painter.setCompositionMode(QPainter.CompositionMode.CompositionMode_SourceIn)
    painter.fillRect(pixmap.rect(), QColor(color))
    painter.end()
    pixmap.setDevicePixelRatio(2)
    return pixmap


_LABEL_ICONS = {
    "open png": "open", "open image": "open", "open": "open",
    "screenshot": "screenshot", "capture": "screenshot",
    "native output": "native", "native capture": "native",
    "cancel": "close", "close": "close", "crop": "crop",
    "rectangle": "rectangle", "arrow": "arrow", "highlight": "highlight",
    "redact": "redact", "brush": "brush", "freehand": "brush",
    "draw": "brush", "text": "text", "step": "step", "blur": "blur",
    "line": "line", "ellipse": "ellipse", "spotlight": "spotlight",
    "undo": "undo", "redo": "redo", "ocr": "ocr", "scan qr": "qr",
    "qr": "qr", "pin": "pin", "copy image": "copy", "copy text": "copy",
    "save png": "save", "save": "save",
}


def icon_name(button: QPushButton) -> str | None:
    label = button.text().replace("&", "").strip().rstrip("…").rstrip(".").casefold()
    return _LABEL_ICONS.get(label)


def button_icon(name: str, tokens: Tokens, primary: bool = False) -> QIcon:
    icon = QIcon()
    normal = tokens.on_accent if primary else tokens.text
    for mode in (QIcon.Mode.Normal, QIcon.Mode.Active, QIcon.Mode.Selected):
        for state in (QIcon.State.Off, QIcon.State.On):
            icon.addPixmap(_glyph(name, normal), mode, state)
    for state in (QIcon.State.Off, QIcon.State.On):
        icon.addPixmap(_glyph(name, tokens.faint), QIcon.Mode.Disabled, state)
    return icon


class CaptureButton(QPushButton):
    """Paint a compact glyph without changing action text, accessible name or slots."""
    def __init__(self, text, parent=None):
        super().__init__(text, parent)
        self._compact = False

    def set_compact(self, value: bool) -> None:
        value = bool(value and not self.icon().isNull())
        if self._compact == value:
            return
        self._compact = value
        self.setProperty("compact", value)
        self.style().unpolish(self)
        self.style().polish(self)
        self.updateGeometry()
        self.update()

    def sizeHint(self):
        hint = super().sizeHint()
        return QSize(34, max(35, hint.height())) if self._compact else hint

    def minimumSizeHint(self):
        hint = super().minimumSizeHint()
        return QSize(34, max(35, hint.height())) if self._compact else hint

    def paintEvent(self, event):
        if not self._compact:
            return super().paintEvent(event)
        option = QStyleOptionButton()
        self.initStyleOption(option)
        # Keep QPushButton.text(), accessibility, mnemonics and tooltips intact.
        option.text = ""
        painter = QStylePainter(self)
        painter.drawControl(QStyle.ControlElement.CE_PushButton, option)


def palette(tokens: Tokens) -> QPalette:
    result = QPalette()
    for role, value in {
        QPalette.ColorRole.Window: tokens.surface,
        QPalette.ColorRole.WindowText: tokens.text,
        QPalette.ColorRole.Base: tokens.raised,
        QPalette.ColorRole.AlternateBase: tokens.overlay,
        QPalette.ColorRole.Text: tokens.text,
        QPalette.ColorRole.Button: tokens.raised,
        QPalette.ColorRole.ButtonText: tokens.text,
        QPalette.ColorRole.Highlight: tokens.selected,
        QPalette.ColorRole.HighlightedText: tokens.text,
        QPalette.ColorRole.ToolTipBase: tokens.overlay,
        QPalette.ColorRole.ToolTipText: tokens.text,
        QPalette.ColorRole.PlaceholderText: tokens.muted,
    }.items():
        result.setColor(role, QColor(value))
    for role in (QPalette.ColorRole.WindowText, QPalette.ColorRole.Text, QPalette.ColorRole.ButtonText):
        result.setColor(QPalette.ColorGroup.Disabled, role, QColor(tokens.faint))
    return result


def sheet(tokens: Tokens) -> str:
    t = tokens
    family = geist_family().replace('"', '')
    mode = "dark" if t == DARK else "light"
    def chevron(direction, muted=False):
        suffix = "-muted" if muted else ""
        return (ASSETS / "icons" / f"chevron-{direction}-{mode}{suffix}.svg").as_posix()
    return f"""
    QWidget {{ color: {t.text}; font-family: "{family}"; font-size: 14px; }}
    QWidget#pentadCapture, QDialog {{ background: {t.surface}; }}
    QWidget#pentadToolbar, QWidget#pentadFooter {{ background: {t.surface}; }}
    QWidget#pentadEditRow {{ background: {t.raised}; border-radius: 8px; }}
    QLabel {{ background: transparent; }}
    QLabel#captureStatus {{ color: {t.muted}; font-size: 12px; }}
    QLabel:disabled {{ color: {t.faint}; }}
    QPushButton {{
        background: transparent; color: {t.text}; border: 0;
        border-radius: 7px; padding: 8px 11px; min-height: 18px;
        font-family: "{family}"; font-size: 14px; font-weight: 500;
    }}
    QPushButton[role="tool"] {{ padding: 8px 8px; }}
    QPushButton[compact="true"] {{ padding: 7px; min-width: 20px; }}
    QPushButton:hover {{ background: {t.hover}; }}
    QPushButton:pressed {{ background: {t.focus}; }}
    QPushButton:focus {{ background: {t.focus}; }}
    QPushButton:checked {{ background: {t.selected}; color: {t.text}; }}
    QPushButton:checked:hover, QPushButton:checked:focus {{ background: {t.selected_focus}; }}
    QPushButton[role="secondary"] {{ background: {t.raised}; }}
    QPushButton[role="secondary"]:hover {{ background: {t.hover}; }}
    QPushButton[role="secondary"]:focus, QPushButton[role="secondary"]:pressed {{ background: {t.focus}; }}
    QPushButton[role="primary"] {{ background: {t.accent}; color: {t.on_accent}; font-weight: 600; }}
    QPushButton[role="primary"]:hover {{ background: {QColor(t.accent).lighter(108).name() if t == DARK else QColor(t.accent).darker(115).name()}; }}
    QPushButton[role="primary"]:focus, QPushButton[role="primary"]:pressed {{
        background: {QColor(t.accent).lighter(118).name() if t == DARK else QColor(t.accent).darker(130).name()};
    }}
    QPushButton:disabled, QPushButton[role="primary"]:disabled, QPushButton[role="secondary"]:disabled {{
        color: {t.faint}; background: transparent;
    }}
    QPushButton[role="tool"]:checked:disabled {{ background: {t.overlay}; }}
    QComboBox, QSpinBox, QDoubleSpinBox, QLineEdit, QPlainTextEdit, QTextEdit {{
        background: {t.overlay}; color: {t.text}; border: 0;
        border-radius: 7px; padding: 7px 10px;
        selection-background-color: {t.selected_focus};
        selection-color: {t.text};
    }}
    QComboBox:focus, QSpinBox:focus, QDoubleSpinBox:focus, QLineEdit:focus {{
        background: {t.focus};
    }}
    QComboBox:disabled, QSpinBox:disabled, QLineEdit:disabled {{ color: {t.faint}; }}
    QComboBox {{ min-height: 18px; padding: 7px 9px 7px 8px; }}
    QSpinBox {{ min-height: 18px; padding: 7px 23px 7px 8px; }}
    QComboBox::drop-down {{ subcontrol-origin: border; subcontrol-position: center right;
        width: 23px; border: 0; background: transparent; }}
    QComboBox::down-arrow {{ image: url("{chevron('down')}"); width: 12px; height: 12px; }}
    QComboBox::down-arrow:disabled {{ image: url("{chevron('down', True)}"); }}
    QSpinBox::up-button, QSpinBox::down-button {{ width: 21px; border: 0;
        subcontrol-origin: border; background: transparent; }}
    QSpinBox::up-button {{ subcontrol-position: top right; border-top-right-radius: 7px; }}
    QSpinBox::down-button {{ subcontrol-position: bottom right; border-bottom-right-radius: 7px; }}
    QSpinBox::up-button:hover, QSpinBox::down-button:hover {{ background: {t.hover}; }}
    QSpinBox::up-arrow {{ image: url("{chevron('up')}"); width: 10px; height: 10px; }}
    QSpinBox::down-arrow {{ image: url("{chevron('down')}"); width: 10px; height: 10px; }}
    QSpinBox::up-arrow:disabled, QSpinBox::up-arrow:off {{ image: url("{chevron('up', True)}"); }}
    QSpinBox::down-arrow:disabled, QSpinBox::down-arrow:off {{ image: url("{chevron('down', True)}"); }}
    QComboBox QAbstractItemView {{ background: {t.overlay}; color: {t.text};
        selection-background-color: {t.selected_focus}; border: 0; padding: 4px; }}
    QMenu {{ background: {t.overlay}; border: 0; border-radius: 8px; padding: 4px; color: {t.text}; }}
    QMenu::item {{ padding: 8px 24px; border-radius: 5px; }}
    QMenu::item:selected {{ background: {t.selected_focus}; }}
    QToolTip {{ background: {t.overlay}; color: {t.text}; border: 0; padding: 6px 9px; }}
    """


class AdaptiveRow(QLayout):
    """Height-for-width toolbar preserving Qt widgets, focus order and signals.

    Stretches keep their meaning on wide windows; controls wrap, never crop on
    narrow windows. The optional grow label can wrap long error messages.
    """
    def __init__(self, parent: QWidget, *, inset: int = 0, gap: int = 4, grow: QLabel | None = None):
        super().__init__(parent)
        self._items = []
        self._grow = grow
        self.setContentsMargins(inset, inset, inset, inset)
        self.setSpacing(gap)

    def addItem(self, item):
        self._items.append(item)
        self.invalidate()

    def count(self):
        return len(self._items)

    def itemAt(self, index):
        return self._items[index] if 0 <= index < len(self._items) else None

    def takeAt(self, index):
        if not 0 <= index < len(self._items):
            return None
        item = self._items.pop(index)
        self.invalidate()
        return item

    def expandingDirections(self):
        return Qt.Orientation.Horizontal

    def hasHeightForWidth(self):
        return True

    def heightForWidth(self, width):
        return self._arrange(QRect(0, 0, width, 0), False)

    def setGeometry(self, geometry):
        super().setGeometry(geometry)
        self._arrange(geometry, True)

    def sizeHint(self):
        return self.minimumSize()

    def minimumSize(self):
        result = QSize(0, 0)
        for item in self._items:
            if item.spacerItem() is not None or item.isEmpty():
                continue
            hint = item.minimumSize()
            if item.widget() is self._grow:
                hint = QSize(72, hint.height())
            result = result.expandedTo(hint)
        m = self.contentsMargins()
        return result + QSize(m.left() + m.right(), m.top() + m.bottom())

    def _arrange(self, bounds: QRect, apply: bool) -> int:
        margins = self.contentsMargins()
        area = bounds.adjusted(margins.left(), margins.top(), -margins.right(), -margins.bottom())
        width = max(1, area.width())
        gap = self.spacing()
        rows = []
        row = []
        occupied = 0
        widgets = 0
        for item in self._items:
            if item.spacerItem() is not None:
                if widgets:
                    row.append((item, 0, True))
                continue
            if item.isEmpty():
                continue
            grow = item.widget() is self._grow
            hint = item.sizeHint()
            item_width = min(width, 96 if grow else max(item.minimumSize().width(), hint.width()))
            needed = item_width + (gap if widgets else 0)
            if widgets and occupied + needed > width:
                # Do not let a trailing stretch consume an entire new line.
                while row and row[-1][2]:
                    row.pop()
                rows.append(row)
                row, occupied, widgets = [], 0, 0
                needed = item_width
            row.append((item, item_width, False))
            occupied += needed
            widgets += 1
        if row:
            rows.append(row)
        y = area.y()
        for row in rows:
            actual = [(i, w) for i, w, stretch in row if not stretch]
            if not actual:
                continue
            left = max(0, width - sum(w for _, w in actual) - (len(actual) - 1) * gap)
            stretch_count = sum(stretch for _, _, stretch in row)
            grow_count = sum(i.widget() is self._grow for i, _ in actual)
            extra_each = left // max(1, stretch_count + grow_count)
            heights = []
            sizes = []
            for item, item_width, stretch in row:
                if stretch:
                    sizes.append((item, extra_each, 0, True))
                    continue
                actual_width = min(width, item_width + (extra_each if item.widget() is self._grow else 0))
                height = max(item.minimumSize().height(), item.sizeHint().height())
                if item.hasHeightForWidth():
                    height = max(height, item.heightForWidth(actual_width))
                heights.append(height)
                sizes.append((item, actual_width, height, False))
            height = max(heights, default=0)
            x = area.x()
            drawn = 0
            for item, item_width, item_height, stretch in sizes:
                if stretch:
                    x += item_width
                    continue
                if drawn:
                    x += gap
                if apply:
                    item.setGeometry(QRect(x, y + max(0, (height - item_height) // 2), item_width, item_height))
                x += item_width
                drawn += 1
            y += height + gap
        return max(0, y - area.y() - (gap if rows else 0)) + margins.top() + margins.bottom()


def paint_canvas_background(canvas: QWidget, painter: QPainter) -> None:
    """Draw matte and a concise empty state; the editor paints content afterwards."""
    tokens = getattr(canvas, "_pentad_tokens", system_tokens())
    painter.save()
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    painter.setPen(Qt.PenStyle.NoPen)
    painter.setBrush(QColor(tokens.matte))
    painter.drawRoundedRect(QRectF(canvas.rect()), 12, 12)
    if canvas.image.isNull():
        mid = canvas.rect().center()
        family = geist_family()
        icon = _glyph("screenshot", tokens.muted, 36)
        painter.drawPixmap(QPointF(mid.x() - 18, mid.y() - 58), icon)
        title = QFont(family)
        title.setPixelSize(22)
        title.setWeight(QFont.Weight.DemiBold)
        painter.setFont(title)
        painter.setPen(QColor(tokens.text))
        painter.drawText(QRectF(16, mid.y() - 13, max(0, canvas.width() - 32), 30),
                         Qt.AlignmentFlag.AlignCenter, "Ready to capture")
        detail = QFont(family)
        detail.setPixelSize(13)
        painter.setFont(detail)
        painter.setPen(QColor(tokens.muted))
        painter.drawText(QRectF(24, mid.y() + 22, max(0, canvas.width() - 48), 48),
                         Qt.AlignmentFlag.AlignHCenter | Qt.AlignmentFlag.AlignTop | Qt.TextFlag.TextWordWrap,
                         "Take a screenshot, or open a PNG to edit.")
    painter.restore()


class Appearance(QObject):
    def __init__(self, window):
        super().__init__(window)
        self.window = window
        self.tokens = system_tokens()
        self.editor_rows: list[QWidget] = []
        self.footer_widgets: list[QWidget] = []
        self.window.setObjectName("pentadCapture")
        self.window.setMinimumSize(360, 340)
        self.window.canvas.setAccessibleName("Screenshot canvas")
        self.window.status.setObjectName("captureStatus")
        self.window.status.setAccessibleName("Capture status")
        self.window.status.setMinimumWidth(72)
        self.window.status.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        self._adapt_rows()
        self.apply_theme()
        self.update_density()
        self.update_visibility()
        window.installEventFilter(self)
        window.canvas.installEventFilter(self)
        window.cancel_btn.installEventFilter(self)
        if os.environ.get("PENTAD_CAPTURE_THEME", "system").casefold() not in ("light", "dark"):
            hints = QApplication.instance().styleHints()
            if hasattr(hints, "colorSchemeChanged"):
                hints.colorSchemeChanged.connect(self.apply_theme)

    def _adapt_rows(self) -> None:
        layout = self.window.layout()
        layout.setContentsMargins(16, 16, 16, 12)
        layout.setSpacing(8)
        # The editor's declaration separates marks and concealment, but a single
        # flowing rail is more space-efficient and preserves a clear canvas.
        # Move the existing widgets, not their behavior, into a combined row.
        rows = []
        seen_canvas = False
        for index in range(layout.count()):
            item = layout.itemAt(index)
            if item.widget() is self.window.canvas:
                seen_canvas = True
                continue
            if isinstance(item.layout(), QHBoxLayout):
                kind = "footer" if seen_canvas else ("top" if index == 0 else "editor")
                rows.append((index, kind, item.layout()))
        tool_buttons = set(self.window.tool_group.buttons())
        editor_rows = [(i, old) for i, kind, old in rows if kind == "editor"]
        groups = []
        # Process in descending index order to avoid invalidating other indices.
        for index, kind, old in reversed(rows):
            if kind == "editor":
                continue
            container, row = self._new_row(kind)
            while old.count():
                child = old.takeAt(0)
                self._reparent(child, container)
                if kind == "footer" and child.widget() is not None and child.widget() is not self.window.status:
                    self.footer_widgets.append(child.widget())
                row.addItem(child)
            abandoned = layout.takeAt(index)
            layout.insertWidget(index, container, 0)
            del abandoned
            groups.append((kind, row))
        if editor_rows:
            container, row = self._new_row("editor")
            actions = []
            for _, old in editor_rows:
                while old.count():
                    child = old.takeAt(0)
                    widget = child.widget()
                    if child.spacerItem() is not None:
                        continue
                    self._reparent(child, container)
                    if widget in tool_buttons:
                        row.addItem(child)
                    else:
                        actions.append(child)
            self._editor_stretch = QSpacerItem(
                0, 0, QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Minimum)
            row.addItem(self._editor_stretch)
            self._edit_actions = actions
            for child in actions:
                row.addItem(child)
            for index, _ in reversed(editor_rows):
                abandoned = layout.takeAt(index)
                del abandoned
            layout.insertWidget(editor_rows[0][0], container, 0)
            self.editor_rows.append(container)
            groups.append(("editor", row))
        self._rows = dict(groups)

    def _new_row(self, kind):
        container = QWidget(self.window)
        container.setObjectName(
            {"top": "pentadToolbar", "editor": "pentadEditRow", "footer": "pentadFooter"}[kind]
        )
        container.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Preferred)
        row = AdaptiveRow(container, inset=4 if kind == "editor" else 0,
                          gap=4 if kind == "editor" else 8,
                          grow=self.window.status if kind == "footer" else None)
        return container, row

    @staticmethod
    def _reparent(child, container):
        widget = child.widget()
        if widget is not None:
            hidden = widget.isHidden()
            widget.setParent(container)
            widget.setVisible(not hidden)

    def update_density(self) -> None:
        width = self.window.width()
        compact = width < 1040
        tight = width < 510
        mode = (compact, tight)
        if getattr(self, "_density", None) == mode:
            return
        self._density = mode
        self._place_editor_actions(compact)
        layout = self.window.layout()
        layout.setContentsMargins(12 if compact else 16, 12 if compact else 16,
                                  12 if compact else 16, 10 if compact else 12)
        layout.setSpacing(6 if compact else 8)
        compact_tools = set(self.window.tool_group.buttons()) | {
            getattr(self.window, name, None) for name in ("undo_btn", "color_btn", "ocr_btn", "qr_btn", "pin_btn", "copy_btn")
        }
        tight_tools = {getattr(self.window, name, None) for name in ("save_btn", "open_btn", "native_btn", "cancel_btn")}
        for button in self.window.findChildren(CaptureButton):
            button.set_compact((compact and button in compact_tools) or (tight and button in tight_tools))
        if hasattr(self.window, "delay_box"):
            self.window.delay_box.setFixedWidth(118 if compact else 134)
        if hasattr(self.window, "size_control"):
            self.window.size_control.setFixedWidth(80 if compact else 86)
        for kind, row in self._rows.items():
            row.setSpacing(2 if compact and kind == "editor" else 4 if compact or kind == "editor" else 8)
            row.invalidate()
        layout.invalidate()
        self.window.updateGeometry()
        self.update_visibility()

    def _place_editor_actions(self, compact: bool):
        if not hasattr(self, "_edit_actions"):
            return
        target = self._rows["editor" if compact else "top"]
        source = self._rows["top" if compact else "editor"]
        focus = self.window.focusWidget()
        for item in self._edit_actions:
            index = next((i for i in range(source.count()) if source.itemAt(i) is item), None)
            if index is None:
                continue
            child = source.takeAt(index)
            self._reparent(child, target.parentWidget())
            target.addItem(child)
        # Reparenting in Qt can clear focus and alters sibling tab order. Keep the
        # active field, and set a keyboard order matching the visible rail order.
        if focus is not None and focus.isVisible():
            focus.setFocus(Qt.FocusReason.OtherFocusReason)
        ordered = []
        for kind in ("top", "editor", "footer"):
            row = self._rows[kind]
            ordered.extend(row.itemAt(i).widget() for i in range(row.count())
                           if row.itemAt(i).widget() is not None)
        ordered = [widget for widget in ordered if widget.focusPolicy() != Qt.FocusPolicy.NoFocus]
        for first, second in zip(ordered, ordered[1:]):
            QWidget.setTabOrder(first, second)

    def apply_theme(self, *_):
        self.tokens = system_tokens()
        tokens = self.tokens
        family = geist_family()
        font = QFont(family)
        font.setPixelSize(14)
        self.window.setFont(font)
        self.window.setPalette(palette(tokens))
        self.window.setStyleSheet(sheet(tokens))
        self.window.canvas._pentad_tokens = tokens
        primary_buttons = {getattr(self.window, name, None) for name in ("portal_btn", "save_btn")}
        secondary_buttons = {getattr(self.window, name, None) for name in ("open_btn", "native_btn", "copy_btn")}
        tool_buttons = set(self.window.tool_group.buttons())
        for button in self.window.findChildren(QPushButton):
            semantic = ("primary" if button in primary_buttons else "tool" if button in tool_buttons
                        else "secondary" if button in secondary_buttons else "normal")
            button.setProperty("role", semantic)
            button.setMinimumHeight(34)
            button.setIconSize(QSize(18, 18))
            if button.objectName() == "":
                button.setObjectName("capture-" + (icon_name(button) or button.text().casefold().replace(" ", "-")))
            if not button.accessibleName():
                button.setAccessibleName(button.text())
            if not button.toolTip():
                button.setToolTip(button.text())
            glyph = icon_name(button)
            if glyph:
                button.setIcon(button_icon(glyph, tokens, semantic == "primary"))
            # Dynamic selector refresh, keeping old slots/focus chain intact.
            button.style().unpolish(button)
            button.style().polish(button)
        self.window.canvas.update()
        self.window.updateGeometry()

    def update_visibility(self) -> None:
        has_image = self.window.document is not None
        self.window.cancel_btn.setVisible(self.window.job_temp is not None or self.window.process is not None)
        for row in self.editor_rows:
            row.setVisible(has_image)
        for item in getattr(self, "_edit_actions", []):
            if item.widget() is not None:
                item.widget().setVisible(has_image)
        # Native status text remains available when empty or capture failed.
        for button in self.footer_widgets:
            button.setVisible(has_image)

    def eventFilter(self, watched, event):
        if watched is self.window and event.type() == QEvent.Type.Resize:
            self.update_density()
        if watched in (self.window.canvas, self.window.cancel_btn) and event.type() == QEvent.Type.EnabledChange:
            QTimer.singleShot(0, self.update_visibility)
        return super().eventFilter(watched, event)


def setup_window(window) -> Appearance:
    """Apply the presentation after Window creates its real controls and layouts."""
    controller = Appearance(window)
    window._pentad_appearance = controller
    return controller
