#!/usr/bin/env python3
"""Native user-event flows and real frame measurements (requires --features scripted).

Every scenario gets a private home/workspace. Failure, missing evidence, hidden windows,
and timeouts fail the run. Wall time includes smoke pacing; only application timing lines
are latency measurements. No provider credentials or user's workspace files are used.
"""
import argparse
import ast
import hashlib
import json
import math
import os
from pathlib import Path
import re
import signal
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
        "window-close-reopen": (
            "select-text:0:0;;text:unsaved;;close-window;;click:Keep for later",
            "original\n", ["dirty=1"], None),
        "workspace-close-cancel": (
            "select-text:0:0;;text:unsaved;;close-folder:;;click:Cancel",
            "original\n", ["dirty=1", "tabs=1"], None),
        "workspace-close-reopen": (
            "select-text:0:0;;text:unsaved;;close-folder:;;click:Close and resume later;;switch-workspace:{workspace}",
            "original\n", ["dirty=1", "tabs=1"], None),
        "workspace-keep-running": (
            "select-text:0:0;;text:unsaved;;close-folder:;;click:Keep running",
            "original\n", ["dirty=0"], None),
        "settings-open-close": ("key:cmd+,;;key:cmd+W", "original\n", ["tabs=1"], None),
        "menu-dismiss": ("menu:editor;;key:Escape", "original\n", ["menu=false"], None),
        "scroll-editor": ("scroll:700,300,40", None, [], "scroll:"),
        "resource-cycles": ("resource-cycles:6", None, ["tabs=0"], "resource-cycle cycle=6/6"),
        "workspace-retention": (
            ";;".join(["select-text:0:0;;text:x;;close-folder:;;click:Close and resume later;;switch-workspace:{workspace}"] * 12),
            "original\n", ["dirty=1", "tabs=1", "warm=0"], None),
        "typing-under-load": ("typing-load:50", None, [], "typing-under-load keystrokes=50"),
    }


def run(binary, directory, name, spec, timeout, isolated=False, workspaces=1, reopen=False, leak_check=False):
    directory.mkdir(parents=True, exist_ok=reopen)
    home, workspace = directory / "home", directory / "workspace"
    home.mkdir(exist_ok=reopen)
    workspace.mkdir(exist_ok=reopen)
    (workspace / ".ignore").write_text("!*\n", encoding="utf-8")
    (home / "config.toml").write_text("autosave_ms = 0\n", encoding="utf-8")
    source = workspace / "notes.txt"
    if not reopen:
        source.write_text("original\n" if spec[1] is not None else
                          "".join(f"line {i}: compute_step searchable content\n" for i in range(4000)), encoding="utf-8")
    workspace_file = directory / "test.code-workspace"
    workspace_file.write_text(json.dumps({"folders": [{"path": "workspace"}]}))
    setup = []
    for index in range(1, workspaces):
        extra = workspace / f"workspace-{index}"
        extra.mkdir()
        target = directory / f"extra-{index}.code-workspace"
        target.write_text(json.dumps({"folders": [{"path": str(extra.relative_to(directory))}]}))
        setup.extend([f"switch-workspace:{target}", "new-terminal:",
                      "type:i=0; while [ $i -lt 20000 ]; do printf 'background-output-%s\\n' $i; i=$((i+1)); done\\n"])
    if setup:
        setup.append(f"switch-workspace:{workspace_file}")
    action = ";;".join(setup + [spec[0].replace("{workspace}", str(workspace_file))])
    picture = directory / ("reopened.png" if reopen else "window.png")
    log_path = directory / ("reopened.log" if reopen else "process.log")
    env = {k: v for k, v in os.environ.items() if not k.startswith("TINYEDITOR_")}
    env.update(TINYEDITOR_HOME=str(home), TINYEDITOR_SMOKE=str(picture),
               TINYEDITOR_SMOKE_DAEMON="1", TINYEDITOR_SMOKE_TIMEOUT_SECS=str(math.ceil(timeout)),
               TINYEDITOR_SMOKE_FILE="notes.txt", TINYEDITOR_SMOKE_ACTION=action,
               TINYEDITOR_TIMING="1", GIT_CEILING_DIRECTORIES=str(directory))
    if isolated:
        env["TINYEDITOR_BUDGET_INPUT"] = "isolated"
    else:
        env["TINYEDITOR_SMOKE_FOCUS"] = "1"
    started = time.monotonic()
    error = None
    peak_rss_kib = 0
    rss_samples = []
    with log_path.open("w") as log:
        command = [str(binary), "--trust", str(workspace_file)]
        if leak_check:
            command = ["/usr/bin/leaks", "--atExit", "--", *command]
        process = subprocess.Popen(command, env=env,
                                   stdout=log, stderr=log, stdin=subprocess.DEVNULL)
        daemon_pids = set()
        app_pid = process.pid
        try:
            deadline = time.monotonic() + timeout
            while process.poll() is None:
                if time.monotonic() >= deadline:
                    raise subprocess.TimeoutExpired(process.args, timeout)
                rss = subprocess.run(["ps", "-p", str(app_pid), "-o", "rss="], capture_output=True, text=True).stdout.strip()
                if rss.isdigit():
                    peak_rss_kib = max(peak_rss_kib, int(rss))
                    rss_samples.append([round(time.monotonic() - started, 2), int(rss)])
                rows = subprocess.run(["ps", "-axo", "pid=,ppid=,command="], capture_output=True,
                                      text=True, check=True).stdout.splitlines()
                for row in rows:
                    fields = row.strip().split(None, 2)
                    if leak_check and len(fields) == 3 and int(fields[1]) == process.pid and fields[2].startswith(f"{binary} --trust "):
                        app_pid = int(fields[0])
                    if len(fields) == 3 and int(fields[1]) == app_pid and fields[2] == f"{binary} --pty-daemon":
                        daemon_pids.add(int(fields[0]))
                time.sleep(0.2)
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
            if leak_check and app_pid != process.pid:
                command = subprocess.run(["ps", "-p", str(app_pid), "-o", "command="], capture_output=True, text=True).stdout.strip()
                if command.startswith(f"{binary} --trust "):
                    try:
                        os.kill(app_pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
            for pid in daemon_pids:
                command = subprocess.run(["ps", "-p", str(pid), "-o", "command="],
                                         capture_output=True, text=True).stdout.strip()
                if command == f"{binary} --pty-daemon":
                    try:
                        os.killpg(pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
    elapsed = time.monotonic() - started
    text = log_path.read_text(encoding="utf-8", errors="replace")
    requested_close = name == "window-close-reopen" and not reopen
    states = re.findall(r"tinyeditor: smoke: after .*", text)
    final = states[-1] if states else ""
    if requested_close:
        final = next((line for line in text.splitlines() if "smoke: before click:Keep for later:" in line), "")
    problems = [error] if error else []
    if leak_check and not re.search(r"0 leaks for 0 total leaked bytes", text):
        problems.append("leak scanner did not report zero leaked bytes")
    if process.returncode != 0:
        problems.append(f"process exit {process.returncode}")
    if not requested_close and (not picture.is_file() or picture.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n"):
        problems.append("no rendered PNG screenshot")
    if not final:
        problems.append("no final application state")
    expected_state = spec[2] + ([f"warm={workspaces - 1}"] if workspaces > 1 else [])
    for expected in expected_state:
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
    if workspaces > 1:
        starts = [line for line in text.splitlines() if "smoke: before type:" in line]
        if len(starts) != workspaces - 1 or any("terminals=0" in line for line in starts):
            problems.append("background terminal workload did not start in every workspace")
    if name == "resource-cycles":
        samples = [line for line in text.splitlines() if "resource-cycle cycle=" in line]
        cycles = [tuple(map(int, re.search(r"cycle=(\d+)/(\d+)", line).groups())) for line in samples]
        if not cycles or [n for n, _ in cycles] != list(range(1, cycles[-1][1] + 1)):
            problems.append("resource cycles did not all finish")
        for line in samples:
            for field in ("open_tabs", "live_search_workers", "lsp_open_docs"):
                value = re.search(rf"{field}=(\d+)", line)
                if not value or int(value[1]) != 0:
                    problems.append(f"settled cycle retained {field}")
            ids = re.search(r"persistent_terminal_ids=(\[[^\]]*\])", line)
            sessions = re.search(r"daemon_sessions=(\[[^\]]*\])", line)
            if not ids or not sessions:
                problems.append("missing terminal ownership evidence")
            else:
                owned = set(ast.literal_eval(ids[1]))
                live = {int(re.search(r"id=(\d+)", session)[1]) for session in ast.literal_eval(sessions[1])}
                if not owned or not live:
                    problems.append("persistent terminal workload did not run")
                if live - owned:
                    problems.append("unowned daemon terminal survived cleanup")
        if not any(re.search(r"reaped_orphan_ids=\[\d", line) for line in samples):
            problems.append("orphan terminal cleanup was not exercised")
    if re.search(r"got no frames|(?:scripted|smoke).*failed|panicked at", text, re.IGNORECASE):
        problems.append("runtime failure in log")
    measurements = [line for line in text.splitlines() if
                    re.search(r"first frame after|scroll: .*frames in|typing-under-load keystrokes=|resource-cycle cycle=", line)]
    return dict(leak_check=leak_check, workspaces=workspaces, peak_rss_kib=peak_rss_kib, rss_samples=rss_samples, scenario=name, passed=not problems, problems=problems,
                wall_seconds_including_harness=round(elapsed, 3),
                measurements=measurements, final_state=final, artifacts=str(directory))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--isolated", action="store_true",
                        help="deliver scripted input without taking native keyboard or pointer focus")
    parser.add_argument("--only", help="comma separated scenario names")
    parser.add_argument("--leaks", action="store_true", help="macOS: run the native process under leaks --atExit")
    parser.add_argument("--workspaces", type=int, choices=[1, 4, 8], default=1)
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
                         scenarios()[name], args.timeout, args.isolated, args.workspaces, leak_check=args.leaks)
            results.append(result)
            if name == "window-close-reopen" and result["passed"]:
                result = run(binary, output / f"{repetition + 1}-{name}", name,
                             ("menu:editor;;key:Escape", "original\n", ["dirty=1", "tabs=1"], None),
                             args.timeout, args.isolated, args.workspaces, reopen=True, leak_check=args.leaks)
                result["scenario"] = "window-reopened"
                results.append(result)
            print(f"{'PASS' if result['passed'] else 'FAIL'} {name}: {result['problems']}", flush=True)
    report = dict(binary=str(binary), sha256=digest,
                  binary_unchanged=digest == hashlib.sha256(binary.read_bytes()).hexdigest(),
                  load_average=os.getloadavg(), isolated_input=args.isolated, results=results)
    (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Evidence: {output / 'report.json'}")
    return int(not report["binary_unchanged"] or any(not result["passed"] for result in results))


if __name__ == "__main__":
    raise SystemExit(main())
