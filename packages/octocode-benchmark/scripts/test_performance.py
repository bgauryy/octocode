"""Offline checks for the three-way macOS benchmark. Run with unittest discovery."""
import csv
import io
import json
from pathlib import Path
from statistics import median
import unittest
from unittest.mock import patch
from contextlib import nullcontext
from collections import Counter

import performance as bench
import local_tools


REPORT = Path(__file__).resolve().parents[3] / "docs/GH_CLI_VS_OCTOCODE_V20.md"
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
        report = REPORT.read_text().splitlines()
        for file in ["paired/performance.csv", "confirmation/paired.csv"]:
            with self.subTest(file=file):
                self.check_pair(base, report, base / file)

    def test_current_local_build_against_packaged_v20(self):
        base = Path(__file__).resolve().parents[1] / "results/tool-efficiency"
        report = REPORT.read_text().splitlines()
        self.check_pair(base, report, base / "local-build/paired.csv", "local-build", "latest")
        self.check_pair(base, report, base / "local-build/confirmation/paired.csv", "local-build", "latest")

    def test_local_workflow_and_token_samples(self):
        base = Path(__file__).resolve().parents[1] / "results/tool-efficiency/local-build"
        run = json.loads((base / "run.json").read_text())
        checks = json.loads((base / "checks.json").read_text())
        self.assertTrue(checks["repeatedSecret"])
        self.assertEqual(checks["pin"]["sha256"], run["native"][:12])
        self.assertEqual(checks["pin"]["fullSha256"], run["native"])
        self.assertEqual(len(checks["passed"]), 11)
        for sample in ("navigation", "warm"):
            self.assertEqual(json.loads((base / (sample + ".json")).read_text())["hash"], run["native"])
        contract = json.loads((base / "contract-checks.json").read_text())
        self.assertEqual(contract["native"], run["native"])
        self.assertEqual(contract["errors"], [])
        with (base / "tools.csv").open() as stream:
            tools = list(csv.DictReader(stream))
        self.assertCountEqual([r["tool"] for r in tools], [r["name"] for r in contract["summary"]])
        for key, total in contract["totals"].items():
            self.assertEqual(total, sum(r[key] for r in contract["summary"]))
        with (base / "arguments.csv").open() as stream:
            arguments = list(csv.DictReader(stream))
        self.assertEqual([r["plan"] for r in arguments], ["separate", "previous", "current"])
        self.assertEqual(arguments[-1]["plannerSha256"], run["sha256"]["plan-reads.mjs"])
        with (base / "payloads.csv").open() as stream:
            samples = list(csv.DictReader(stream))
        expected = [(arm, fixture, phase)
                    for fixture in ("github", "read", "search") for arm in ("v19", "v20")
                    for phase in ("discovery", "first", "repeat")]
        expected.extend(("gh", "github", phase) for phase in ("first", "repeat"))
        self.assertCountEqual([(s["arm"], s["fixture"], s["phase"]) for s in samples], expected)
        for s in samples:
            self.assertGreater(int(s["textTokens"]), 0)
            self.assertGreaterEqual(int(s["textBytes"]), int(s["textTokens"]))
            self.assertEqual(int(s["requestTokens"]) == 0, s["phase"] == "discovery")
        with (base / "workflows.csv").open() as stream:
            steps = list(csv.DictReader(stream))
        report = REPORT.read_text().splitlines()
        fields = ["inputTokens", "replyTokens", "textBytes", "wireBytes"]
        self.assertEqual({s["workflow"] for s in steps}, set(checks["passed"]))
        self.assertEqual({s["arm"] for s in steps}, {"v19", "v20"})
        for name in [*checks["passed"], "Total"]:
            totals = []
            for arm in ("v19", "v20"):
                group = [s for s in steps if s["arm"] == arm and name in (s["workflow"], "Total")]
                self.assertTrue(group)
                if name != "Total":
                    self.assertEqual([int(s["step"]) for s in group], list(range(1, len(group) + 1)))
                totals.append([len(group), *(sum(int(s[k]) for s in group) for k in fields)])
            values = [f"{a:,} → {b:,}" for a, b in zip(*totals, strict=True)]
            self.assertIn("| " + " | ".join([name, *values]) + " |", report)

    def check_pair(self, base, report, measurements, current="latest", previous="swarm-54e41f1b498e/latest"):
        meta = json.loads(measurements.with_suffix(".json").read_text())
        self.assertEqual(meta["sha256"]["csv"], bench.digest(measurements))
        self.assertEqual(meta["sha256"]["raw"], bench.RAW_SHA256)
        for folder, key in [(current, "native"), (previous, "previousNative")]:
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
                    pct = f"{(after / before - 1):+.1%}"
                    if pct in ("-0.0%", "+0.0%"):
                        pct = "<0.1% lower" if after < before else "<0.1% higher" if after > before else "0.0%"
                    line = (f"| {workload} | {metric} | {before:.1f} | {after:.1f} | "
                            f"{pct} | {lower}/{len(orders)} |")
                    self.assertIn(line, report)
            self.assertIsNone(next(rows, None))
            prior, current = footprints["previous"], footprints["v20"]
            lower = sum(new < old for old, new in zip(prior, current, strict=True))
            self.assertIn(f"| {measurements.parent.name} | {median(prior):.1f} | {median(current):.1f} | "
                          f"{lower}/{len(prior)} |", report)
        self.assertEqual(meta["rounds"], len(bench.ORDERS))
        self.assertEqual(meta["validatedReads"], len(bench.ORDERS) * 4)
        self.assertEqual(meta["validatedLocalCalls"], len(bench.ORDERS) * 8)
        self.assertEqual(meta["cachedControlReads"], 0)

    def test_additional_fixture_and_source_hashes(self):
        scripts = Path(__file__).resolve().parent
        meta = json.loads((scripts.parent / "results/tool-efficiency/local-build/local-tools.json").read_text())
        for k, module in [("script", local_tools), ("harness", bench)]:
            self.assertEqual(meta["sha256"][k], bench.digest(Path(module.__file__)))

    def test_tree_and_reference_oracles_reject_duplicate_evidence(self):
        folders = [{"src/": ["prices.ts", *(g + "/" for g in local_tools.GROUPS)]}]
        for g in local_tools.GROUPS:
            folders.append({f"src/{g}/": [Path(p).name for p in local_tools.CLIENTS if p.startswith(g + "/")]})
        local_tools.validate("v20", "tree", v20(files=folders))
        folders[0]["src/"][0] = folders[0]["src/"][1]
        with self.assertRaises(ValueError):
            local_tools.validate("v20", "tree", v20(files=folders))
        files = [dict(path=p, matches=["1:import", "2:call"]) for p in local_tools.CLIENTS]
        files.append(dict(path="prices.ts", matches=["1:declaration"]))
        local_tools.validate("v20", "refs", v20(files=files))
        files[0]["matches"][1] = files[0]["matches"][0]
        with self.assertRaises(ValueError):
            local_tools.validate("v20", "refs", v20(files=files))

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

    def test_inconsistent_memory_counters_repeat_the_sample_only(self):
        samples = [bench.Usage(user=5, phys=12, peak=10), bench.Usage(user=7, phys=11, peak=13)]
        with patch("sys.stdout", new_callable=io.StringIO) as output, \
             patch.object(bench, "read_usage", side_effect=samples) as read, \
             patch.object(bench.LIB, "proc_listchildpids", return_value=0):
            self.assertEqual(bench.snapshot(42, 1), (7, 11, 13, 1))
            self.assertEqual(read.call_count, len(samples))
            self.assertEqual(output.getvalue(), "")  # stdout can carry payload CSV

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
