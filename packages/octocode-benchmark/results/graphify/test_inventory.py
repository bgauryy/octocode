"""Accounting regressions for the history and startup probes."""
import os
from pathlib import Path
import tempfile
import unittest

from inventory import delta, snapshot


class InventoryTests(unittest.TestCase):
    def test_graph_replacement_preserves_a_hard_link_without_charging_twice(self):
        with tempfile.TemporaryDirectory() as root:
            repo, home, temp = (Path(root) / p for p in ("repo", "home", "temp"))
            out = repo / ".octocode" / "octocode-graph" / "run"
            out.mkdir(parents=True)
            (repo / "source.py").write_bytes(b"input")
            current, previous = out / "data.json", out / "previous.json"
            current.write_bytes(b"original")
            first = snapshot(repo, home, temp)
            os.link(current, previous)
            shared = snapshot(repo, home, temp)
            audit = delta(first, shared)
            self.assertEqual(audit["total_bytes"], current.stat().st_size * 2)
            self.assertEqual(audit["total_allocated"], current.stat().st_blocks * 512)
            self.assertEqual(audit["total_written"], 0)
            self.assertEqual(audit["previous_created"], 1)
            replacement = out / "new"
            replacement.write_bytes(b"edited")
            replacement.replace(current)
            audit = delta(shared, snapshot(repo, home, temp))
            self.assertEqual(audit["total_written"], current.stat().st_size)
            self.assertEqual(audit["previous_written"], 0)
            self.assertEqual(audit["previous_bytes"], previous.stat().st_size)

    def test_event_append_and_native_reuse_are_distinguished_from_images(self):
        with tempfile.TemporaryDirectory() as root:
            repo, home, temp = (Path(root) / p for p in ("repo", "home", "temp"))
            image = home / ".octocode/cache/pinned-cli/digest"
            native = repo / ".octocode/graph/snap/graph.bin"
            event = repo / ".octocode/octocode-graph/run/events.jsonl"
            for file in image, native, event:
                file.parent.mkdir(parents=True)
                file.write_bytes(b"first")
            first = snapshot(repo, home, temp)
            os.link(native, native.with_name("other"))
            with event.open("ab") as log:
                log.write(b"next")
            audit = delta(first, snapshot(repo, home, temp))
            self.assertEqual(audit["total_written"], len(b"next"))
            self.assertEqual(audit["image_bytes"], image.stat().st_size)
            self.assertEqual(audit["native_allocated"], native.stat().st_blocks * 512)
            self.assertEqual(audit["event_written"], len(b"next"))
