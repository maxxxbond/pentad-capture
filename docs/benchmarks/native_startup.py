#!/usr/bin/env python3
"""Measure fresh-process-to-mapped-editor window on Hyprland (Linux).

Read-only compositor queries, explicit test-image path, no capture or clipboard.
Only a new process group launched by this run is signalled at cleanup. Do not
run with an existing singleton instance of a contender. Mapped is *not* photons.
"""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import time
from pathlib import Path


CLK = os.sysconf('SC_CLK_TCK')
PAGE_KIB = os.sysconf('SC_PAGE_SIZE') // 1024


def proc_group(group, proc=Path('/proc')):
    rows = {}
    for path in proc.iterdir():
        if not path.name.isdigit():
            continue
        try:
            # /proc/PID/stat has a parenthesized comm which may contain spaces/parens.
            fields = (path/'stat').read_text().rsplit(')', 1)[1].split()
            if int(fields[2]) != group or int(fields[3]) != group:  # pgrp AND session
                continue
            rows[int(path.name)] = {'rss_kib': int(fields[21])*PAGE_KIB,
                                    'cpu_ticks': int(fields[11])+int(fields[12]),
                                    'start_ticks': int(fields[19])}
        except (OSError, ValueError, IndexError):
            continue
    return rows


def query_hyprland():
    p = subprocess.run(['hyprctl', '-j', 'clients'], check=True,
                       capture_output=True, timeout=1.5)
    rows = json.loads(p.stdout)
    if not isinstance(rows, list):
        raise ValueError('unexpected hyprctl clients data')
    return rows


def mapped_window(rows, pids, seen, class_pattern):
    for r in rows:
        if (r.get('mapped') is True and not r.get('hidden', False)
                and r.get('address') and r.get('address') not in seen
                and r.get('pid') in pids and class_pattern.fullmatch(r.get('class', ''))):
            return True
    return False


def sample_memory(rows):
    rss = sum(v['rss_kib'] for v in rows.values())
    pss = []
    for pid in rows:
        try:
            m = re.search(r'^Pss:\s+(\d+) kB$', Path(f'/proc/{pid}/smaps_rollup').read_text(), re.M)
            if m:
                pss.append(int(m.group(1)))
        except OSError:
            pass
    return {'rss_kib': rss, 'pss_kib': sum(pss) if len(pss) == len(rows) else None}


def terminate_group(p):
    # The group was created by our own setsid; never use app-name based kills.
    if proc_group(p.pid):
        try:
            os.killpg(p.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        until = time.monotonic() + 2
        while time.monotonic() < until and proc_group(p.pid):
            p.poll()
            time.sleep(.025)
        if proc_group(p.pid):
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
    try:
        p.wait(timeout=2)
    except subprocess.TimeoutExpired:
        raise RuntimeError('test process did not exit; abort instead of continuing')


def run_one(spec, image, poll_s, timeout_s, settle_s, query=query_hyprland):
    pattern = re.compile(spec['window_class'])
    rows = query()
    if any(r.get('mapped') and pattern.fullmatch(r.get('class', '')) for r in rows):
        return {'status': 'blocked_existing_window'}
    seen = {r.get('address') for r in rows}
    argv = [v.replace('{input}', str(image)) for v in spec['argv']]
    if not any('{input}' in v for v in spec['argv']):
        raise ValueError('argv must explicitly include {input}; no implicit live capture')
    exe = shutil.which(argv[0])
    if not exe:
        return {'status': 'executable_missing'}
    argv[0] = exe
    t0 = time.monotonic_ns()
    p = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                         stderr=subprocess.DEVNULL, start_new_session=True)
    ready = None
    mem = []
    try:
        start_deadline = t0/1e9 + timeout_s
        while time.monotonic() < (ready/1e9 + settle_s if ready else start_deadline):
            before = time.monotonic_ns()
            processes = proc_group(p.pid)
            if not processes:
                return {'status': 'process_exited_or_detached', 'exit_code': p.poll()}
            # Query timing records the observation window; polling adds uncertainty.
            q0 = time.monotonic_ns()
            clients = query()
            q1 = time.monotonic_ns()
            if ready is None and mapped_window(clients, processes, seen, pattern):
                ready = q1
                query_ms = (q1-q0)/1e6
            m = sample_memory(processes)
            mem.append({'elapsed_ms': (q1-t0)/1e6, 'mapped': ready is not None, **m})
            time.sleep(max(0, poll_s-(time.monotonic_ns()-before)/1e9))
        if ready is None:
            return {'status': 'timeout_no_matching_new_window', 'samples': mem}
        steady = [m for m in mem if m['mapped'] and m['elapsed_ms'] >= (ready-t0)/1e6 + settle_s*500]
        if not steady:
            steady = [m for m in mem if m['mapped']]
        pss = [r['pss_kib'] for r in steady if r['pss_kib'] is not None]
        return {'status':'ok','process_to_observed_mapped_ms': (ready-t0)/1e6,
                'matching_query_ms': query_ms, 'peak_sampled_group_rss_kib': max(r['rss_kib'] for r in mem),
                'settled_group_rss_kib': statistics.median(r['rss_kib'] for r in steady),
                'settled_group_pss_kib': statistics.median(pss) if len(pss)==len(steady) else None,
                'samples': mem}
    finally:
        terminate_group(p)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--manifest',type=Path,required=True)
    parser.add_argument('--input',type=Path,required=True)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--runs',type=int,default=10)
    parser.add_argument('--poll-ms',type=float,default=25)
    parser.add_argument('--timeout-s',type=float,default=15)
    parser.add_argument('--settle-s',type=float,default=1.5)
    parser.add_argument('--run',action='store_true',help='Explicitly launch each manifest application with the chosen PNG')
    args=parser.parse_args()
    if not args.run:
        parser.error('Pass --run only after reviewing the commands and closing existing contender windows.')
    if not os.environ.get('HYPRLAND_INSTANCE_SIGNATURE') or not shutil.which('hyprctl'):
        parser.error('Requires a live Hyprland session. No offscreen fallback; no native numbers will be fabricated.')
    if args.runs<1 or args.poll_ms<10 or args.timeout_s<=0 or args.settle_s<0.5:
        parser.error('Positive runs/timeout, poll >= 10 ms and settle >= 0.5 sec required.')
    if args.input.is_symlink() or not args.input.is_file() or args.output.exists():
        parser.error('Use a regular test PNG file and a new output file.')
    image=args.input.resolve()
    if image.stat().st_size>64*1024*1024:
        parser.error('Use a bounded synthetic PNG fixture.')
    blob=image.read_bytes()
    if blob[:8]!=b'\x89PNG\r\n\x1a\n':
        parser.error('Input is not PNG')
    spec=json.loads(args.manifest.read_text())
    apps=spec['apps']
    if not apps or len({a['name'] for a in apps})!=len(apps):
        parser.error('Unique, nonempty contender list required')
    for a in apps:
        if not isinstance(a.get('argv'),list) or not a['argv'] or not all(isinstance(v,str) for v in a['argv']):
            parser.error('Manifest argv must be a nonempty string list')
        re.compile(a['window_class'])
    raw={a['name']:[] for a in apps}
    for i in range(args.runs):
        for a in apps[i%len(apps):]+apps[:i%len(apps)]:
            row=run_one(a,image,args.poll_ms/1000,args.timeout_s,args.settle_s)
            raw[a['name']].append(row)
            print(a['name'],i+1,row['status'],row.get('process_to_observed_mapped_ms'),flush=True)
            time.sleep(.25)
    summary={}
    for name,rows in raw.items():
        good=[r for r in rows if r['status']=='ok']
        summary[name]={'completed':len(good),'attempted':len(rows)}
        for key in ('process_to_observed_mapped_ms','peak_sampled_group_rss_kib','settled_group_rss_kib','settled_group_pss_kib'):
            vals=[r[key] for r in good if r[key] is not None]
            summary[name][key+'_median']=statistics.median(vals) if vals else None
    # No window titles, full paths, usernames, screen contents or clipboard data in the result.
    doc={'mode':'native_hyprland_observed_mapped_not_presented','fixture_sha256':hashlib.sha256(blob).hexdigest(),
         'fixture_dimensions':[int.from_bytes(blob[16:20],'big'),int.from_bytes(blob[20:24],'big')],
         'platform':platform.platform(),'affinity':sorted(os.sched_getaffinity(0)),
         'poll_ms':args.poll_ms,'settle_s':args.settle_s,'runs':args.runs,
         'contenders':[{'name':a['name'],'version':a.get('version','unverified'),'executable':Path(a['argv'][0]).name} for a in apps],
         'summary':summary,'raw':raw}
    with args.output.open('x') as out:
        json.dump(doc,out,indent=2);out.write('\n')

if __name__=='__main__': main()
