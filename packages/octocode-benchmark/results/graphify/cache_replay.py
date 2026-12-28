"""Alternate two inputs in a disposable root, checking every call target and cache outcome."""
import json
import itertools
import sys
from pathlib import Path

from build import CLI, run, sha
from score import save


def numeric_root(parent):
    # Timestamped IDs append the first six hex characters of the canonical path digest.
    for n in itertools.count():
        root = parent / f"case-{n}"
        if sha(str(root / "repo").encode())[:6].isdigit():
            return root


def snapshots(events):
    return [e["snapshot"]["id"] for e in events if e["type"] == "chunk" and e["state"] == "paging"]


def main(root, pin_file, report, cli, edits):
    pin = json.loads(pin_file.read_bytes())
    if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
        raise ValueError("native pin mismatch")
    root = numeric_root(root)
    root.mkdir(parents=True)
    repo = root / "repo"
    for sub in ["home", "temp", "repo/.git/objects", "repo/.git/refs"]:
        (root / sub).mkdir(parents=True)
    (repo / ".git/HEAD").write_text("ref: refs/heads/main\n")
    rows = []
    for i in range(edits + 1):
        value = "ab"[i % 2]
        (repo / "entry.py").write_text(f"def {value}():return 0\ndef run():return {value}()\n")
        args = (["refresh_graph", "--result", out] if i
                else ["build_graph", "--path", ".", "--lsp", "off"])
        ms, result = run(root, ["node", cli, *args, "--json"], pin, str(i))
        if not i:
            out = Path(json.loads(result)["out"])
        data = json.loads((out / "data.json").read_bytes())
        pairs = [(e["source"], e["target"]) for e in data["calls"]]
        if pairs != [("entry.py#run", f"entry.py#{value}")]:
            raise ValueError((i, pairs))
        rows.append(dict(step=i, target=value, ms=round(ms, 3)))
    events = [json.loads(line) for line in (out / "events.jsonl").read_text().splitlines()]
    chunks = [e for e in events if e["type"] == "cache" and e["scope"] == "chunk"]
    if len({e["key"] for e in chunks}) != 2:
        raise ValueError("Expected exactly two input states")
    for row, event, snapshot in zip(rows, chunks, snapshots(events), strict=True):
        row.update(snapshot=snapshot, state=event["state"], reason=event.get("reason", {}).get("part", ""))
    save(report, rows)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]), Path(sys.argv[3]),
         Path(sys.argv[4]).resolve() if len(sys.argv) > 4 else CLI, 100)
