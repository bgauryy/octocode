import json
import unittest

from controls import fixture
from oracle import python_calls
from query import graphify_answer, octocode_answer
from score import normalize


class BenchmarkTests(unittest.TestCase):
    def test_resolve_alias_and_ignore_shadowing_nested_calls_and_ambiguous_targets(self):
        source = {
            "p/impl.py": "def leaf(): pass\ndef over(): pass\ndef over(): pass\n",
            "p/ref.py": (
                "from .impl import leaf as alias, over\n"
                "def ok(): alias(); over()\n"
                "def shadow(alias): alias()\n"
                "def outer():\n    def inner(): alias()\n"
                "class C:\n    async def method(self): alias()\n"
            ),
        }
        leaf = ("p/impl.py", 1, "leaf")
        self.assertEqual(
            set(python_calls(source)),
            {
                (("p/ref.py", 2, "ok"), leaf, 2),
                (("p/ref.py", 7, "method"), leaf, 7),
            },
        )

    def test_python_controls_match_source(self):
        files, expected, _ = fixture("py")
        found = python_calls({k: v.decode() for k, v in files.items()})
        self.assertEqual({(a, b) for a, b, line in found}, expected)

    def test_direction_and_site_recovery(self):
        graph = {
            "nodes": [
                {"id": key, "source_file": key, "label": "f()", "source_location": "L2"}
                for key in ("a", "b")
            ],
            "links": [
                {
                    "source": "b",
                    "target": "a",
                    "_src": "a",
                    "_tgt": "b",
                    "relation": "indirect_call",
                    "source_file": "a",
                    "source_location": "L3",
                    "also_seen": [
                        {"source_location": "L5"},
                        {"source_file": "b", "source_location": "L9"},
                    ],
                    "reverse_call": {"source_file": "b", "source_location": "L11"},
                }
            ],
        }
        nodes, edges = normalize(graph, "graphify")
        a, b = nodes.values()
        self.assertEqual(edges, {(a, b): {3, 5}, (b, a): {11}})
        self.assertFalse(graphify_answer(b"rg found 1\na:3  f()", [a, b], edges, "callers", 1, 0))
        self.assertTrue(graphify_answer(b"a:3  f()", [a, b], edges, "callers", 1, 0))
        self.assertFalse(graphify_answer(b"a:3  f()", [a, b], {}, "callers", 1, 0))

    def test_route_requires_connected_hops_within_budget(self):
        ids = ["a", "b", "c"]
        data = {
            "ok": True,
            "next": {"confirm": {"tool": "lspSearch"}},
            "rows": [
                {"symbol": "a", "nextCall": {"target": "b"}},
                {"symbol": "b", "nextCall": {"target": "c"}},
            ],
        }
        self.assertTrue(octocode_answer(json.dumps(data), ids, "chain", 0, 2))
        data["rows"].pop()
        self.assertFalse(octocode_answer(json.dumps(data), ids, "chain", 0, 2))
        with self.assertRaises(ValueError):
            octocode_answer(json.dumps({**data, "next": {"query": "continue"}}), ids, "chain", 0, 2)

    def test_graphify_route_requires_export_support(self):
        refs = [("one", 1, "a"), ("two", 2, "b"), ("three", 3, "c")]
        a, b, c = refs
        text = b"one:4  a() -> b()\ntwo:8  b() -> c()"
        self.assertTrue(graphify_answer(text, refs, {(a, b), (b, c)}, "chain", 0, 2))
        self.assertFalse(graphify_answer(text, refs, {(a, b), (c, b)}, "chain", 0, 2))

    def test_import_decoy_survives_removal_without_becoming_the_reference(self):
        from grammar_cases import fixtures
        files, targets = fixtures("scripts")
        missing, absent_targets = fixtures("removed")
        self.assertEqual(targets, absent_targets)
        self.assertEqual(files.keys() - missing.keys(), {b for a, b, i in targets.values()})
        for ext, (a, b, i) in targets.items():
            self.assertIn(a, missing)
            self.assertIn(f"{ext}/other/{b.split('/')[-1]}", missing)

    def test_call_to_decoy_is_a_false_positive_even_with_correct_call(self):
        from grammar_cases import score_case
        from unittest.mock import Mock
        path = Mock()
        path.read_bytes.return_value = json.dumps({
            "nodes": [{"id": file, "source_file": file, "label": name}
                      for file, name in [("src", "entry0"), ("dep", "leaf0"), ("other", "leaf0")]],
            "links": [{"source": "src", "target": dest, "relation": "calls"}
                      for dest in ("dep", "other")],
        })
        row, = score_case(path, "trial", "graphify", "scripts", {"sh": ("src", "dep", 0)})
        self.assertTrue(row["call"])
        self.assertTrue(row["wrong_target"])

    def test_sql_declarations_are_not_caller_links(self):
        import gzip
        from grammar_cases import score_case
        from unittest.mock import Mock
        path, chunk = Mock(), Mock()
        path.read_bytes.return_value = json.dumps({"files": [{"id": "a.sql"}], "symbols": [], "calls": []})
        path.parent.__truediv__ = Mock(return_value=path)
        path.glob.return_value = [chunk]
        chunk.read_bytes.return_value = gzip.compress(json.dumps({"declarations": [
            {"file": "a.sql", "name": name} for name in ("entry0", "leaf0")
        ]}).encode())
        row, = score_case(path, "trial", "octocode", "single", {"sql": ("a.sql", "a.sql", 0)})
        self.assertTrue(row["declarations"])
        self.assertFalse(row["expected_call"])
        self.assertFalse(row["call"])


class StartupTests(unittest.TestCase):
    def test_overlapping_spans_keep_individual_offsets_and_verify_identity(self):
        from phases import spans

        digest = "a" * 64
        entries = [
            dict(phase="selection", startMs=1, durationMs=1, branch="installed"),
            dict(phase="digest", startMs=2, durationMs=8, bytes=400),
            dict(phase="childStart", startMs=3, durationMs=5, operation="schema"),
            dict(phase="contract", startMs=2, durationMs=9, digest=digest),
        ]
        stderr = "warning\n" + "\n".join("octocode-graph-trace " + json.dumps(s) for s in entries)
        self.assertEqual(spans(stderr, 12, "installed", digest, required=True), entries)
        for wall, mode, sha in [(10, "installed", digest), (12, "override", digest), (12, "installed", "b"*64)]:
            with self.assertRaises(ValueError):
                spans(stderr, wall, mode, sha, required=True)

    def test_no_trace_is_accepted_only_for_uninstrumented_arms(self):
        from phases import spans

        self.assertEqual(spans("", 10, "override", "a"*64), [])
        for text in ["", '{"phase":"digest","startMs":-1,"durationMs":1}',
                     '{"phase":"digest","startMs":0,"durationMs":NaN}',
                     '{"phase":"digest","startMs":0,"durationMs":1,"path":"/private"}']:
            with self.assertRaises(ValueError):
                spans("octocode-graph-trace " + text if text else "", 10, "override", "a"*64, required=True)

    def test_list_clock_requires_one_start_inside_parent_wall(self):
        from phases import list_start

        start = dict(type="phase", id="list", state="start", t=5)
        self.assertEqual(list_start([start], 10), 5)
        for events in [[], [start, start], [{**start, "t": 11}]]:
            with self.assertRaises(ValueError):
                list_start(events, 10)

class PairedTests(unittest.TestCase):
    def test_bootstrap_resamples_matched_project_rounds(self):
        from paired import summary

        cells = {("app", str(i), "q"): {"before": i, "after": i + 3} for i in range(1, 6)}
        result = summary(cells, "before", "after")
        self.assertEqual(result["n"], 5)
        self.assertEqual(result["reference_median"], 3)
        self.assertEqual(result["candidate_p95"], 8)
        for stat in ["median", "p95"]:
            self.assertEqual(result[stat + "_lo"], 3)
            self.assertEqual(result[stat + "_hi"], 3)
        del cells[("app", "5", "q")]["after"]
        incomplete = summary(cells, "before", "after")
        self.assertEqual(incomplete["missing"], 1)
        self.assertEqual(incomplete["median_lo"], "")

    def test_cold_pages_do_not_enter_warm_latency(self):
        from paired import mcp

        rows = [dict(arm="after", task="q1", trial=trial, page=page, ms=ms,
                     text_tokens=10, result_tokens=tokens, result_bytes=120, more=more)
                for trial, page, ms, tokens, more in [(0, 1, 20, 30, 1), (1, 1, 5, 35, 1), (0, 2, 10, 40, 0)]]
        values = list(mcp(rows))
        self.assertEqual([v[-1] for v in values if v[0] == "warm" and v[-2] == "ms"], [5])
        self.assertEqual([v[-1] for v in values if v[0] == "walk" and v[-2] == "result_tokens"], [70])
        with self.assertRaises(ValueError):
            list(mcp(rows[:-1]))


class ComparisonTests(unittest.TestCase):
    def test_each_project_round_finishes_both_arms_before_advancing(self):
        from compare import alternate

        sequence = []
        keys = [(0, "project1"), (0, "project2"), (0, "project3"), (1, "project1")]

        def trials(arm):
            for key in keys:
                sequence.append((arm, key))
                yield key

        alternate(trials(name) for name in ("before", "after"))
        for index, key in enumerate(keys):
            order = ("after", "before") if index % 2 else ("before", "after")
            self.assertEqual(sequence[2 * index:2 * index + 2], [(arm, key) for arm in order])

    def test_unpaired_input_fails_in_either_order(self):
        from compare import alternate

        for other in [[], [(1, "A")], [(0, "B")], [(0, "A"), (1, "B")]]:
            with self.subTest(other=other), self.assertRaisesRegex(ValueError, "Unpaired trial"):
                alternate([iter([(0, "A")]), iter(other)])

    def test_one_corpus_per_run_and_matching_launchers(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch
        import compare

        with TemporaryDirectory() as directory:
            arms = [(Path(directory) / name, Path(name) / "launch") for name in ["before", "after"]]
            with (patch.object(compare.build, "corpus", return_value={"project": {}}) as corpus,
                  patch.object(compare.build, "trials", side_effect=lambda *_: iter([(0, "project")])) as builds,
                  patch.object(compare.query, "trials", side_effect=lambda *_: iter([(0, "project")])) as queries,
                  patch.object(compare.controls, "main"), patch.object(compare.score, "main"),
                  patch.object(compare.summary, "main")):
                compare.run(*arms[0], candidate=arms[1])
                corpus.assert_called_once()
                self.assertEqual([c.args for c in builds.call_args_list],
                                 [(root, 4, cli, corpus.return_value) for root, cli in arms])
                self.assertEqual([c.args for c in queries.call_args_list],
                                 [(root, root / "results", 2, cli) for root, cli in arms])

    def test_even_project_count_alternates_each_projects_leading_arm(self):
        from compare import alternate
        from query import projects

        sequence = []

        def trials(arm):
            for trial in range(2):
                for k, name in projects(trial):
                    sequence.append((trial, name, arm, k))
                    yield trial, name

        alternate(trials(name) for name in ["before", "after"])
        leading = {(trial, name): (arm, k) for trial, name, arm, k in sequence[::2]}
        for k, name in projects(0):
            self.assertNotEqual(leading[0, name][0], leading[1, name][0])
            self.assertEqual(leading[1, name][1], k)
