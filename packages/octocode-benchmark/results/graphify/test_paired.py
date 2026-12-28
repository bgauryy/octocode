import unittest

from paired import cost_increases, mcp, summary


class PairedTests(unittest.TestCase):
    def test_inventory_flags_individual_growth_when_the_median_drops(self):
        rows = [("cache", "hits", str(i), arm, "ms", value)
                for arm, values in [("before", [4, 4, 4]), ("after", [2, 2, 5])]
                for i, value in enumerate(values)]
        groups, trials = cost_increases(rows)
        self.assertEqual([(r["stat"], r["increase"]) for r in groups], [("p95", 1)])
        self.assertEqual([(r["trial"], r["increase"]) for r in trials], [("2", 1)])
        for invalid in [rows[:-1], rows + rows[:1]]:
            with self.assertRaises(ValueError):
                cost_increases(invalid)

    def test_incomplete_trials_and_single_clusters_have_no_interval(self):
        cells = {("package", i, "query"): {"a": 4, "b": 3} for i in range(2)}
        full = summary(cells, "a", "b")
        self.assertEqual((full["clusters"], full["median_lo"], full["p95_hi"]), (2, -1, -1))
        del cells["package", 0, "query"]["b"]
        partial = summary(cells, "a", "b")
        self.assertEqual((partial["missing"], partial["n"], partial["median_lo"]), (1, 1, ""))
        del cells["package", 0, "query"]
        self.assertEqual(summary(cells, "a", "b")["p95_hi"], "")

    def test_separate_walk_from_warm_responses_and_check_last_page(self):
        first = dict(task="q1", trial="0", arm="after", page="1", more="1",
                     ms="2", text_tokens="4", result_tokens="10", result_bytes="30")
        last = dict(first, page="2", more="0")
        warm = dict(first, trial="1")
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            list(mcp([first, warm]))
        records = list(mcp([first, last, warm, dict(first, arm="discovery")]))
        self.assertEqual([(r[0], r[-1]) for r in records if r[-2] == "result_tokens"],
                         [("warm", 10), ("walk", 20)])
