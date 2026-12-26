"""Compare owned Windows release CLIs on offline Clean and a projects-only control."""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import ctypes as ct
import hashlib
import importlib.util
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import threading
import time
import traceback


# Same loader as owned-console-smoke.py. Leave no imported bytecode outside dist.
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location(
    "measure_readonly", Path(__file__).with_name("measure-readonly.py"))
readonly = importlib.util.module_from_spec(spec)
spec.loader.exec_module(readonly)
write_json, sha256 = readonly.write_json, readonly.sha256

CASES = ("last", "project", "plan", "many-100")
SELECTION = range(9999, 0, -10)
DEADLINE = 90


def require(condition, message):
    if not condition:
        raise ValueError(message)


def totals(size):
    return {"verified_bytes": size, "partial_lower_bound_bytes": 0, "unknown_target_count": 0}


def target(root, index, selected=False):
    project = root / f"project-{index}"
    rule = "node.next_cache"
    return {"id": f"cache-{index}", "rule_id": rule, "scope": {"type": "project", "root": str(project)},
            "ecosystem": "node", "kind": "build_artifacts", "path": str(project / ".next/cache"),
            "estimated_bytes": 10, "size_complete": True, "last_modified": None, "risk": "low",
            "reversible": True, "selected_by_default": selected,
            "evidence": [{"type": "rule_matched", "rule_id": rule}],
            "intent": {"type": "trash_project_artifact", "rule_id": rule}}


def prepare(root):
    root.mkdir()
    report = {"version": 1, "plan": {"version": 2, "targets": [target(root, i) for i in range(10000)]},
              "health": {"completeness": "complete", "diagnostics": [], "totals": totals(100000)}}
    with (root / "scan.json").open("x", encoding="utf-8") as stream:
        json.dump({"schema_version": 1, "command": "clean.scan", "outcome": "succeeded",
                   "data": report, "warnings": [], "error": None}, stream, separators=(",", ":"))
    with (root / "bad.json").open("xb") as stream:
        stream.write(b'{"version":1,"plan":')
    # Only the many-100 subset of measure-readonly.prepare, with exclusive writes.
    for index in range(100):
        project = root / f"many-100/project-{index:05d}"
        (project / "node_modules").mkdir(parents=True)
        with (project / "package.json").open("xb") as stream:
            stream.write(b'{"private":true}\n')
        with (project / "node_modules/cache.bin").open("xb") as stream:
            stream.write(bytes([index % 251]) * 256)
    for path in root.rglob("*"):
        os.utime(path, (946684800, 946684800))


def fingerprint(root):
    for path in root.rglob("*"):
        require(not path.is_symlink() and not path.is_junction(), f"linked input {path}")
        require(path.stat().st_mtime_ns == 946684800000000000, f"modified input {path}")
    return readonly.fixture_manifest(root)


def environment(profile):
    env = {key: os.environ[key] for key in ("SystemRoot", "WINDIR")}
    for key, name in {"LOCALAPPDATA": "Local", "APPDATA": "Roaming", "HOME": "Home",
                      "USERPROFILE": "Home", "XDG_CONFIG_HOME": "Config", "TEMP": "Temp",
                      "TMP": "Temp", "PATH": "EmptyPath"}.items():
        directory = profile / name
        directory.mkdir(parents=True, exist_ok=True)
        env[key] = str(directory)
    settings = profile / "Local/DevSweep/settings"
    settings.mkdir(parents=True)
    write_json(settings / "presentation-v1.json", {"schema_version": 1, "language": "en"})
    return env


def launch(exe, folder, args, barrier=None):
    folder.mkdir()
    row = {"path": str(folder), "argv": [str(exe), *args], "deadline_s": DEADLINE}
    stdout, stderr = folder / "stdout.txt", folder / "stderr.txt"
    try:
        env = environment(folder / "profile")
        with stdout.open("xb") as out, stderr.open("xb") as err:
            if barrier is not None:
                barrier.wait(timeout=DEADLINE)
            row["start_unix_ns"] = time.time_ns()
            start = time.perf_counter_ns()
            with subprocess.Popen(row["argv"], cwd=folder, env=env, stdin=subprocess.DEVNULL,
                                  stdout=out, stderr=err, creationflags=subprocess.CREATE_NO_WINDOW) as child:
                try:
                    child.wait(timeout=DEADLINE)
                except subprocess.TimeoutExpired:
                    row["timeout"] = True
                    child.kill()
                    child.wait()
                row["wall_ms"] = (time.perf_counter_ns() - start) / 1e6
                row.update(pid=child.pid, exit_code=child.returncode)
                # Keep the original process object alive, even for sub-sampling-interval runs.
                counters = readonly.MemoryCounters(size=ct.sizeof(readonly.MemoryCounters))
                if not sampler.psapi.GetProcessMemoryInfo(int(child._handle), ct.byref(counters), counters.size):
                    raise ct.WinError(ct.get_last_error())
                row["peak_private_bytes"] = counters.peak_pagefile
                require(counters.peak_pagefile > 0, "missing peak commit")
        require(not row.get("timeout"), "deadline exceeded")
    except Exception:
        row["error"] = traceback.format_exc()
    for path in (stdout, stderr):
        if path.is_file():
            row[path.stem + "_sha256"] = sha256(path)
    write_json(folder / "process.json", row)
    return row


def arguments(case, root, output, selection=SELECTION, report="scan.json"):
    if case == "many-100":
        return readonly.workload(case, root)
    args = ["clean", "plan" if case == "plan" else "review", "--observation", str(root / report)]
    if case == "plan":
        return [*args, "--output", str(output), "--select", *(f"cache-{i}" for i in selection)]
    if case == "project":
        args += ["--project", str(root / "project-9999")]
    return [*args, "--format", "json", "--offset", "9997" if case == "last" else "0", "--limit", "1000"]


def check_plan(root, plan, selection):
    require(plan == {"version": 2, "targets": [target(root, i, True) for i in selection]},
            "plan fields, count or selection order changed")
    return plan["targets"]


def check_scan(root, data):
    health = data["health"]
    require(data["version"] == 1 and data["plan"]["version"] == 2 and not health["diagnostics"]
            and health["completeness"] == "complete" and health["totals"] == totals(25600), "scan health")
    coverage, = health["coverage"]
    require(coverage["scope"] == "project" and coverage["status"] == "complete"
            and coverage["target_count"] == 100 and Path(coverage["path"]) == root / "many-100", "coverage")
    rows = data["plan"]["targets"]
    require(len(rows) == 100, "scan count")
    for i, row in enumerate(rows):
        # The scanner's canonical Windows paths include the extended-length prefix.
        path = root / f"many-100/project-{i:05d}/node_modules"
        require(Path(row["path"].removeprefix("\\\\?\\")) == path
                and row["id"] == "node.node_modules:" + row["path"]
                and row["estimated_bytes"] == 256 and row["size_complete"]
                and not row["selected_by_default"], f"scan path, ID, order or estimate at {i}")
    return rows


def check_page(root, case, data):
    def summary(count):
        return {"count": count, "recycle": count, "command": 0, "inspect_only": 0, "totals": totals(count * 10)}
    last = case == "last"
    require(data["report"] == dict(summary(10000), completeness="complete", diagnostics=[], coverage=None)
            and data["matched"] == summary(10000 if last else 1), "review totals")
    expected = []
    for index in range(9997 if last else 9999, 10000):
        source = target(root, index)
        fields = ("id", "path", "rule_id", "scope", "risk", "estimated_bytes", "evidence")
        expected.append(dict({key: source[key] for key in fields}, action="recycle",
                             size_confidence="verified", sizing_warnings=[]))
    require(data["limit"] == 1000 and data["offset"] == (9997 if last else 0)
            and data["returned"] == len(expected) and data["rows"] == expected, "review rows or paging")
    return data["rows"]


def sample(exe, folder, case, root, reference):
    output = folder / "plan.json" if case == "plan" else folder / "stdout.txt"
    row = launch(exe, folder, arguments(case, root, output))
    try:
        require("error" not in row and row["exit_code"] == 0, "process failure")
        row["output_sha256"] = sha256(output)
        doc = json.loads(output.read_bytes())
        if case == "plan":
            rows = check_plan(root, doc, SELECTION)
        else:
            command = "clean.scan" if case == "many-100" else "clean.review"
            require(doc["schema_version"] == 1 and doc["command"] == command and doc["outcome"] == "succeeded"
                    and not doc["warnings"] and doc["error"] is None, "envelope")
            rows = check_scan(root, doc["data"]) if case == "many-100" else check_page(root, case, doc["data"])
        digest = hashlib.sha256(json.dumps(doc, sort_keys=True).encode()).hexdigest()
        row.update(count=len(rows), first=rows[0]["id"], last=rows[-1]["id"], canonical_sha256=digest)
        require(reference.setdefault(case, digest) == digest, "output differs from reference")
    except Exception:
        row["validation_error"] = traceback.format_exc()
    row["pass"] = "validation_error" not in row
    write_json(folder / "sample.json", row)
    return row


def stress(exe, folder, root, count):
    folder.mkdir()
    shared = folder / "shared.json"
    barrier = threading.Barrier(count)
    def writer(i):
        return launch(exe, folder / f"writer-{i}", arguments("plan", root, shared, [i]), barrier)
    result = {}
    start = time.perf_counter_ns()
    with ThreadPoolExecutor(max_workers=count) as pool:
        writers = list(pool.map(writer, range(count)))
    result["writers"] = writers
    try:
        winner, = [i for i, row in enumerate(writers) if row.get("exit_code") == 0]
        for i, row in enumerate(writers):
            require("error" not in row, "writer failure")
            if i != winner:
                require(row["exit_code"] == 6 and (Path(row["path"]) / "stderr.txt").read_bytes().startswith(
                    b"output_exists:"), "expected exclusive-create conflict")
        check_plan(root, json.loads(shared.read_bytes()), [winner])
        result.update(winner=winner, shared_sha256=sha256(shared))
    except Exception:
        result["race_error"] = traceback.format_exc()
    recovered = folder / "recovered.json"
    bad = launch(exe, folder / "bad", arguments("plan", root, recovered, [42], "bad.json"))
    result["bad"] = bad
    result["rejected_without_output"] = not recovered.exists()
    good = launch(exe, folder / "retry", arguments("plan", root, recovered, [42]))
    result["retry"] = good
    try:
        require("error" not in bad and bad["exit_code"] == 6 and result["rejected_without_output"]
                and (folder / "bad/stderr.txt").read_bytes().startswith(b"invalid_observation:"), "bad report")
        require("error" not in good and good["exit_code"] == 0, "recovery process")
        check_plan(root, json.loads(recovered.read_bytes()), [42])
        result["recovered_sha256"] = sha256(recovered)
    except Exception:
        result["recovery_error"] = traceback.format_exc()
    result["wall_ms"] = (time.perf_counter_ns() - start) / 1e6
    result["pass"] = "race_error" not in result and "recovery_error" not in result
    write_json(folder / "stress.json", result)
    return result


def summarize(rows):
    errors = sum(not row["pass"] for row in rows)
    stats = {"attempts": len(rows), "errors": errors, "error_rate": errors / len(rows)}
    for key in ("wall_ms", "peak_private_bytes"):
        values = [row[key] for row in rows if key in row and row[key] > 0]
        if values:
            stats[key] = {"n": len(values), "median": median(values), "min": min(values), "max": max(values)}
    return stats


def run(args, base, exe, out):
    smoke = args.smoke is not None
    baseline = None
    if not smoke and args.phase == "final":
        baseline = json.loads((base / "before/review/summary.json").read_bytes())
        require(baseline["pass"], "baseline did not pass")
    root = (out if smoke else base) / "review-input"
    if baseline is None:
        prepare(root)
    inputs = fingerprint(root)
    write_json(out / "inputs.json", inputs)
    method = {"input_sha256": inputs["sha256"], "script_sha256": sha256(Path(__file__)),
              "readonly_sha256": sha256(Path(readonly.__file__)), "python": sys.version,
              "windows": str(sys.getwindowsversion()), "rounds": 1 if smoke else 9}
    result = {"method": method, "exe_sha256": sha256(exe), "phase": "smoke" if smoke else args.phase,
              "start_unix_ns": time.time_ns()}
    write_json(out / "launch.json", result)
    if baseline:
        require(method == baseline["method"], "inputs, interpreter, OS or measurement method changed")
    reference = baseline["canonical_sha256"] if baseline else {}
    samples = {case: [] for case in CASES}
    for index in range(0 if smoke else -1, method["rounds"]):
        for case in CASES:
            name = "warmup" if index < 0 else f"run-{index+1:02}"
            samples[case].append(sample(exe, out / f"{name}-{case}", case, root, reference))
    checks = [stress(exe, out / f"stress-{i+1}", root, 2 if smoke else 4) for i in range(1 if smoke else 3)]
    stats = {key: summarize(rows if smoke else rows[1:]) for key, rows in samples.items()}
    result.update(samples=samples, stats=stats, stress=checks, canonical_sha256=reference,
                  inputs_unchanged=fingerprint(root) == inputs, binary_unchanged=sha256(exe) == result["exe_sha256"],
                  end_unix_ns=time.time_ns())
    result["pass"] = (all(row["pass"] for rows in samples.values() for row in rows)
                      and all(check["pass"] for check in checks) and result["inputs_unchanged"] and result["binary_unchanged"])
    write_json(out / "summary.json", result)
    print(json.dumps({"pass": result["pass"], "stats": stats, "stress": [row["pass"] for row in checks]}))
    return 0 if result["pass"] else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("phase", choices=("before", "final"))
    parser.add_argument("--smoke", type=int, metavar="N")
    args = parser.parse_args()
    base = args.root.resolve(strict=True)
    require(base.is_relative_to(Path(__file__).resolve().parents[1] / "dist"), "use a benchmark folder under dist")
    exe = base / args.phase / "devsweep.exe"
    require(exe.is_file() and exe.resolve() == exe, "missing or redirected release CLI")
    out = base / args.phase / "review" if args.smoke is None else base / f"review-smoke-{args.smoke:03}"
    out.mkdir()
    try:
        sampler = readonly.WindowsSampler()
        sys.exit(run(args, base, exe, out))
    except Exception:
        write_json(out / "failure.json", {"error": traceback.format_exc()})
        raise
