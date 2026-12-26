"""Bounded Windows release probe for saved reports with many coverage units."""
import argparse
import ctypes as ct
import hashlib
import json
import os
from pathlib import Path
import runpy
import statistics
import subprocess
import time

helpers = runpy.run_path(str(Path(__file__).with_name('measure-readonly.py')))


def report(count, invalid):
    roots = [f'C:/synthetic/root-{i:05d}' for i in range(count)]
    if invalid:
        roots[-1] = roots[0]
    coverage = [dict(id=r, path=r, scope='project', status='empty', target_count=0,
                     detail='No candidates') for r in roots]
    return dict(version=1, plan=dict(version=2, targets=[]), health=dict(
        completeness='complete', diagnostics=[], coverage=coverage,
        totals=dict(verified_bytes=0, partial_lower_bound_bytes=0, unknown_target_count=0)))


def measure(exe, doc, env, case, index):
    row = dict(case=case, index=index, warmup=index == 0)
    start = time.perf_counter_ns()
    with subprocess.Popen([exe, 'clean', 'review', '--observation', doc, '--format', 'json'],
                          cwd=doc.parent, env=env, creationflags=subprocess.CREATE_NO_WINDOW,
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
        try:
            output, err = p.communicate(timeout=15)
        except subprocess.TimeoutExpired:
            p.kill()
            output, err = p.communicate()
            row['timeout'] = True
        row.update(ms=(time.perf_counter_ns() - start) / 1e6, exit=p.returncode,
                   bytes=len(output), stderr=err.decode(errors='replace')[:512])
        counters = helpers['MemoryCounters']()
        counters.size = ct.sizeof(counters)
        if ct.windll.psapi.GetProcessMemoryInfo(ct.c_void_p(int(p._handle)), ct.byref(counters), counters.size):
            row['peak_commit'] = counters.peak_pagefile
    try:
        value = json.loads(output)
        canonical = json.dumps(value, sort_keys=True, separators=(',', ':')).encode()
        row['sha256'] = hashlib.sha256(canonical).hexdigest()
        if case.endswith('duplicate'):
            row['ok'] = (p.returncode == 6 and value['error']['code'] == 'invalid_observation'
                         and value['data'] is None)
        else:
            page = value['data']
            row['ok'] = (p.returncode == 0 and value['command'] == 'clean.review'
                         and value['outcome'] == 'succeeded' and page['rows'] == []
                         and page['report']['coverage'] == json.loads(doc.read_bytes())['health']['coverage'])
    except (KeyError, ValueError, TypeError) as error:
        row.update(ok=False, error=repr(error))
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root', type=Path)
    parser.add_argument('stage')
    args = parser.parse_args()
    root = args.root.resolve()
    out = root / args.stage / 'coverage'
    out.mkdir()
    env = helpers['isolated_environment'](out / 'profile')
    env = {k: v for k, v in env.items() if k in {'SYSTEMROOT', 'WINDIR', 'TEMP', 'TMP',
           'USERPROFILE', 'HOME', 'LOCALAPPDATA', 'APPDATA'}}
    env['PATH'] = os.path.join(env['SYSTEMROOT'], 'System32')
    exe = out.parent / 'devsweep.exe'
    print('binary', helpers['sha256'](exe))
    rows = []
    with (out / 'samples.jsonl').open('x', encoding='utf-8') as log:
        for count, invalid in [(100, False), (10000, True), (10000, False)]:
            case = f'{count}-' + ('duplicate' if invalid else 'valid')
            data = json.dumps(report(count, invalid), separators=(',', ':')).encode()
            path = out / (case + '.json')
            path.write_bytes(data)
            samples = []
            for i in range(8):
                row = measure(exe, path, env, case, i)
                row['input'] = hashlib.sha256(data).hexdigest()
                rows.append(row)
                print(json.dumps(row), file=log, flush=True)
                if i:
                    samples.append(row['ms'])
            assert path.read_bytes() == data
            print(case, statistics.median(samples), min(samples), max(samples), row)
    if args.stage != 'before':
        baseline = (root / 'before/coverage/samples.jsonl').read_text().splitlines()
        for line, row in zip(baseline, rows, strict=True):
            old = json.loads(line)
            assert all(old[k] == row[k] for k in ('case', 'input', 'exit', 'sha256'))
    assert all(r['ok'] and not r.get('timeout') for r in rows)


if __name__ == '__main__':
    main()
