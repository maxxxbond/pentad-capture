#!/usr/bin/env python3
"""Compare instrumented old/new CPU proof binaries; no display server needed.

Build each from its documented commit with --features proof --release and
CARGO_PROFILE_RELEASE_LTO=false; run on the same host and pinned logical CPU.
The profiler times the widget queue, fresh paint and retained damage simulation
separately. Its RGBA conversion is an explicit standalone micro-stage, not a
physical display readback. The old/new executable hashes are recorded.
"""
import argparse
import hashlib
import json
import os
import platform
import re
import statistics
import subprocess
from pathlib import Path


METRICS = ['dispatch', 'queue', 'alloc', 'full_paint', 'rgba', 'diff', 'retained_paint', 'dirty_pct']


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def invoke(binary, fixture, scale, layered, cpu):
    env = dict(os.environ, PENTAD_CAPTURE_BENCH_SCENE=str(fixture), PENTAD_CAPTURE_CPU_SCALE=str(scale))
    env.pop('PENTAD_CAPTURE_CPU_LAYERED', None)
    if layered:
        env['PENTAD_CAPTURE_CPU_LAYERED'] = '1'
    command = ['taskset', '-c', str(cpu), str(binary), '--ignored', 'cpu_pipeline_4k', '--nocapture', '--test-threads=1']
    r = subprocess.run(command, env=env, encoding='utf-8', stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True, timeout=180)
    match = re.search(r'cpu_pipeline scale=([^ ]+) layered=(true|false) layers=(\d+) mismatch_pixel_total=(\d+) metrics=\[[^]]+\] p50=(\[[^]]+\]) p95=(\[[^]]+\]) raw=(\[\[.*\]\])', r.stdout)
    if not match:
        raise ValueError(f'No profiler output: {r.stdout}')
    dpi, is_layered, count, mismatches, p50, p95, raw = match.groups()
    assert float(dpi) == scale and (is_layered == 'true') == layered
    data = json.loads(raw)
    assert len(data) == 30 and all(len(row) == len(METRICS) for row in data)
    return dict(render_layers=int(count), mismatch_pixel_total=int(mismatches), p50=json.loads(p50), p95=json.loads(p95), raw=data)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--old', type=Path, required=True)
    p.add_argument('--new', type=Path, required=True)
    p.add_argument('--input', type=Path, required=True)
    p.add_argument('--cpu', type=int, required=True)
    p.add_argument('--runs', type=int, default=3)
    p.add_argument('--scales', type=float, nargs='+', default=[1.,1.25,1.5,2.])
    p.add_argument('--output', type=Path, required=True)
    args = p.parse_args()
    if args.runs < 1:
        p.error('At least one run required')
    fixture = args.input.resolve()
    bins = {key: value.resolve() for key,value in [('old', args.old),('new', args.new)]}
    cpu = Path('/proc/cpuinfo').read_text() if Path('/proc/cpuinfo').is_file() else ''
    model = re.search(r'^model name\s*:\s*(.+)$', cpu, re.M)
    result = dict(
        protocol='same synthetic 4K source, 1080x740 logical view; crop drag or rectangle drag over 11 committed layers; 30 moves per fresh process; retained single-buffer damage emulation, interleaved full paint for pixel equality; no compositor or presentation',
        metrics=METRICS, units='milliseconds except dirty_pct (sum of damage areas divided by full logical viewport area; can exceed 100% due overlapping damage)',
        summary_definition='median of per-process medians and median of per-process nearest-rank p95 values',
        platform=platform.platform(), cpu_model=model.group(1) if model else 'unknown', cpu_affinity=[args.cpu],
        input_sha256=sha256(fixture), executable_sha256={k:sha256(v) for k,v in bins.items()},
        fresh_processes_per_condition=args.runs, scenarios={})
    for scale in args.scales:
        for layered in (False,True):
            name=f'{scale:g}x-{ "layered" if layered else "crop" }'
            raw={k:[] for k in bins}
            for run in range(args.runs):
                order = list(bins) if run % 2 == 0 else list(reversed(bins))
                for key in order:
                    r = invoke(bins[key], fixture, scale, layered, args.cpu)
                    raw[key].append(r)
                    if key == 'new' and r['mismatch_pixel_total']:
                        raise RuntimeError(f'{name}: new retained frame differs from full raster: {r["mismatch_pixel_total"]} pixels')
                print(f'{name} paired run {run+1}/{args.runs}', flush=True)
            result['scenarios'][name] = dict(raw=raw, summary={k:{
                'p50':{m:statistics.median(i['p50'][n] for i in rows) for n,m in enumerate(METRICS)},
                'p95':{m:statistics.median(i['p95'][n] for i in rows) for n,m in enumerate(METRICS)},
                'mismatch_pixel_total':[i['mismatch_pixel_total'] for i in rows],
            } for k,rows in raw.items()})
            args.output.write_text(json.dumps(result, indent=2)+'\n')


if __name__ == '__main__':
    main()
