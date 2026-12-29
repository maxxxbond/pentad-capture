#!/usr/bin/env python3
"""Paired fresh-process GUI benchmark: current Qt RC1 vs Rust/iced test harness.

Both render the *actual* editor offscreen on the same opaque synthetic PNG (4K or 1080p).
This is process-to-first-offscreen-RGBA, not desktop startup/drag-to-photon.
Run at rest, optionally pinned to one logical CPU. No display or clipboard.
"""
import argparse
import hashlib
import platform
import json
import os
import re
import selectors
import signal
import statistics
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def trace(command, env, deadline=45):
    start=time.monotonic_ns()
    p=subprocess.Popen(command, env=env, stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, start_new_session=True)
    buf=b''; lines=[]; ready=None
    try:
        with selectors.DefaultSelector() as sel:
            sel.register(p.stdout,selectors.EVENT_READ)
            until=time.monotonic()+deadline
            while True:
                left=until-time.monotonic()
                if left<=0:
                    raise RuntimeError(f'Benchmark timed out: {command}')
                if not sel.select(left):
                    raise RuntimeError(f'Benchmark timed out: {command}')
                data=os.read(p.stdout.fileno(),65536)
                if not data:
                    break
                buf+=data
                while b'\n' in buf:
                    line,buf=buf.split(b'\n',1)
                    line=line.decode('utf-8','replace')
                    if 'PENTAD_READY' in line and ready is None:
                        ready=(time.monotonic_ns()-start)/1e6
                    lines.append(line)
            if buf:
                lines.append(buf.decode('utf-8','replace'))
        if p.wait(timeout=3)!=0 or ready is None:
            raise RuntimeError(f'Benchmark failed: {command}\n'+ '\n'.join(lines))
        return ready,lines
    finally:
        if p.poll() is None:
            os.killpg(p.pid,signal.SIGKILL)
            p.wait()
        p.stdout.close()


def qt_result(lines):
    return next(json.loads(line) for line in reversed(lines) if line.startswith('{'))


def iced_result(lines):
    line=next(line for line in lines if 'iced4k mode=' in line)
    if 'mode=release' not in line:
        raise RuntimeError('Use the optimized iced proof binary')
    def extract(key):
        return float(re.search(fr'{key}=([0-9.]+)',line).group(1))
    mem=re.search(r'process_peak_kib=Some\((\d+)\)',line)
    dims = re.search(r'scene=(\d+)x(\d+)', line)
    if not dims:
        raise RuntimeError('Missing proof source dimensions')
    return dict(input_size=list(map(int,dims.groups())),first_frame_ms=extract('first_rgba_ms'),
                dispatch=dict(median_ms=extract('dispatch_p50_ms'),p95_ms=extract('dispatch_p95_ms')),
                dispatch_repaint=dict(median_ms=extract('move_to_rgba_p50_ms'),p95_ms=extract('move_to_rgba_p95_ms')),
                process_peak_rss_kib=int(mem.group(1)) if mem else None)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--input',required=True,type=Path)
    p.add_argument('--qt-python',required=True,type=Path)
    p.add_argument('--qt-pythonpath',required=True,type=Path)
    p.add_argument('--iced-test-bin',required=True,type=Path)
    p.add_argument('--iced-baseline-bin',type=Path,help='Optional prior Rust build for a rotated three-way run')
    p.add_argument('--cpu',type=int)
    p.add_argument('--runs',type=int,default=5)
    p.add_argument('--output',type=Path,required=True)
    a=p.parse_args()
    if a.runs<1: p.error('--runs must be positive')
    with a.input.open('rb') as f:
        header=f.read(24)
    if header[:8] != b'\x89PNG\r\n\x1a\n': p.error('PNG input required')
    source_dims=[int.from_bytes(header[16:20],'big'),int.from_bytes(header[20:24],'big')]
    if source_dims not in ([3840,2160],[1920,1080]): p.error('Use a 4K or 1080p fixture')
    if a.cpu is not None:
        os.sched_setaffinity(0,{a.cpu})
    env=os.environ.copy()
    env.update(PENTAD_BENCH_READY='1',PENTAD_CAPTURE_BENCH_SCENE=str(a.input.resolve()),
               PENTAD_CAPTURE_THEME='dark')
    for key in ('DISPLAY','WAYLAND_DISPLAY','DBUS_SESSION_BUS_ADDRESS','HYPRLAND_INSTANCE_SIGNATURE','SWAYSOCK','I3SOCK'):
        env.pop(key,None)
    qt_env=dict(env,PYTHONPATH=str(a.qt_pythonpath.resolve()))
    cmds={'qt':[str(a.qt_python.absolute()),str(HERE/'qt_headless.py'),str(a.input.resolve())],
          'iced':[str(a.iced_test_bin.resolve()),'--exact','ui::proof::headless_4k_trace','--ignored','--nocapture','--test-threads=1']}
    if a.iced_baseline_bin:
        cmds['iced_previous']=[str(a.iced_baseline_bin.resolve()),*cmds['iced'][1:]]
    raw={name:[] for name in cmds}
    order=list(cmds)
    for i in range(a.runs):
        # Rotate all contenders; do not time concurrently or give a backend all the first runs.
        for name in order[i%len(order):]+order[:i%len(order)]:
            ready,lines=trace(cmds[name],qt_env if name=='qt' else env)
            row=(qt_result if name=='qt' else iced_result)(lines)
            if name=='qt' and not row['native_png']:
                raise RuntimeError('Reference RC1 native encoder unavailable')
            row['process_to_first_frame_ms']=ready
            if row['input_size'] != source_dims:
                raise RuntimeError(f'{name} proof source size mismatch')
            raw[name].append(row)
            print(name, i+1, row, flush=True)
    summary={name:{'first_frame_ms':statistics.median(r['first_frame_ms'] for r in rows),
              'process_to_first_frame_ms':statistics.median(r['process_to_first_frame_ms'] for r in rows),
              'drag_dispatch_ms':statistics.median(r['dispatch']['median_ms'] for r in rows),
              'drag_to_rgba_ms':statistics.median(r['dispatch_repaint']['median_ms'] for r in rows),
              'drag_to_rgba_p95_ms':statistics.median(r['dispatch_repaint']['p95_ms'] for r in rows),
              'peak_rss_kib':statistics.median(r['process_peak_rss_kib'] for r in rows)}
             for name,rows in raw.items()}
    output={'mode':'headless_no_compositor','viewport':[1080,740],'source':source_dims,
            'scale':1,'moves':30,'cpu_affinity':sorted(os.sched_getaffinity(0)),
            'source_sha256':hashlib.sha256(a.input.read_bytes()).hexdigest(),
            'platform':platform.platform(),
            'executable_sha256':{k:hashlib.sha256(Path(v[0]).read_bytes()).hexdigest()
                                 for k,v in cmds.items() if k != 'qt'},
            'raw':raw,'summary':summary}
    a.output.write_text(json.dumps(output,indent=2)+'\n')
    print(json.dumps(summary,indent=2))

if __name__=='__main__':main()
