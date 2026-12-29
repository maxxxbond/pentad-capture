#!/usr/bin/env python3
"""Summarize real, independent benchmark trials. Does not measure or fabricate them."""
import argparse
import collections
import hashlib
import json
import math
import pathlib
import statistics
import sys

OUTCOMES = {'measured', 'unsupported', 'skipped', 'failed', 'unverified'}
ENV_FIELDS = ('machine_id', 'os_build', 'kernel', 'cpu', 'gpu_driver', 'compositor',
              'outputs', 'viewport', 'scale', 'package_tier', 'acquisition_tier',
              'launch_mode', 'timing_endpoint', 'fixture_sha256', 'session_type',
              'instrumentation')
METRIC_UNITS = {
    'startup_ready_ms': 'ms', 'capture_to_editor_ms': 'ms',
    'median_input_to_visible_ms': 'ms', 'p95_input_to_visible_ms': 'ms',
    'copy_to_independent_decode_ms': 'ms', 'save_to_independent_decode_ms': 'ms',
    'peak_process_tree_rss_mib': 'MiB', 'peak_process_tree_pss_mib': 'MiB',
    'idle_process_tree_pss_mib': 'MiB', 'gpu_memory_mib': 'MiB',
    'process_cpu_ms': 'ms', 'missed_frames': 'count', 'annotation_actions': 'count',
    'clipboard_failures': 'count', 'ocr_character_error_rate': 'fraction',
    'capture_edge_error_pixels': 'pixels',
}


def canonical(x):
    return json.dumps(x, sort_keys=True, ensure_ascii=False, separators=(',', ':'))


def validate(row):
    for key in ('schema_version', 'trial_id', 'scenario', 'app', 'version',
                'binary_sha256', 'backend', 'status', 'environment'):
        if key not in row:
            raise ValueError(f'missing field {key}')
    if row['schema_version'] != 1:
        raise ValueError('unsupported schema')
    if row['status'] not in OUTCOMES:
        raise ValueError('unknown outcome')
    env = row['environment']
    for key in ENV_FIELDS:
        if key not in env or env[key] is None or env[key] == '':
            raise ValueError(f'missing environment.{key}')
    for key, value in (('binary_sha256', row['binary_sha256']),
                       ('fixture_sha256', env['fixture_sha256'])):
        if not isinstance(value, str) or len(value) != 64 or not all(c in '0123456789abcdef' for c in value):
            raise ValueError(f'invalid {key}')
    if row['status'] == 'measured':
        if not row.get('proof_id') or not row.get('argv'):
            raise ValueError('measured trial must identify proof and command argv')
        if not row.get('metrics'):
            raise ValueError('measured trial has no metrics')
    else:
        if row.get('metrics'):
            raise ValueError('non-measured trials cannot contain benchmark metrics')
        if not row.get('reason'):
            raise ValueError('non-measured trial needs reason')
    for metric, value in row.get('metrics', {}).items():
        if metric not in METRIC_UNITS:
            raise ValueError(f'unrecognized metric {metric}; add documented unit before measuring')
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or value < 0:
            raise ValueError(f'invalid value for {metric}')
    return row


def p95(values):
    values = sorted(values)
    return values[math.ceil(.95 * len(values)) - 1]


def summarize(rows):
    seen = set()
    groups = collections.defaultdict(list)
    for row in rows:
        validate(row)
        if row['trial_id'] in seen:
            raise ValueError(f'duplicate trial_id {row["trial_id"]}')
        seen.add(row['trial_id'])
        env = canonical({k: row['environment'][k] for k in ENV_FIELDS})
        group_key = (row['scenario'], env, row['app'], row['version'],
                     row['binary_sha256'], row['backend'])
        groups[group_key].append(row)
    result = []
    for (scenario, env, app, version, binary, backend), group in sorted(groups.items()):
        metrics = collections.defaultdict(list)
        counts = collections.Counter(row['status'] for row in group)
        reasons = collections.Counter(row.get('reason', '') for row in group if row['status'] != 'measured')
        for row in group:
            for k, v in row.get('metrics', {}).items():
                metrics[k].append(v)
        result.append({
            'scenario': scenario, 'environment': json.loads(env),
            'app': app, 'version': version, 'binary_sha256': binary, 'backend': backend,
            'outcomes': dict(counts), 'reasons': dict(reasons),
            'metrics': {k: {'n': len(v), 'unit': METRIC_UNITS[k],
                            'median': statistics.median(v),
                            'p95_nearest_rank': p95(v),
                            'min': min(v), 'max': max(v),
                            'exploratory_n_lt_30': len(v) < 30}
                        for k, v in sorted(metrics.items())},
        })
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('jsonl', type=pathlib.Path)
    args = p.parse_args()
    try:
        raw = args.jsonl.read_bytes()
        rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
        if not rows:
            raise ValueError('empty trial file: no results')
        report = {'schema_version': 1, 'source_sha256': hashlib.sha256(raw).hexdigest(),
                  'group_policy': 'No pooling across scenario, environment strata, app version, binary, or backend. Non-measured outcomes never contribute a zero.',
                  'p95_method': 'nearest rank; independent trial-level scalars only',
                  'groups': summarize(rows)}
        print(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False))
    except (OSError, ValueError, TypeError, KeyError) as e:
        print(f'error: {e}', file=sys.stderr)
        return 2
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
