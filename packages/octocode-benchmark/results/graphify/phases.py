"""Read independent process spans and graph event clocks. Never sum overlapping spans."""
import argparse
import json
import math
import re
from pathlib import Path
from statistics import median

from build import CLONES, WHEELS
from score import save


def list_start(events, wall):
    starts = [e["t"] for e in events
              if e["type"] == "phase" and e["id"] == "list" and e["state"] == "start"]
    if len(starts) != 1 or not 0 <= starts[0] <= wall:
        raise ValueError("Expected one list start within parent wall time")
    return starts[0]


def spans(stderr, wall, branch, digest, *, required=False):
    """Only publish bounded fields. Older packages can have no instrumentation at all."""
    prefix = "octocode-graph-trace "
    result = []
    for line in stderr.splitlines():
        if not line.startswith(prefix):
            continue
        entry = json.loads(line.removeprefix(prefix))
        allowed = {"phase", "startMs", "durationMs", "bytes", "operation", "hit", "branch", "digest"}
        if (not isinstance(entry, dict) or entry.keys() - allowed
                or not re.fullmatch(r"[A-Za-z]+", entry.get("phase", ""))
                or not re.fullmatch(r"[A-Za-z]+", entry.get("operation", "none"))
                or entry.get("digest", digest) != digest or entry.get("branch", branch) != branch
                or type(entry.get("hit", False)) is not bool
                or type(entry.get("bytes", 0)) is not int or entry.get("bytes", 0) < 0):
            raise ValueError("Unexpected trace fields or executable identity")
        times = (entry.get("startMs"), entry.get("durationMs"))
        if any(type(t) not in (float, int) or not math.isfinite(t) or t < 0 for t in times) or sum(times) > wall:
            raise ValueError("Trace span outside process wall time")
        result.append(entry)
    if required:
        if ([e.get("branch") for e in result if e["phase"] == "selection"] != [branch]
                or [e.get("digest") for e in result if e["phase"] == "contract"] != [digest]):
            raise ValueError("Missing verified branch and digest")
    return result


def collect(folder, arm):
    for trial in sorted((folder / "runs").glob("*/*/octocode/trial.json")):
        base = trial.parent
        detail = json.loads(trial.read_bytes())
        events = (base / detail["export"]).with_name("events.jsonl")
        phases = [e for e in map(json.loads, events.read_text().splitlines()) if e["type"] == "phase"]
        start = list_start(phases, detail["ms"])
        durations = {}
        for name in ["list", "plan", "graph", "stitch", "verify", "metrics"]:
            times = [e["t"] for e in phases if e["id"] == name and e["state"] in ("start", "done")]
            if len(times) != 2 or not 0 <= times[0] <= times[1] <= detail["ms"]:
                raise ValueError(f"Unexpected {name} timing for {trial}")
            durations[name + "_ms"] = times[1] - times[0]
        yield dict(version=arm, project=base.parent.name, round=int(base.parent.parent.name) + 1,
                   wall_ms=detail["ms"], list_start_ms=start,
                   remainder_ms=round(detail["ms"] - start, 3), **durations)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    expected = {(project, i + 1) for project in [*CLONES, *WHEELS] for i in range(args.rounds)}
    rows = []
    for arm in ["before", "after"]:
        block = list(collect(args.work / arm, arm))
        if len(block) != len(expected) or {(row["project"], row["round"]) for row in block} != expected:
            raise ValueError(f"Expected {args.rounds} complete rounds for {arm}")
        print(arm, {k: median(row[k] for row in block) for k in ["wall_ms", "list_start_ms", "remainder_ms"]})
        rows.extend(block)
    save(args.work / "phases.csv", rows)
