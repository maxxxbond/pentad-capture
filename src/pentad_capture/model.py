"""Private source snapshots and non-destructive document editing using Pentad's real renderer."""
from __future__ import annotations

import copy
import os
from pathlib import Path
import stat
import tempfile
from urllib.parse import urlsplit
from urllib.request import url2pathname
from .engine import pentad_screenshot as shot

MAX_BYTES = 400_000_000


def local_file(uri):
    if not isinstance(uri, str):
        raise shot.RequestError('No screenshot URI returned')
    parsed = urlsplit(uri)
    if (parsed.scheme != 'file' or parsed.netloc not in ('','localhost') or
        not parsed.path.startswith('/') or parsed.query or parsed.fragment):
        raise shot.RequestError('The screenshot portal did not return a local file')
    path = url2pathname(parsed.path)
    if '\0' in path:
        raise shot.RequestError('Invalid file URI')
    return Path(path)


def copy_png(source, dest):
    """Snapshot an explicit local regular file, without reading streams or overwriting anything."""
    source = Path(source)
    fd = os.open(source, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    target_created = False
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or not 1 <= info.st_size <= MAX_BYTES:
            raise shot.RequestError('Invalid or excessively large PNG file')
        with os.fdopen(fd, 'rb', closefd=False) as reader:
            header = reader.read(24)
            if len(header) != 24 or header[:8] != b'\x89PNG\r\n\x1a\n' or header[12:16] != b'IHDR':
                raise shot.RequestError('Only PNG screenshots are supported')
            w = int.from_bytes(header[16:20],'big')
            h = int.from_bytes(header[20:24],'big')
            if not (1 <= w <= shot.MAX_DIMENSION and 1 <= h <= shot.MAX_DIMENSION and w*h <= shot.MAX_PIXELS):
                raise shot.RequestError('Screenshot dimensions exceed limits')
            out = os.open(dest, os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
            target_created = True
            with os.fdopen(out,'wb') as writer:
                writer.write(header)
                total = len(header)
                while chunk := reader.read(1024*1024):
                    total += len(chunk)
                    if total > MAX_BYTES:
                        raise shot.RequestError('Screenshot file exceeds limits')
                    writer.write(chunk)
        surface,width,height = shot._png(Path(dest))
        surface.finish()
        return width,height
    except BaseException:
        if target_created:
            Path(dest).unlink(missing_ok=True)
        raise
    finally:
        os.close(fd)


class Document:
    def __init__(self, path):
        self._temp = tempfile.TemporaryDirectory(prefix='pentad-capture-')
        try:
            self.path = Path(self._temp.name) / 'source.png'
            w,h = copy_png(path,self.path)
            self.state = {'width':w,'height':h,'crop':{'x':0,'y':0,'width':w,'height':h},'annotations':[]}
            self.history = []
        except BaseException:
            self.close()
            raise

    def close(self):
        self._temp.cleanup()

    def change(self, value):
        # Validate before altering state. A bad edit must not change the existing preview/save.
        shot._validate_document(value,self.state['width'],self.state['height'])
        self.history.append(self.state)
        self.history = self.history[-64:]
        self.state = value

    def box(self, mode, start, end):
        x1,y1 = start
        x2,y2 = end
        l,t,r,b = min(x1,x2),min(y1,y2),max(x1,x2),max(y1,y2)
        w,h = r-l,b-t
        if (max(w,h) < 1 if mode == "arrow" else w < 1 or h < 1):
            return False
        next_state = copy.deepcopy(self.state)
        if mode == 'crop':
            next_state['crop'] = dict(x=l,y=t,width=w,height=h)
        elif mode in ('rectangle','redact','highlight'):
            next_state['annotations'].append(dict(type=mode,x=l,y=t,width=w,height=h,
                color='#111111' if mode=='redact' else '#ffdd65' if mode=='highlight' else '#e45d63',strokeWidth=4))
        elif mode == 'arrow':
            next_state['annotations'].append(dict(type='arrow',x=x1,y=y1,width=x2-x1,height=y2-y1,
                color='#e45d63',strokeWidth=4,endCap='arrow'))
        else:
            raise ValueError('Unknown editing tool')
        self.change(next_state)
        return True

    def undo(self):
        if self.history:
            self.state = self.history.pop()
            return True
        return False

    def render(self):
        source,w,h = shot._png(self.path)
        try:
            document,crop = shot._validate_document(self.state,w,h)
            return shot._render(source,document,crop,'Sans')
        finally:
            source.finish()

    def save(self, directory):
        return Path(shot._save(str(directory),self.render()))
