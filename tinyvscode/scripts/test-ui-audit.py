#!/usr/bin/env python3
"""Regression checks for audit failure reporting; no desktop window required."""
import importlib.util
import pathlib
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
SCRIPT = pathlib.Path(__file__).with_name("ui-audit.py")
spec = importlib.util.spec_from_file_location("ui_audit", SCRIPT)
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class AuditEvidence(unittest.TestCase):
    def setUp(self):
        root = SCRIPT.resolve().parents[2] / ".octocode/tmp/ui-audit-tests"
        root.mkdir(parents=True, exist_ok=True)
        self.home = tempfile.TemporaryDirectory(dir=root)
        self.addCleanup(self.home.cleanup)
        self.picture = pathlib.Path(self.home.name) / "scene.png"
        audit.Image.new("RGB", (1280, 800), "white").save(self.picture)
        self.words = patch.object(audit, "read_words", return_value=[("Expected", 10, 10, 90, 25)])
        self.words.start()
        self.addCleanup(self.words.stop)

    def check_capture(self, scene, log=""):
        return audit.analyse("test", scene, [self.picture], log)

    def test_matching_words_do_not_hide_a_failed_action(self):
        scene = audit.scene(["Expected"])
        self.assertFalse(self.check_capture(scene)[1])
        row, failed = self.check_capture(scene, "tinyeditor: smoke: FAILED click:Missing: no button")
        self.assertTrue(failed)
        self.assertIn("FAILED click:Missing", row)

    def test_filtering_requires_absent_content_to_disappear(self):
        row, failed = self.check_capture(audit.scene(absent=["Expected"]))
        self.assertTrue(failed)
        self.assertIn("unexpected: Expected", row)
        self.assertFalse(self.check_capture(audit.scene(absent=["Unmatched"]))[1])

    def test_an_independent_read_can_disprove_a_grouped_word_box(self):
        grouped = [("Rust", 0, 0, 100, 20), ("C++", 70, 0, 100, 20)]
        separate = [("Rust", 0, 0, 50, 20), ("C++", 70, 0, 100, 20)]
        self.assertEqual(audit.confirmed_overlaps(grouped, separate), [])
        self.assertEqual(audit.confirmed_overlaps(grouped, grouped), ["Rust/C++"])
        self.assertEqual(audit.confirmed_overlaps(grouped, separate[:1]), ["Rust/C++"])

    def test_retina_rounding_is_not_a_second_border(self):
        pixels = audit.np.full((20, 600, 3), 255, dtype=audit.np.uint8)
        pixels[8] = (233, 237, 244)
        pixels[9] = (232, 237, 243)
        self.assertEqual(audit.doubled_borders(pixels, 2), [])
        # One antialiased stroke is not two borders, even with a strong edge.
        pixels[8] = (130, 161, 255)
        pixels[9] = (69, 114, 255)
        self.assertEqual(audit.doubled_borders(pixels, 2), [])
        pixels[:] = 255
        pixels[8:10] = 20
        pixels[12:14] = 20
        self.assertTrue(audit.doubled_borders(pixels, 2))

    def test_struck_word_needs_a_unique_neighbor_and_a_visible_ink_gap(self):
        grouped = [("change,", 10, 10, 110, 30), ("not", 70, 10, 110, 30)]
        neighbor = [("change,", 10, 10, 60, 30)]
        pixels = audit.np.full((40, 120, 3), 255, dtype=audit.np.uint8)
        self.assertEqual(audit.confirmed_overlaps(grouped, neighbor, pixels), [])
        self.assertEqual(audit.confirmed_overlaps(grouped, [], pixels), ["change,/not"])
        pixels[10:30, 60:70] = 0
        self.assertEqual(audit.confirmed_overlaps(grouped, neighbor, pixels), ["change,/not"])
        overlapping = [("change,", 10, 10, 80, 30)]
        self.assertEqual(audit.confirmed_overlaps(grouped, overlapping, pixels), ["change,/not"])

    def test_shadow_ramp_is_not_an_adjacent_hairline(self):
        pixels = audit.np.full((20, 600, 3), 255, dtype=audit.np.uint8)
        pixels[6], pixels[7], pixels[8] = 254, 252, (226, 232, 240)
        self.assertEqual(audit.doubled_borders(pixels, 1), [])
        # Truly adjacent contrasting lines on flat ground still fail.
        pixels[:] = 255
        pixels[7], pixels[9] = 20, 20
        self.assertTrue(audit.doubled_borders(pixels, 1))

    def test_secondary_words_recover_a_low_confidence_label_without_hiding_failures(self):
        with patch.object(audit, "read_words", side_effect=[
            [("Expected", 10, 10, 90, 25)],
            [("Recovered", 100, 10, 190, 25)],
        ]):
            self.assertFalse(self.check_capture(audit.scene(["Recovered"]))[1])
        self.assertTrue(self.picture.with_suffix(".native.words.txt").exists())
        self.assertTrue(self.check_capture(audit.scene(["Still absent"]))[1])

    def test_all_scene_drivers_are_explicit_and_valid(self):
        for name, scene in audit.SCENES.items():
            with self.subTest(scene=name):
                self.assertIsInstance(scene["words"], list)
                self.assertIn(scene["motion"], (None, "moving", "still"))
                self.assertFalse(scene["lab"] and scene["system"])
                for value in scene["smoke"].values():
                    self.assertIsInstance(value, str)


if __name__ == "__main__":
    unittest.main()
