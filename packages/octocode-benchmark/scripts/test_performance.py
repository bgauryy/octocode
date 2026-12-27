"""Offline checks for the three-way macOS benchmark. Run with unittest discovery."""
import csv
import json
from pathlib import Path
from statistics import median
import unittest
from unittest.mock import patch
from contextlib import nullcontext
from collections import Counter

import performance as bench


RAW = b"line 1\n\nline 3\n"


def v20(**changes):
    data = dict(commitSha=bench.COMMIT, totalLines=3, content="1:line 1\n3:line 3\n")
    data.update(changes)
    return {"content": [{"text": json.dumps({"data": data})}]}


def v19(content):
    file = dict(path=bench.FILE, content=content, totalLines=3)
    return {"structuredContent": {"results": [{"data": {"files": [file]}}]}}


class BenchmarkTests(unittest.TestCase):
    def test_counterbalanced(self):
        orders = bench.ORDERS
        self.assertEqual(len(orders), 12)
        self.assertEqual(len(set(orders)), 6)
        self.assertEqual(set(Counter(orders).values()), {2})
        for position in zip(*orders):
            self.assertEqual(Counter(position), {"v19": 4, "v20": 4, "gh": 4})

    def test_paired_schedule(self):
        plan = bench.trial_plan("previous", bench.ORDERS)
        self.assertEqual([w for w, _ in plan], ["github", "read", "search"])
        for _, orders in plan:
            self.assertEqual(len(orders), len(bench.ORDERS))
            self.assertEqual(Counter(orders), {("previous", "v20"): 6, ("v20", "previous"): 6})
            self.assertTrue(all(a == b[::-1] for a, b in zip(orders, orders[1:])))
        self.assertEqual(bench.trial_plan("v19", bench.ORDERS)[:2],
                         [("github", bench.ORDERS), ("github", [("gh-cache",)] * len(bench.ORDERS))])

    def test_published_v20_pair(self):
        base = Path(__file__).resolve().parents[1] / "results/tool-efficiency"
        report = (base.parents[3] / "docs/GH_CLI_VS_OCTOCODE_V20.md").read_text().splitlines()
        for file in ["paired/performance.csv", "confirmation/paired.csv"]:
            with self.subTest(file=file):
                self.check_pair(base, report, base / file)

    def check_pair(self, base, report, measurements):
        meta = json.loads(measurements.with_suffix(".json").read_text())
        self.assertEqual(meta["sha256"]["csv"], bench.digest(measurements))
        self.assertEqual(meta["sha256"]["raw"], bench.RAW_SHA256)
        for folder, key in [("latest", "native"), ("swarm-54e41f1b498e/latest", "previousNative")]:
            source = json.loads((base / folder / "run.json").read_text())
            self.assertEqual(meta["sha256"][key], source["native"])
        self.assertNotEqual(meta["sha256"]["native"], meta["sha256"]["previousNative"])
        with measurements.open(newline="") as stream:
            rows = iter(csv.DictReader(stream))
            footprints = {"previous": [], "v20": []}
            for workload, orders in bench.trial_plan("previous", bench.ORDERS):
                runs = {"v20": [], "previous": []}
                for n, order in enumerate(orders, 1):
                    for pos, arm in enumerate(order, 1):
                        wall, cpu, peak = 0, 0, 0
                        for step in ("startup", "first", "repeat"):
                            row = next(rows)
                            self.assertEqual((row["workload"], int(row["round"]), int(row["position"]),
                                              row["arm"], row["phase"]), (workload, n, pos, arm, step))
                            for field in bench.FIELDS.split()[5:]:
                                self.assertTrue(0 < float(row[field]) < float("inf"), field)
                            wall += float(row["wallMs"])
                            cpu += float(row["cpuMs"])
                            peak = max(peak, int(row["sumPeakBytes"]) / 1e6)
                            if step == "startup":
                                startup = wall
                                footprints[arm].append(float(row["footprintBytes"]) / 1e6)
                        runs[arm].append((startup, wall, cpu, peak))
                for metric, old, new in zip(("Startup ms", "Total ms", "CPU ms", "Peak MB"),
                                            zip(*runs["previous"]), zip(*runs["v20"]), strict=True):
                    before, after = median(old), median(new)
                    lower = sum(a < b for a, b in zip(new, old, strict=True))
                    line = (f"| {workload} | {metric} | {before:.2f} | {after:.2f} | "
                            f"{(after / before - 1):+.1%} | {lower}/{len(orders)} |")
                    self.assertIn(line, report)
            self.assertIsNone(next(rows, None))
            prior, current = footprints["previous"], footprints["v20"]
            lower = sum(new < old for old, new in zip(prior, current, strict=True))
            self.assertIn(f"| {measurements.parent.name} | {median(prior):.3f} | {median(current):.3f} | "
                          f"{lower}/{len(prior)} |", report)
        self.assertEqual(meta["rounds"], len(bench.ORDERS))
        self.assertEqual(meta["validatedReads"], len(bench.ORDERS) * 4)
        self.assertEqual(meta["validatedLocalCalls"], len(bench.ORDERS) * 8)
        self.assertEqual(meta["cachedControlReads"], 0)

    def test_measurement_loop_uses_each_schedule(self):
        sample = ("first", 1, 1, 1, 1, 1)
        with (patch.object(bench.sp, "check_output", return_value="fixture"),
              patch.object(bench, "private_home", side_effect=nullcontext),
              patch.object(bench, "mcp", return_value=[sample]),
              patch.object(bench, "cli", return_value=[sample]),
              patch.object(bench.signal, "alarm"), patch("builtins.print")):
            for baseline in ("v19", "previous"):
                entries = {baseline: "fixture", "v20": "fixture"}
                plan = bench.trial_plan(baseline, bench.ORDERS[:2])
                rows = bench.benchmark(entries, entries, plan, RAW, 1)
                self.assertEqual([r[:4] for r in rows],
                                 [(workload, n, pos, arm) for workload, rounds in plan
                                  for n, order in enumerate(rounds, 1)
                                  for pos, arm in enumerate(order, 1)])

    def test_whole_reference(self):
        bench.validate("gh", RAW, RAW)
        bench.validate("v19", v19("line 1\n\nline 3"), RAW)
        bench.validate("v20", v20(), RAW)
        for arm, bad in [
            ("gh", RAW[:-1]),
            ("v19", v19("line 1\nline 3")),
            ("v20", v20(commitSha="wrong")),
            ("v20", v20(totalLines=2)),
            ("v20", v20(content="1:line 1\n2:line 3\n")),
            ("v20", v20(content="1:line 1\n3:line 3\n3:line 3\n")),
            ("v20", dict(v20(), isError=True)),
        ]:
            with self.subTest(arm=arm), self.assertRaises(ValueError):
                bench.validate(arm, bad, RAW)

    def test_exact_local_line_window(self):
        lines = [f"{line}:const ROW_{line-1:04} = {line+999:06};" for line in range(1, 121)]
        def reply(rows):
            return v20(path="src/file001.txt", totalLines=1000, content="\n".join(rows))
        bench.validate_local("v20", "read", reply(lines))
        for bad in [lines[1:], lines[::-1], lines + [lines[-1]]]:
            with self.assertRaises(ValueError):
                bench.validate_local("v20", "read", reply(bad))

    def test_local_search_rejects_duplicate_evidence(self):
        files = [dict(path=f"src/file{i:03}.txt", matches=[f"500:const REFERENCE_MATCH_{i:03} = 42;"])
                 for i in range(0, 100, 20)]
        bench.validate_local("v20", "search", v20(files=files[::-1], matchCount=len(files)))
        files[0] = files[1]
        with self.assertRaises(ValueError):
            bench.validate_local("v20", "search", v20(files=files, matchCount=len(files)))

    def test_workers_reaped_children_and_peaks(self):
        parent = bench.Usage(user=10, system=2, child_user=5, child_system=1, phys=20, peak=30)
        worker = bench.Usage(user=5, system=1, phys=11, peak=10)
        self.assertEqual(bench.counters([parent, worker], 0.5), (12, 31, 40, 2))
        # The worker exited, and its CPU appears in the parent's child counters.
        parent.child_user += worker.user
        parent.child_system += worker.system
        self.assertEqual(bench.counters([parent], 0.5), (12, 20, 30, 1))


if __name__ == "__main__":
    unittest.main()
