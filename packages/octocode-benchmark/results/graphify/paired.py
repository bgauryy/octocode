"""Paired costs. Positive candidate-minus-reference deltas are increases.

Resample entire (project, round) clusters, including both arms and all their
queries. Intervals describe the observed workload, not unrestricted projects.
Flag every increase in the paired observations even when its interval spans
zero. Missing pairs, unbalanced clusters and single clusters get no interval.
"""
import argparse
import csv
import math
import statistics
from collections import defaultdict
from itertools import chain
from pathlib import Path

import numpy as np

from score import save


def read(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def fields(row, names):
    for name in names:
        if row.get(name) not in (None, ""):
            value = float(row[name])
            if not math.isfinite(value):
                raise ValueError("Non-finite measurement")
            yield name, value


def mcp(rows):
    """Trial zero includes continuation pages and retries. Count every response."""
    walks = defaultdict(list)
    metrics = ("ms", "text_tokens", "result_tokens", "result_bytes", "cursor_tokens", "structured_tokens")
    for row in rows:
        task, arm, trial = row["task"], row["arm"], str(row["trial"])
        if arm == "discovery" or not (task.startswith("q") or task in {"about", "callers", "lookup"}):
            continue
        group = "search" if task.startswith("q") else task
        if int(trial) > 0:
            if int(row["page"]) == 1:
                for metric, value in fields(row, metrics):
                    yield "warm", group, task, trial, "", arm, metric, value
        else:
            walks[group, task, arm].append(row)
    for (group, task, arm), pages in walks.items():
        pages.sort(key=lambda row: int(row["page"]))
        if any(int(row["page"]) != n or int(row["more"]) != int(n < len(pages))
               for n, row in enumerate(pages, 1)):
            raise ValueError(f"Incomplete {arm} walk of {task}")
        yield "walk", group, task, "0", "", arm, "responses", len(pages)
        for metric in metrics:
            if metric not in pages[0]:
                continue
            yield "walk", group, task, "0", "", arm, metric, sum(float(p[metric]) for p in pages)


def samples(args):
    if args.before or args.after:
        for arm, directory in [("before", args.before), ("after", args.after)]:
            for suite in ("builds", "queries"):
                for row in read(directory / (suite + ".csv")):
                    version = arm if row["tool"] == "octocode" else "graphify-" + arm
                    case = " ".join(row[k] for k in ["op", "start", "expected"] if k in row)
                    key = suite, "cli", row["project"], row["round"], case, version
                    if suite == "queries":
                        yield *key, "miss", 1 - int(row["hit"])
                    for metric, value in fields(row, ["ms", "export_bytes", "stdout_bytes", "user_s", "system_s", "max_rss_bytes"]):
                        yield *key, metric, value
    if args.startup:
        rows = read(args.startup)
        branches = {r.get("branch", "override") for r in rows if r["arm"] != "graphify"}
        for row in rows:
            phase = row["phase"]
            if phase == "build":
                phase = "fresh" if int(row["first_use"]) else "reused"
            for branch in sorted(branches) if row["arm"] == "graphify" else [row.get("branch", "override")]:
                for metric, value in fields(row, ["ms", "user_s", "system_s", "max_rss_bytes", "export_bytes",
                                                   "mcp_start_ms", "mcp_first_ms", "mcp_warm_ms"]):
                    yield "startup-" + branch, phase, "entry", row["home"], row["root"], row["arm"], metric, value
    if args.history:
        for row in chain.from_iterable(map(read, args.history)):
            step = row["step"]
            group = step if step in {"cold", "noop", "noop2", "settled", "repeat"} else "edits"
            for metric, value in fields(row, ["ms", "repo_bytes", "total_bytes", "total_allocated", "total_written",
                                               "native_allocated", "native_bytes", "native_written", "index_written",
                                               "sampled_peak_allocated", "sampled_extra_allocated",
                                               "user_s", "system_s", "max_rss_bytes"]):
                yield "history", group, "fastapi", row["round"], step, row["version"], metric, value
    if getattr(args, "phases", None):
        for row in read(args.phases):
            for metric, value in fields(row, [k for k in row if k.endswith("_ms")]):
                yield "phases", "build", row["project"], row["round"], "", row["version"], metric, value
    if args.mcp:
        yield from mcp(read(args.mcp))


def summary(cells, left, right):
    clusters = defaultdict(list)
    missing = 0
    for (project, trial, _), values in sorted(cells.items()):
        if left in values and right in values:
            clusters[project, trial].append([values[left], values[right]])
        elif left in values or right in values:
            missing += 1
    pairs = np.array(list(chain.from_iterable(clusters.values())), dtype=float)
    result = dict(n=len(pairs), clusters=len(clusters), missing=missing)
    for stat in ["median", "p95", "mean", "sum"]:
        result.update({"reference_" + stat: "", "candidate_" + stat: "", "delta_" + stat: ""})
    result.update(median_lo="", median_hi="", p95_lo="", p95_hi="")
    if not len(pairs):
        return result
    rank = math.ceil(.95 * len(pairs)) - 1
    for stat, values in [("median", np.median(pairs, axis=0)), ("p95", np.sort(pairs, axis=0)[rank]),
                         ("mean", pairs.mean(axis=0)), ("sum", pairs.sum(axis=0))]:
        a, b = values
        result["reference_" + stat], result["candidate_" + stat], result["delta_" + stat] = (
            round(float(v), 5) for v in (a, b, b - a))
    if not missing and len(clusters) > 1 and len({len(group) for group in clusters.values()}) == 1:
        draws = np.random.default_rng(20261228).integers(len(clusters), size=(10000, len(clusters)))
        resampled = np.array(list(clusters.values()), dtype=float)[draws].reshape(len(draws), len(pairs), 2)
        for stat, values in [("median", np.median(resampled, axis=1)),
                             ("p95", np.partition(resampled, rank, axis=1)[:, rank])]:
            lo, hi = np.quantile(values[:, 1] - values[:, 0], [.025, .975])
            result[stat + "_lo"], result[stat + "_hi"] = round(float(lo), 5), round(float(hi), 5)
    return result


def inventory_samples(args):
    """Keep file counts and numeric-scope timings apart from the latency bootstrap."""
    suffixes = ("_allocated", "_bytes", "_written", "_created", "_removed")
    for path in args.history or []:
        for row in read(path):
            if row["version"] in ("before", "after"):
                for metric, value in fields(row, [k for k in row if k.endswith(suffixes)]):
                    yield "history", row["step"], row["round"], row["version"], metric, value
    if args.files:
        for row in read(args.files):
            if row["arm"] in ("before", "after"):
                case = row["branch"] + "-" + ("fresh" if int(row["first_use"]) else row["phase"])
                trial = row["home"] + "/" + row["root"]
                for metric, value in fields(row, [k for k in row if k.endswith(suffixes)]):
                    yield "startup", case, trial, row["arm"], metric, value
    if args.cache:
        for arm, path in zip(("before", "after"), args.cache, strict=True):
            for row in read(path):
                case = "cold" if row["step"] == "0" else ("hits" if row["state"] == "hit" else "miss")
                for metric, value in fields(row, ["ms"]):
                    yield "cache", case, row["step"] + "/" + row["target"], arm, metric, value


def cost_increases(rows):
    groups = defaultdict(lambda: defaultdict(dict))
    for suite, case, trial, arm, metric, value in rows:
        pair = groups[suite, case, metric][trial]
        if arm in pair:
            raise ValueError(f"Duplicate cost for {suite} {case} {metric} {trial} {arm}")
        pair[arm] = value
    totals, trials = [], []
    for (suite, case, metric), cells in sorted(groups.items()):
        key = dict(suite=suite, case=case, metric=metric)
        for trial, pair in sorted(cells.items()):
            if pair.keys() != {"before", "after"}:
                raise ValueError(f"Incomplete cost pair for {key} {trial}")
            delta = pair["after"] - pair["before"]
            if delta > 0:
                trials.append(dict(**key, trial=trial, **pair, increase=round(delta, 5)))
        stats = []
        for arm in ("before", "after"):
            values = sorted(pair[arm] for pair in cells.values())
            stats.append(dict(mean=statistics.mean(values), median=statistics.median(values),
                              p95=values[math.ceil(.95 * len(values)) - 1], sum=sum(values)))
        for stat in stats[0]:
            a, b = (round(side[stat], 4) for side in stats)
            if b > a:
                totals.append(dict(**key, stat=stat, before=a, after=b, increase=round(b - a, 5)))
    return totals, trials


def main(args):
    groups = defaultdict(lambda: defaultdict(dict))
    for suite, group, project, trial, case, arm, metric, value in samples(args):
        cell = groups[suite, group, metric][project, trial, case]
        if arm in cell:
            raise ValueError(f"Duplicate trial for {suite} {group} {project} {trial} {case} {arm}")
        cell[arm] = value
    totals, observations = [], []
    for (suite, group, metric), cells in sorted(groups.items()):
        comparisons = [("before", "after")]
        if suite in {"queries", "builds"}:
            comparisons.extend([("graphify-before", "before"), ("graphify-after", "after")])
        elif suite != "phases":  # Internal timings have no corresponding Graphify clock.
            comparisons.extend([("graphify", "before"), ("graphify", "after")])
        for left, right in comparisons:
            info = dict(suite=suite, group=group, metric=metric, reference=left, candidate=right)
            subsets = defaultdict(dict)
            for (project, trial, case), values in sorted(cells.items()):
                a, b = values.get(left), values.get(right)
                diff = round(b - a, 5) if a is not None and b is not None else None
                observations.append(dict(**info, project=project, trial=trial, case=case, a=a, b=b, delta=diff,
                                         increase=int(diff > 0) if diff is not None else ""))
                for label in ["project=" + project, "round=" + trial, "case=" + case]:
                    subsets[label][project, trial, case] = values
            totals.append(dict(**info, subset="all", **summary(cells, left, right)))
            for label, subset in sorted(subsets.items()):
                if 1 < len(subset) < len(cells):
                    totals.append(dict(**info, subset=label, **summary(subset, left, right)))
    footprint, trials = cost_increases(inventory_samples(args))
    args.out.mkdir(parents=True)
    if footprint:
        save(args.out / "footprint-increases.csv", footprint)
    if trials:
        save(args.out / "footprint-trials.csv", trials)
    if not totals:
        return
    save(args.out / "paired.csv", totals)
    save(args.out / "observations.csv", observations)
    increases = [r for r in totals if r["reference"] == "before" and
                 any((r["delta_" + stat] or 0) > 0 for stat in ("median", "p95", "mean"))]
    if increases:
        save(args.out / "increases.csv", increases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    for option in ("before", "after", "mcp", "startup", "phases", "files"):
        parser.add_argument("--" + option, type=Path)
    parser.add_argument("--history", type=Path, nargs="+")
    parser.add_argument("--cache", type=Path, nargs=2, metavar=("BEFORE", "AFTER"))
    opts = parser.parse_args()
    if bool(opts.before) != bool(opts.after):
        parser.error("Pass both --before and --after")
    if not any((opts.before, opts.mcp, opts.startup, opts.history, opts.phases, opts.files, opts.cache)):
        parser.error("Supply at least one benchmark")
    main(opts)
