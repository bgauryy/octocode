#!/usr/bin/env python3
"""Native user-event flows and real frame measurements (requires --features scripted).

Every scenario gets a private home/workspace. Failure, missing evidence, hidden windows,
and timeouts fail the run. Wall time includes smoke pacing; only application timing lines
are latency measurements. No provider credentials or user's workspace files are used.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time


def scenarios():
    edit = "select-text:0:0;;text:café 🐙;;key:cmd+S"
    return {
        "type-save": (edit, "café 🐙original\n", ["dirty=0"], None),
        "undo-redo-save": (
            "select-text:0:0;;text:added;;key:cmd+Z;;key:cmd+shift+Z;;key:cmd+S",
            "addedoriginal\n", ["dirty=0"], None),
        "cancel-close": (
            "select-text:0:0;;text:unsaved;;key:cmd+W;;click:Cancel",
            "original\n", ["dirty=1", "question=none", "tabs=1"], None),
        "discard-close": (
            "select-text:0:0;;text:unsaved;;key:cmd+W;;click:Don't save",
            "original\n", ["dirty=0", "question=none", "tabs=0"], None),
        "settings-open-close": ("key:cmd+,;;key:cmd+W", "original\n", ["tabs=1"], None),
        "menu-dismiss": ("menu:editor;;key:Escape", "original\n", ["menu=false"], None),
        "scroll-editor": ("scroll:700,300,40", None, [], "scroll:"),
        "typing-under-load": ("typing-load:50", None, [], "typing-under-load keystrokes=50"),
    }


def run(binary, directory, name, spec, timeout):
    directory.mkdir(parents=True)
    home, workspace = directory / "home", directory / "workspace"
    home.mkdir()
    workspace.mkdir()
    (home / "config.toml").write_text("autosave_ms = 0\n", encoding="utf-8")
    source = workspace / "notes.txt"
    source.write_text("original\n" if spec[1] is not None else
                      "".join(f"line {i}: compute_step searchable content\n" for i in range(4000)), encoding="utf-8")
    workspace_file = directory / "test.code-workspace"
    workspace_file.write_text(json.dumps({"folders": [{"path": "workspace"}]}))
    picture = directory / "window.png"
    log_path = directory / "process.log"
    env = {k: v for k, v in os.environ.items() if not k.startswith("TINYEDITOR_")}
    env.update(TINYEDITOR_HOME=str(home), TINYEDITOR_SMOKE=str(picture),
               TINYEDITOR_SMOKE_FILE="notes.txt", TINYEDITOR_SMOKE_ACTION=spec[0],
               TINYEDITOR_TIMING="1", TINYEDITOR_SMOKE_FOCUS="1")
    started = time.monotonic()
    error = None
    with log_path.open("w") as log:
        process = subprocess.Popen([str(binary), "--trust", str(workspace_file)], env=env,
                                   stdout=log, stderr=log, stdin=subprocess.DEVNULL)
        try:
            process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            error = f"deadline exceeded ({timeout}s)"
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    elapsed = time.monotonic() - started
    text = log_path.read_text(encoding="utf-8", errors="replace")
    states = re.findall(r"tinyeditor: smoke: after .*", text)
    final = states[-1] if states else ""
    problems = [error] if error else []
    if process.returncode != 0:
        problems.append(f"process exit {process.returncode}")
    if not picture.is_file() or picture.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n":
        problems.append("no rendered PNG screenshot")
    if not final:
        problems.append("no final application state")
    for expected in spec[2]:
        if not re.search(r"(?:^|\s)" + re.escape(expected) + r"(?=\s|$)", final):
            problems.append(f"final state missing {expected}")
    if spec[1] is not None and source.read_text(encoding="utf-8") != spec[1]:
        problems.append("saved file differs from expected user edits")
    if spec[3] and spec[3] not in text:
        problems.append(f"missing measured execution: {spec[3]}")
    intermediate = {
        "settings-open-close": ("key:cmd+W", "tabs=2"),
        "menu-dismiss": ("key:Escape", "menu=true"),
    }.get(name)
    if intermediate:
        action, expected = intermediate
        before = next((line for line in text.splitlines()
                       if f"smoke: before {action}:" in line), "")
        if not re.search(r"(?:^|\s)" + re.escape(expected) + r"(?=\s|$)", before):
            problems.append(f"{action} was not preceded by {expected}")
    if name == "typing-under-load":
        for field in ["search_runs", "search_matches", "terminal_chunks"]:
            measured = re.search(rf"{field}=(\d+)", text)
            if not measured or int(measured[1]) == 0:
                problems.append(f"no observed {field} workload")
    if re.search(r"got no frames|scripted.*failed|panicked at", text):
        problems.append("runtime failure in log")
    measurements = [line for line in text.splitlines() if
                    re.search(r"first frame after|scroll: .*frames in|typing-under-load keystrokes=", line)]
    return dict(scenario=name, passed=not problems, problems=problems,
                wall_seconds_including_harness=round(elapsed, 3),
                measurements=measurements, final_state=final, artifacts=str(directory))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--only", help="comma separated scenario names")
    parser.add_argument("--runs", type=int, default=1)
    parser.add_argument("--timeout", type=float, default=60)
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parents[2] /
                        ".octocode/tmp/tiny-behavior/native")
    args = parser.parse_args()
    if args.runs < 1 or args.timeout <= 0:
        parser.error("runs and timeout must be positive")
    selected = args.only.split(",") if args.only else list(scenarios())
    if set(selected) - scenarios().keys():
        parser.error("unknown scenarios: " + str(set(selected) - scenarios().keys()))
    binary = args.binary.resolve(strict=True)
    output = args.output.resolve() / str(time.time_ns())
    output.mkdir(parents=True)
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    results = []
    for repetition in range(args.runs):
        for name in selected:
            result = run(binary, output / f"{repetition + 1}-{name}", name,
                         scenarios()[name], args.timeout)
            results.append(result)
            print(f"{'PASS' if result['passed'] else 'FAIL'} {name}: {result['problems']}", flush=True)
    report = dict(binary=str(binary), sha256=digest,
                  binary_unchanged=digest == hashlib.sha256(binary.read_bytes()).hexdigest(),
                  load_average=os.getloadavg(), results=results)
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Evidence: {output / 'report.json'}")
    return int(not report["binary_unchanged"] or any(not result["passed"] for result in results))


if __name__ == "__main__":
    raise SystemExit(main())
