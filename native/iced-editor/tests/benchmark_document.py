#!/usr/bin/env python3
"""Linux/headless core A/B; not time-to-first-frame, drag-to-photon or clipboard latency.

From the repository root, with Cargo on PATH and an installed Qt/Cairo Capture RC1:
  python native/iced-editor/tests/benchmark_document.py --qt-python /path/to/venv/bin/python
Use --qt-pythonpath PATH for an isolated installed native wheel. If the optional native
encoder isn't installed, select --backends rust cairo rather than labeling pure Cairo native.
Cold = first open in a *fresh process*, with the normal OS disk cache. RSS includes the
interpreter/runtime but not GUI libraries. Exact output pixels are checked outside timing.
"""
import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
MANIFEST = HERE.parent / 'Cargo.toml'
ROOT = HERE.parents[2]


def qworker(a):
    from pentad_capture.engine import native_png
    from pentad_capture.model import Document
    if a.worker == 'native' and native_png._library() is None:
        raise SystemExit('Native encoder missing. Install the native wheel or --backends rust cairo.')
    ctx = patch.object(native_png, '_library', return_value=None) if a.worker == 'cairo' else contextlib.nullcontext()
    with ctx:
        for i in range(a.samples):
            t = time.perf_counter_ns(); d = Document(a.input); op = time.perf_counter_ns() - t
            try:
                if (d.state['width'], d.state['height']) != (3840, 2160):
                    raise ValueError('benchmark input must be 3840 × 2160')
                t = time.perf_counter_ns()
                cropped = d.box('crop', (96, 54), (3744, 2106))
                redacted = d.box('redact', (384, 216), (2304, 1296))
                ed = time.perf_counter_ns() - t
                if not (cropped and redacted): raise ValueError('reference edit failed')
                t = time.perf_counter_ns(); result = d.render(); en = time.perf_counter_ns() - t
                print('PENTAD_BENCH ' + json.dumps(dict(open_ms=op/1e6, edit_ms=ed/1e6,
                      render_png_ms=en/1e6, bytes=len(result))))
                if i + 1 == a.samples:
                    a.output.write_bytes(result)
            finally:
                d.close()


def rust_test_binary():
    stream = subprocess.check_output(['cargo', 'test', '--manifest-path', str(MANIFEST), '--locked',
        '--release', '--no-default-features', '--test', 'document_bench', '--no-run', '--message-format=json'], text=True)
    exe = next(o['executable'] for o in map(json.loads, stream.splitlines())
               if o.get('target', {}).get('name') == 'document_bench' and o.get('executable'))
    return Path(exe)


def timed(cmd, env):
    # wait4 returns *this* child's high-water mark; RUSAGE_CHILDREN would report the
    # maximum of every previous child too. Don't include output hashing in worker RSS.
    with tempfile.TemporaryFile(mode='w+') as out, tempfile.TemporaryFile(mode='w+') as err:
        with subprocess.Popen(cmd, env=env, stdout=out, stderr=err, text=True) as p:
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0); err.seek(0); text = out.read()
        if p.returncode:
            raise RuntimeError(f'{cmd} failed ({p.returncode}): {err.read()}\n{text}')
        rows = [json.loads(line.split('PENTAD_BENCH ', 1)[1]) for line in text.splitlines() if 'PENTAD_BENCH ' in line]
    return rows, usage.ru_maxrss / 1024  # KiB on Linux


def image_hash(path):
    # Qt is already a dependency of the reference app. The 4K fixture is opaque;
    # compare decoded RGBA and geometry, not PNG file bytes/compression settings.
    from PySide6.QtGui import QImage
    image = QImage(str(path))
    if (image.width(), image.height()) != (3648, 2052): raise ValueError('reference output dimensions differ')
    image = image.convertToFormat(QImage.Format.Format_RGBA8888)
    return hashlib.sha256(image.constBits()).hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--input', type=Path); p.add_argument('--qt-python', default=sys.executable)
    p.add_argument('--qt-pythonpath'); p.add_argument('--backends', nargs='+', choices=['rust', 'native', 'cairo'], default=['rust','native','cairo'])
    p.add_argument('--cold', type=int, default=3); p.add_argument('--warm', type=int, default=5)
    p.add_argument('--json', type=Path, help='save raw samples and process-level RSS')
    p.add_argument('--worker', choices=['cairo','native','fixture','hash'], help=argparse.SUPPRESS)
    p.add_argument('--samples', type=int, default=1, help=argparse.SUPPRESS)
    p.add_argument('--output', type=Path, help=argparse.SUPPRESS)
    a = p.parse_args()
    if a.worker == 'fixture':
        spec = importlib.util.spec_from_file_location('fixture', ROOT / 'benchmarks/png_export.py')
        mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod); mod.fixture(a.output, 'desktop'); return
    if a.worker == 'hash': print(image_hash(a.input)); return
    if a.worker: qworker(a); return
    if not sys.platform.startswith('linux') or not (1 <= a.cold <= 100 and 1 <= a.warm <= 100):
        p.error('requires Linux; --cold and --warm must be 1..100')
    if len(set(a.backends)) != len(a.backends): p.error('duplicate backend')
    env = dict(os.environ)
    if a.qt_pythonpath: env['PYTHONPATH'] = a.qt_pythonpath
    worker = [a.qt_python, str(Path(__file__).resolve())]
    binary = rust_test_binary() if 'rust' in a.backends else None
    with tempfile.TemporaryDirectory(prefix='capture-4k-core-') as tmp:
        src = a.input.resolve() if a.input else Path(tmp) / 'desktop.png'
        if a.input is None: subprocess.run([*worker, '--worker', 'fixture', '--output', str(src)], check=True, env=env)
        result = {b:dict(cold=[],warm=[],peak_rss_mib=[]) for b in a.backends}
        hashes = set()
        for j in range(a.cold):
            # Rotate which backend gets the first slot and interleave fresh processes.
            for b in a.backends[j%len(a.backends):] + a.backends[:j%len(a.backends)]:
                # Spread warm samples across cold processes instead of timing a
                # whole backend in one block while unrelated host load may change.
                repeats = 1 + a.warm // a.cold + int(j < a.warm % a.cold)
                dest = Path(tmp) / f'{b}-{j}.png'
                e = dict(env)
                if b == 'rust':
                    e.update(PENTAD_BENCH_INPUT=str(src),PENTAD_BENCH_OUTPUT=str(dest),PENTAD_BENCH_SAMPLES=str(repeats))
                    cmd = [str(binary),'--ignored','--exact','bench_document_4k','--nocapture']
                else:
                    cmd = [*worker,'--worker',b,'--samples',str(repeats),'--input',str(src),'--output',str(dest)]
                rows,rss = timed(cmd,e)
                if len(rows) != repeats: raise RuntimeError(f'{b}: expected {repeats} samples; got {len(rows)}')
                result[b]['cold'].append(rows[0]); result[b]['warm'].extend(rows[1:]); result[b]['peak_rss_mib'].append(rss)
                hashes.add(subprocess.check_output([*worker,'--worker','hash','--input',str(dest)],env=env,text=True).strip())
        if len(hashes) != 1: raise RuntimeError('pixel mismatch; do not compare performance')
        report = dict(platform=platform.platform(),cpu_affinity=sorted(os.sched_getaffinity(0)),fixture_sha256=hashlib.sha256(src.read_bytes()).hexdigest(),
                      rgba_sha256=hashes.pop(),dimensions=[3840,2160],output=[3648,2052],raw=result)
        if a.json: a.json.write_text(json.dumps(report,indent=2)+'\n')
        print('Fixture',report['fixture_sha256'],'| all decoded RGBA outputs:',report['rgba_sha256'])
        for b,data in result.items():
            for kind in ['cold','warm']:
                med = {k:round(statistics.median(r[k] for r in data[kind]),3) for k in data[kind][0]}
                print(b,kind,'median',med,'N=',len(data[kind]))
            print(b,'peak RSS MiB per process:',data['peak_rss_mib'])


if __name__ == '__main__': main()
