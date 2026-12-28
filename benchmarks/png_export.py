#!/usr/bin/env python3
"""Opt-in A/B for an installed native wheel. No display, existing files or network required.
Use --scene desktop|mixed-alpha; --input may instead name your own local PNG.
Cold means a new process, not an emptied OS file cache. The only A/B switch is the encoder.
"""
import argparse
import contextlib
import io
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from unittest.mock import patch


def fixture(path,kind):
    import cairo
    width,height=3840,2160
    s=cairo.ImageSurface(cairo.FORMAT_ARGB32,width,height)
    c=cairo.Context(s)
    if kind == 'desktop':
        grad=cairo.LinearGradient(0,0,3200,2100)
        for p,col in [(0,(.06,.11,.17)),(.55,(.14,.08,.23)),(1,(.04,.16,.17))]:
            grad.add_color_stop_rgb(p,*col)
        c.set_source(grad); c.paint(); c.select_font_face('Sans'); c.set_font_size(30)
        for i in range(24):
            x,y=48+i%4*935,75+i//4*335
            c.set_source_rgb(.13,.20,.26); c.rectangle(x,y,888,294); c.fill()
            c.move_to(x+24,y+57); c.set_source_rgb(.9,.85,.82); c.show_text(f'Workspace {i+1}: compositor and annotations')
            for j in range(33):
                c.set_source_rgb(.12+((i*3+j)%7)/10,.16+((i+j*3)%8)/10,.20+((i*7+j)%6)/10)
                n=((i+7)*(j+3)*11)%150;c.rectangle(x+26+j*25,y+270-n,17,n);c.fill()
        s.write_to_png(str(path));s.finish()
    else:
        # Only this optional fixture needs numpy/Pillow, not Capture.
        import numpy as np
        from PIL import Image
        rng=np.random.default_rng(42); h,w=height,width
        blocks=rng.integers(10,200,(h//32+1,w//32+1,3),dtype=np.uint8).repeat(32,0).repeat(32,1)[:h,:w]
        noise=rng.integers(0,29,(h,w,3),dtype=np.uint8)
        alpha=np.full((h,w,1),255,dtype=np.uint8); alpha[:380,:800]=np.arange(800,dtype=np.uint16)[None,:,None]%256
        Image.fromarray(np.concatenate([blocks+noise,alpha],axis=2)).save(path)


def measure(f):
    t=time.perf_counter_ns(); value=f()
    return value,round((time.perf_counter_ns()-t)/1e6,2)


def worker(a):
    import cairo
    from pentad_capture.engine import native_png
    from pentad_capture.gui import Window
    from PySide6.QtWidgets import QApplication
    ctx=patch.object(native_png,'_library',return_value=None) if a.backend=='cairo' else contextlib.nullcontext()
    if a.backend=='rust' and native_png._library() is None:
        raise SystemExit('Native encoder absent; install the native wheel for this benchmark.')
    def baseline(surface):
        b=io.BytesIO();surface.write_to_png(b);return b.getvalue()
    with ctx, tempfile.TemporaryDirectory() as output:
        results=[]
        if a.pathway=='codec':
            src=cairo.ImageSurface.create_from_png(str(a.input));width,height=src.get_width(),src.get_height()
            s=cairo.ImageSurface(cairo.FORMAT_ARGB32,width,height); c=cairo.Context(s);c.set_source_surface(src);c.paint();s.flush();src.finish()
            for _ in range(a.samples):
                blob,ms=measure(lambda: native_png.try_encode(s) if a.backend=='rust' else baseline(s))
                assert blob
                results.append(dict(encode_ms=ms,bytes=len(blob)))
        else:
            app=QApplication.instance() or QApplication(['capture-benchmark'])
            w=Window()
            for _ in range(a.samples):
                ok,op=measure(lambda: w.load_path(str(a.input)));assert ok
                width,height=w.document.state['width'],w.document.state['height']
                w.switch_mode('crop')
                _,cp=measure(lambda: w.apply_box((width*.025,height*.025),(width*.975,height*.975)))
                w.switch_mode('redact')
                _,rd=measure(lambda: w.apply_box((width*.1,height*.1),(width*.6,height*.6)))
                assert len(w.document.state['annotations'])==1
                png,rt=measure(w.document.render)
                file,sv=measure(lambda:w.save_to(output));assert file
                assert file.read_bytes()==png
                results.append(dict(open_ms=op,crop_ms=cp,redact_ms=rd,render_ms=rt,save_ms=sv,bytes=len(png)))
                file.unlink()
            w.close();app.processEvents()
    print(json.dumps(results))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--scene',choices=['desktop','mixed-alpha'],default='desktop')
    p.add_argument('--pathway',choices=['codec','window'],default='codec')
    p.add_argument('--input',type=Path);p.add_argument('--cold',type=int,default=3);p.add_argument('--warm',type=int,default=5)
    p.add_argument('--backend',choices=['rust','cairo']); p.add_argument('--samples',type=int,default=1);p.add_argument('--json',type=Path)
    a=p.parse_args();os.environ.setdefault('QT_QPA_PLATFORM','offscreen')
    if a.backend:
        worker(a);return
    with tempfile.TemporaryDirectory() as tmp:
        src=a.input
        if not src:
            src=Path(tmp)/'fixture.png';fixture(src,a.scene)
        result={backend:{'cold':[],'warm':[]} for backend in ('cairo','rust')}
        for idx in range(a.cold):
            for backend in (('cairo','rust') if idx%2==0 else ('rust','cairo')):
                repeats=1+(a.warm if idx==0 else 0)
                cmd=[sys.executable,str(Path(__file__).absolute()),'--backend',backend,'--pathway',a.pathway,'--input',str(src),'--samples',str(repeats)]
                rows=json.loads(subprocess.check_output(cmd)); result[backend]['cold'].append(rows[0]);result[backend]['warm']+=rows[1:]
        if a.json: a.json.write_text(json.dumps(result,indent=2)+'\n')
        for name,cases in result.items():
            for mode,rows in cases.items():
                if not rows:continue
                summary={k:(statistics.median(v),min(v),max(v)) for k,v in ((k,[r[k] for r in rows]) for k in rows[0])}
                print(f'{name} {mode} N={len(rows)} median,min,max: {summary}',flush=True)


if __name__=='__main__': main()
