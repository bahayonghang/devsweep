"""Benchmark only offline Analyze CLI paths. Never launch the auto-scanning TUI."""

from __future__ import annotations

import argparse
import ctypes as ct
from ctypes import wintypes as wt
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time
import traceback


HERE = Path(__file__).resolve()
HELPER = HERE.with_name('measure-readonly.py')
VOLUME = 'synthetic-wide-v1'


def measurement_module():
    spec = importlib.util.spec_from_file_location('measure_readonly', HELPER)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(module)
    return module


measurement = measurement_module()


def canonical(data):
    return json.dumps(data, sort_keys=True, separators=(',', ':'), ensure_ascii=False).encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def envelope(command, data):
    return {'schema_version': 1, 'command': f'analyze.{command}', 'warnings': [],
            'outcome': 'succeeded' if data is not None else 'failed', 'data': data,
            'error': None if data is not None else {'code': 'unknown_node', 'message': None}}


def entry(i):
    return f'entry-{i:05d}.bin'


def normalized(root):
    return root.as_posix().translate(str.maketrans('ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz'))


def snapshot(root, count, grown):
    def node(index, parent, name, size, children=0, descendants=0):
        return {'id': index, 'parent_id': parent, 'name': name, 'bytes': size,
                'kind': 'directory' if children else 'file', 'immediate_count': children,
                'recursive_count': descendants, 'evidence': 'complete', 'warnings': [],
                'mtime_ms': 946684800000}

    payload = count * 8 + (count // 10 * 16 if grown else 0)
    nodes = [node(0, None, 'wide', payload + 17, 2, count + 2),
             node(1, 0, 'package.json', 17), node(2, 0, 'node_modules', payload, count, count)]
    nodes.extend(node(i + 3, 2, entry(i), 24 if grown and i % 10 == 9 else 8)
                 for i in range(count))
    return envelope('scan', {'version': 1, 'completeness': 'complete', 'warnings': [],
                    'root': {'input': str(root), 'normalized': normalized(root), 'volume': VOLUME},
                    'nodes': nodes, 'accounted_owned_bytes': 0})


def inputs(directory, count, create):
    fixtures = directory / 'fixtures'
    if create:
        directory.mkdir()
        measurement.prepare(fixtures, counts=(), wide_count=count)
    manifest = measurement.fixture_manifest(fixtures)
    require(manifest == json.loads((fixtures / 'fixture-manifest.json').read_bytes()),
            'prepared fixture changed')
    files = {row['path']: row['sha256'] for row in manifest['files'] if row['path'].startswith('wide/')}
    expected = {'wide/package.json': digest(b'{"private":true}\n')}
    payload = digest(b'fixture\n')
    expected.update((f'wide/node_modules/{entry(i)}', payload) for i in range(count))
    require(files == expected, 'wide fixture content mismatch')
    hashes = {'fixture': manifest['sha256']}
    for name in ('base.json', 'grown.json'):
        path = directory / name
        data = canonical(snapshot(fixtures / 'wide', count, name == 'grown.json')) + b'\n'
        if create:
            with path.open('xb') as stream:
                stream.write(data)
        hashes[name] = measurement.sha256(path)
        require(hashes[name] == digest(data), f'{name} mismatch')
    return hashes


def scenarios(directory, count):
    base, grown = str(directory / 'base.json'), str(directory / 'grown.json')
    root = directory / 'fixtures/wide'
    files = [{'node_id': 1, 'path': str(root / 'package.json'), 'bytes': 17,
              'last_accessed_ms': None, 'evidence': 'complete'}]
    files.extend({'node_id': i + 3, 'path': str(root / 'node_modules' / entry(i)),
                  'bytes': 8, 'last_accessed_ms': None, 'evidence': 'complete'}
                 for i in range(min(999, count)))
    largest = envelope('largest', {'version': 1, 'retained_files_only': True,
        'completeness': 'complete', 'root_evidence': 'complete', 'matching_files': count + 1,
        'min_bytes': 1, 'limit': 1000, 'files': files})

    def changed(path, before, delta):
        return {'path': path, 'change': 'changed', 'before_bytes': before,
                'after_bytes': before + delta, 'delta_bytes': str(delta),
                'before_evidence': 'complete', 'after_evidence': 'complete'}

    rows = [changed('node_modules', count * 8, count // 10 * 16)]
    rows.extend(changed(f'node_modules/{entry(i)}', 8, 16) for i in range(9, count, 10))
    coverage = {'completeness': 'complete', 'root_evidence': 'complete', 'warnings': 0}
    compare = envelope('compare', {'version': 1, 'root': normalized(root), 'volume': VOLUME,
        'before': coverage, 'after': coverage, 'rows': rows, 'truncated': False})
    rank = ['largest', '--snapshot', base, '--min-bytes', '1', '--limit', '1000']
    return {
        'largest': (rank, 0, largest),
        'compare': (['compare', '--before', base, '--after', grown, '--limit', '1000'], 0, compare),
        # UnknownNode is checked before live coverage. Never request a valid list node.
        'reject': (['list', '--snapshot', base, '--node', '4294967295'], 2, envelope('list', None)),
        'retry': (rank, 0, largest),
    }


def environment(profile):
    env = {'SystemRoot': os.environ['SystemRoot']}
    for key, subdir in {'LOCALAPPDATA': 'Local', 'APPDATA': 'Roaming', 'HOME': 'Home',
                        'USERPROFILE': 'Home', 'TEMP': 'Temp', 'TMP': 'Temp', 'PATH': 'Empty',
                        'CARGO_HOME': 'Cargo', 'XDG_CACHE_HOME': 'Cache'}.items():
        path = profile / subdir
        path.mkdir(parents=True, exist_ok=True)
        env[key] = str(path)
    return env


def exit_metrics(sampler, child, row):
    # The retained Popen handle cannot alias a recycled PID, even after wait().
    stamps = [wt.FILETIME() for _ in range(4)]
    if not sampler.kernel.GetProcessTimes(child._handle, *(ct.byref(t) for t in stamps)):
        raise ct.WinError(ct.get_last_error())
    created, exited, kernel, user = [t.dwHighDateTime << 32 | t.dwLowDateTime for t in stamps]
    row.update(created_filetime=str(created), exited_filetime=str(exited), cpu_ms=(kernel + user) / 10000)
    counters = measurement.MemoryCounters(size=ct.sizeof(measurement.MemoryCounters))
    if not sampler.psapi.GetProcessMemoryInfo(child._handle, ct.byref(counters), counters.size):
        raise ct.WinError(ct.get_last_error())
    row['peak_private_bytes'] = counters.peak_pagefile
    require(exited >= created > 0 and counters.peak_pagefile > 0, 'incomplete process evidence')


def attempt(sampler, exe, directory, case, index, scenario):
    arguments, code, expected = scenario
    argv = [str(exe), 'analyze', *arguments, '--format', 'json']
    row = {'case': case, 'round': index, 'pass': False, 'argv': argv, 'timed_out': False,
           'expected_exit': code, 'expected_sha256': digest(canonical(expected))}
    try:
        directory.mkdir()
        env = environment(directory / 'profile')
        stdout, stderr = directory / 'stdout.json', directory / 'stderr.txt'
        with stdout.open('xb') as out, stderr.open('xb') as err:
            start = time.perf_counter_ns()
            child = subprocess.Popen(argv, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                stdout=out, stderr=err, creationflags=subprocess.CREATE_NO_WINDOW)
            try:
                child.wait(timeout=30)
            except subprocess.TimeoutExpired:
                row['timed_out'] = True
                child.kill()
                child.wait(timeout=5)
            row.update(elapsed_ms=(time.perf_counter_ns() - start) / 1e6,
                       pid=child.pid, exit_code=child.returncode)
        raw = stdout.read_bytes()
        row.update(stdout_bytes=len(raw), stdout_sha256=digest(raw),
                   stderr_bytes=stderr.stat().st_size, stderr_sha256=measurement.sha256(stderr))
        exit_metrics(sampler, child, row)
        require(not row['timed_out'] and child.returncode == code, 'unexpected exit')
        require(not row['stderr_bytes'] and raw.endswith(b'\n'), 'stream contract mismatch')
        row['canonical_sha256'] = digest(canonical(json.loads(raw)))
        require(row['canonical_sha256'] == row['expected_sha256'], 'output differs from oracle')
        row['pass'] = True
    except Exception:
        row['error'] = traceback.format_exc()
    return row


def summarize(rows, cases):
    summary = {}
    for case in cases:
        records = [r for r in rows if r['case'] == case and r['round'] > 0]
        valid = [r for r in records if r['pass']]
        stats = {'attempts': len(records), 'failures': len(records) - len(valid), 'n': len(valid)}
        if valid:
            for key in ('elapsed_ms', 'peak_private_bytes'):
                values = [r[key] for r in valid]
                stats[key] = {'min': min(values), 'median': statistics.median(values), 'max': max(values)}
        summary[case] = stats
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root', type=Path)
    parser.add_argument('version', choices=('before', 'final'))
    parser.add_argument('--smoke', type=int)
    args = parser.parse_args()
    root = args.root.resolve(strict=True)
    require(os.name == 'nt' and (HERE.parent.parent / 'dist').resolve() in root.parents,
            'use a Windows benchmark directory below dist')
    smoke = args.smoke is not None
    if smoke:
        require(args.smoke > 0, 'positive smoke number required')
    out = root / (f'console-smoke-{args.smoke:03d}' if smoke else f'{args.version}/console')
    out.mkdir()
    source = out / 'input' if smoke else root / 'console-input'
    count = 100 if smoke else 5000
    result = {'version': args.version, 'smoke': args.smoke, 'pass': False,
              'input': str(source), 'files': count + 1, 'bytes': count * 8 + 17}
    rows = []
    try:
        exe = (root / args.version / 'devsweep.exe').resolve(strict=True)
        hashes = inputs(source, count, create=smoke or args.version == 'before')
        method = {'inputs': hashes, 'driver': measurement.sha256(HERE),
                  'helper': measurement.sha256(HELPER), 'python': sys.version,
                  'protocol': measurement.sha256(root / 'console-protocol.md')}
        result.update(method=method, exe_sha256=measurement.sha256(exe))
        if not smoke and args.version == 'final':
            baseline = json.loads((root / 'before/console/summary.json').read_bytes())
            require(method == baseline['method'], 'benchmark method or inputs changed')
        sampler = measurement.WindowsSampler()
        cases = scenarios(source, count)
        with (out / 'samples.jsonl').open('x', encoding='utf-8') as stream:
            for index in ([1] if smoke else range(10)):
                for case, scenario in cases.items():
                    row = attempt(sampler, exe, out / f'{index:02d}-{case}', case, index, scenario)
                    rows.append(row)
                    stream.write(json.dumps(row) + '\n')
                    stream.flush()
        result['cases'] = summarize(rows, cases)
        require(hashes == inputs(source, count, create=False), 'inputs changed during run')
        require(measurement.sha256(exe) == result['exe_sha256'], 'executable changed during run')
        result['pass'] = all(row['pass'] for row in rows)
    except Exception:
        result['error'] = traceback.format_exc()
    finally:
        measurement.write_json(out / 'summary.json', result)
    print(json.dumps({'pass': result['pass'], 'summary': str(out / 'summary.json'),
                      'errors': [r['case'] for r in rows if not r['pass']]}))
    return 0 if result['pass'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
