"""Compare separate and bundled graph schema calls after first image launch (macOS)."""

import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import random
import statistics
import subprocess
import tempfile
import time

SPLIT = [
    ["schema", "--view", "full"],
    ["__graph", "schema", "--view", "full"],
    *[
        ["__graph", "schema", "graphQuery", "--select", "operation=" + op]
        for op in ["unresolved", "witnesses", "symbols"]
    ],
]
BUNDLE = [["__graph", "schema", "__graphRun"]]


def sample(root, label, binary, commands, disabled):
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(root),
        "TMPDIR": str(root),
        "OCTOCODE_HOME": str(root / ".octocode"),
        "OCTOCODE_LANE": "graph-schema-probe",
    }
    if disabled:
        env["DISABLE_TOOLS"] = "lspSearch"
    jobs = []
    views = []
    cpu = payload = peak = 0
    load, *_ = os.getloadavg()
    start = time.perf_counter_ns()
    for command in commands:
        file = tempfile.TemporaryFile(dir=root)
        proc = subprocess.Popen(
            [binary, *command, "--json"], cwd=root, env=env, stdout=file
        )
        jobs.append((proc, file))
    for proc, file in jobs:
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        cpu += usage.ru_utime + usage.ru_stime
        peak = max(peak, usage.ru_maxrss)
        with file:
            file.seek(0)
            raw = file.read()
        if proc.returncode:
            raise ValueError((label, proc.returncode, raw))
        payload += len(raw)
        views.append(json.loads(raw))
    elapsed = (time.perf_counter_ns() - start) / 1e6
    return (views[0] if commands == BUNDLE else views), {
        "arm": label,
        "wall_ms": round(elapsed, 3),
        "cpu_ms": round(cpu * 1000, 3),
        "max_child_rss_bytes": peak,
        "bytes": payload,
        "children": len(jobs),
        "load_1m": round(load, 2),
    }


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def main(args):
    root = args.out.resolve()
    root.mkdir()
    before, after = args.before.resolve(), args.after.resolve()
    arms = [
        ("baseline", before, SPLIT),
        ("separate", after, SPLIT),
        ("bundle", after, BUNDLE),
    ]
    hashes = {path: digest(path) for path in [before, after]}
    # The CLI can expose LSP even with MCP filtering. Compare the effective
    # CLI result in both environments, including the case of an absent tool.
    for disabled in [False, True]:
        views = [sample(root, *arm, disabled)[0] for arm in arms]
        assert views[1] == views[2], "bundled views differ"
        # Compare the baseline directly on exactly the values the graph consumes.
        for old, current in zip(views[0][2:], views[2][2:], strict=True):
            assert (
                old["querySchema"]["properties"]["target"]
                == current["querySchema"]["properties"]["target"]
            )
            assert old["querySchema"].get("$defs") == current["querySchema"].get(
                "$defs"
            )
        assert views[0][0]["grammarCapabilities"] == views[2][0]["grammarCapabilities"]
        limits = [
            next(t["maxQueries"] for t in view[1]["tools"] if t["name"] == "graphQuery")
            for view in views
        ]
        assert len(set(limits)) == 1, "graph batch limits differ"
        lsp = [
            next(
                (t["maxQueries"] for t in view[0]["tools"] if t["name"] == "lspSearch"),
                None,
            )
            for view in views
        ]
        assert len(set(lsp)) == 1, "LSP availability differs"
        print("DISABLE_TOOLS=lspSearch" if disabled else "default", "lspBatch", lsp[0])
    rounds = []
    with (root / "metadata.csv").open("w", newline="") as file:
        writer = None
        for index in range(20):
            times = {}
            measured = {}
            for order, arm in enumerate(arms[::-1] if index % 2 else arms):
                name, path, _ = arm
                measured[name], row = sample(root, *arm, False)
                times[name] = row["wall_ms"]
                row.update(round=index + 1, order=order + 1, sha256=hashes[path])
                if not writer:
                    writer = csv.DictWriter(file, fieldnames=list(row))
                    writer.writeheader()
                writer.writerow(row)
                file.flush()
            assert measured["separate"] == measured["bundle"]
            rounds.append(times)
    assert all(digest(k) == v for k, v in hashes.items())
    rng = random.Random(0)
    for name, _, _ in arms:
        values = [row[name] for row in rounds]
        delta = [row["bundle"] - row[name] for row in rounds]
        boot = sorted(
            statistics.median(rng.choices(delta, k=len(delta))) for _ in range(10000)
        )
        print(
            name,
            "median",
            statistics.median(values),
            "p95",
            sorted(values)[math.ceil(0.95 * len(values)) - 1],
            "paired bundle delta",
            statistics.median(delta),
            "95% bootstrap CI",
            boot[249],
            boot[9749],
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ["before", "after", "out"]:
        parser.add_argument(arg, type=Path)
    main(parser.parse_args())
