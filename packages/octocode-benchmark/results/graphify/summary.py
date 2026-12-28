"""Recompute the headline measures from completed benchmark CSVs."""

import csv
import sys
from pathlib import Path
from statistics import median, quantiles

from build import TOOLS
from oracle import CHAINS


def timings(rows, tool):
    samples = [float(r["ms"]) for r in rows if r["tool"] == tool]
    low, _, high = quantiles(samples, method="inclusive")
    return f"{median(samples):.2f} ms (IQR {low:.2f}–{high:.2f}, n={len(samples)})"


def main(folder):
    def read(name):
        with (folder / f"{name}.csv").open() as f:
            return list(csv.DictReader(f))

    builds, calls, queries, controls = map(read, ["builds", "calls", "queries", "controls"])
    rounds = len({r["round"] for r in builds})
    expected = len({r["project"] for r in builds}) * rounds * len(TOOLS)
    if len(builds) != expected or any(r["supplied"] != r["represented"] for r in builds):
        raise ValueError("Check build coverage before comparing")
    if any(
        int(r[t + suffix]) not in (0, rounds) for r in calls for t in TOOLS for suffix in ("", "_line")
    ):
        raise ValueError("Quality changed across builds. Inspect calls.csv")
    keys = ["project", "op", "start", "expected"]
    trials = {(r["project"], r["round"], r["tool"]) for r in builds}
    if len(trials) != expected:
        raise ValueError("Duplicate builds")
    query_keys = {tuple(r[k] for k in keys) for r in queries}
    repetitions = {r["round"] for r in queries}
    observations = {tuple(r[k] for k in [*keys, "tool", "round"]) for r in queries}
    if (
        len(query_keys) != 9 * len(CHAINS)
        or len(observations) != len(queries)
        or len(queries) != len(query_keys) * len(repetitions) * len(TOOLS)
    ):
        raise ValueError("Incomplete or duplicated query results")
    missed = {tuple(r[k] for k in keys) for r in queries if r["hit"] == "0"}
    common = [r for r in queries if tuple(r[k] for k in keys) not in missed]
    for tool in TOOLS:
        print(tool)
        for cross in (False, True):
            rows = [r for r in calls if r["suite"] == "source" and (not cross or int(r["cross"]))]
            pairs = {(r["project"], r["caller"], r["target"]): int(r[tool]) for r in rows}
            hits = sum(bool(x) for x in pairs.values())
            sites = sum(bool(int(r[tool + "_line"])) for r in rows)
            print(
                "cross-file" if cross else "all", f"{hits}/{len(pairs)} links, {sites}/{len(rows)} lines"
            )
        print("build", timings(builds, tool))
        for i in range(1, rounds + 1):
            print("round", i, timings([r for r in builds if int(r["round"]) == i], tool))
        print("query", timings(queries, tool), "both correct", timings(common, tool))
        scores = {}
        for r in queries:
            if r["tool"] == tool:
                scores.setdefault(tuple(r[k] for k in keys), set()).add(int(r["hit"]))
        if any(len(v) != 1 for v in scores.values()):
            raise ValueError("CLI answers changed across repetitions")
        print("CLI hits", sum(1 in x for x in scores.values()), "/", len(scores))
        tp = sum(int(r["expected"]) * int(r[tool]) for r in controls)
        print(
            "controls",
            tp,
            "TP",
            sum(int(r[tool]) for r in controls) - tp,
            "FP",
            sum(int(r["expected"]) for r in controls) - tp,
            "FN",
        )


if __name__ == "__main__":
    main(Path(sys.argv[1]))
