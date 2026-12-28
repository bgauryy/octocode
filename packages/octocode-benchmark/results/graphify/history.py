"""Replay the same FastAPI edits and language cases under one immutable CLI/native pair."""
import argparse
import gzip
import json
import tempfile
import sys
import threading
from pathlib import Path

from build import CLI, build, run, sha, sources
from inventory import delta, snapshot
from grammar_cases import evaluate
from score import normalize, save


def fingerprint(value):
    return sha(json.dumps(value, sort_keys=True, separators=(",", ":")).encode())


def evidence(graph, export):
    """Exclude transient ids and paths. Keep complete rows with multiplicity and per-section evidence."""
    result = {k: graph[k] for k in ("symbols", "imports", "calls", "uses", "coverage",
                                   "uncoveredFiles", "links", "unresolvedLinks", "verification")}
    result["files"] = [{k: v for k, v in row.items() if k != "metrics"} for row in graph["files"]]
    for chunk in graph["chunks"]:
        section = export.parent / "chunks" / chunk["id"] / "data.json.gz"
        data = json.loads(gzip.decompress(section.read_bytes()))
        native = chunk["native"]
        manifest = Path(native["path"]) / ".octocode/graph" / native["graph"] / "manifest.json"
        meta = json.loads(manifest.read_bytes())
        result[chunk["id"]] = {
            **{k: data[k] for k in ("declarations", "unresolvedCalls", "coverage")},
            **{k: meta[k] for k in ("calls", "linkage", "argumentCoverage", "diagnostics")},
        }
    return {k: fingerprint(v) for k, v in result.items()}


def check_reexport(graph, target):
    resolved = [call["target"] for call in graph["calls"] if call["source"] == "main.ts#use"]
    if resolved != [target]:
        raise ValueError(f"Expected main.ts#use -> {target}, got {resolved}")


def clean_reference(root, pin, cli, files):
    with tempfile.TemporaryDirectory(dir=root.parent) as scratch:
        clean = Path(scratch)
        trial = build(clean, "octocode", files, pin, cli=cli)
        export = clean / trial["export"]
        return evidence(json.loads(export.read_bytes()), export)


def measure(root, operation, previous):
    # Sampling can miss short-lived files. Report this as an observed lower bound.
    def inventory():
        return snapshot(root / "repo", root / "home", root / "temp")

    stop = threading.Event()
    peak = previous["total_allocated"]

    def sample():
        nonlocal peak
        while not stop.wait(0.1):
            peak = max(peak, delta({}, inventory())["total_allocated"])

    thread = threading.Thread(target=sample)
    thread.start()
    try:
        value = operation()
    finally:
        stop.set()
        thread.join()
    current = inventory()
    recorded = delta(previous["files"], current)
    retained = recorded["total_allocated"]
    recorded.update(sampled_peak_allocated=max(peak, retained),
                    sampled_extra_allocated=max(0, peak - max(previous["total_allocated"], retained)))
    previous.update(files=current, total_allocated=retained)
    return value, recorded


def history(root, version, tool, pin, cli, files, references=None):
    references = {} if references is None else references
    previous = dict(files={}, total_allocated=0)
    repo = root / "repo"
    inputs = files.copy()
    name = "fastapi/utils.py"
    probe, moved = "fastapi/testprobe.py", "fastapi/moved.py"
    pair = b"\n\ndef probe_leaf():\n    return 1\n\ndef probe_entry():\n    return probe_leaf()\n"
    states = {
        "cold": {}, "noop": {}, "add": {probe: pair},
        "edit": {name: files[name] + pair.replace(b"probe_", b"edit_")},
        "revert": {name: files[name]}, "delete": {probe: None}, "restore": {probe: pair},
        "noop2": {}, "move": {probe: None, moved: pair},
        "export": {"main.ts": b"import { run } from './api'; export function use() { run() }\n",
                   "api.ts": b"export { run } from './one';\n",
                   "one.ts": b"export function run() { return 1 }\n",
                   "two.ts": b"export function run() { return 2 }\n",
                   "tsconfig.json": b'{"compilerOptions":{"baseUrl":".","paths":{"@lib":["one.ts"]}}}\n'},
        "reexport": {"api.ts": b"export { run } from '@lib';\n"},
        "config": {"tsconfig.json": b'{"compilerOptions":{"baseUrl":".","paths":{"@lib":["two.ts"]}}}\n'},
        "settled": {}, "repeat": {},
    }
    signatures = {}
    for step, edits in states.items():
        for path, data in edits.items():
            if data is None:
                del inputs[path]
                (repo / path).unlink()
            else:
                inputs[path] = data
                (repo / path).write_bytes(data)
        if step == "cold":
            trial, metrics = measure(root, lambda: build(root, tool, files, pin, cli=cli), previous)
            export = root / trial["export"]
            ms = trial["ms"]
        else:
            cmd = (
                ["node", cli, "refresh_graph", "--result", export.parent, "--json"]
                if tool == "octocode"
                else [Path(sys.executable).with_name("graphify"), "update", "."]
            )
            (ms, _), metrics = measure(root, lambda: run(root, cmd, pin, step), previous)
        log = "build" if step == "cold" else step
        metrics.update(json.loads((root / f"{log}.usage.json").read_bytes()))
        graph = json.loads(export.read_bytes())
        _, edges = normalize(graph, tool)
        witnesses = sorted((x, y, sorted(lines)) for (x, y), lines in edges.items())
        digest = sha(json.dumps(witnesses).encode())
        state = fingerprint({k: sha(v) for k, v in inputs.items()})
        if signatures.setdefault(state, digest) != digest:
            raise ValueError(f"{version}: call evidence changed after returning to {state}")
        for prefix, present in [("probe", probe in inputs or moved in inputs),
                                ("edit", inputs[name] != files[name])]:
            hits = [(x, y) for x, y in edges if x[2] == prefix + "_entry" and y[2] == prefix + "_leaf"]
            if len(hits) != int(present):
                raise ValueError(f"{version} {step}: unexpected link set {hits}")
        folder = repo / (".octocode" if tool == "octocode" else "graphify-out")
        size = sum(f.stat().st_size for f in folder.rglob("*") if f.is_file())
        equivalent = ""
        if tool == "octocode":
            if step in ("export", "reexport"):
                check_reexport(graph, "one.ts#run")
            if step in ("config", "settled", "repeat"):
                check_reexport(graph, "two.ts#run")
                check_reexport(json.loads((export.parent / "previous.json").read_bytes()), "one.ts#run")
            actual = evidence(graph, export)
            if state not in references:
                references[state] = (actual if step == "cold" else clean_reference(root, pin, cli, inputs))
            diff = [k for k in actual.keys() | references[state].keys()
                    if actual.get(k) != references[state].get(k)]
            equivalent = ",".join(sorted(diff)) if diff else "equal"
        yield dict(version=version, step=step, ms=round(ms, 3), repo_bytes=size,
                   directed_pairs=len(edges), call_digest=digest, source_hash=state,
                   clean_comparison=equivalent, evidence_hash=fingerprint(actual) if equivalent else "",
                   **metrics)


def campaign(out, arms, rounds, grammar):
    """Rotate the leading arm on every step and round, preserving each root's edit sequence."""
    runs = []
    for version, path, cli in arms:
        pin = json.loads(path.read_text())
        if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
            raise ValueError("Pin changed")
        root = out / version
        root.mkdir(parents=True)
        tool = "graphify" if version == "graphify" else "octocode"
        kw = dict(version=version, tool=tool, pin=pin, cli=cli.resolve())
        if grammar:
            save(root / "grammar.csv", list(evaluate(root / "grammar", **kw)))
        runs.append((root, kw, [], {}))
    files = sources("fastapi") if rounds else {}
    for i in range(rounds):
        active = [(root, results, history(root / f"round{i}", files=files, references=references, **kw))
                  for root, kw, results, references in runs]
        active = active[i % len(active):] + active[:i % len(active)]
        while True:
            block = []
            for index, (root, results, stream) in enumerate(active):
                row = next(stream, None)
                if row:
                    results.append(dict(round=i, order=index, **row))
                    block.append(row)
                    print(i, row["version"], row["step"], row["ms"], flush=True)
                    save(root / "history.csv", results)
            if not block:
                break
            if len(block) != len(active) or len({(r["step"], r["source_hash"]) for r in block}) != 1:
                raise ValueError("Unpaired edit history")
            active = active[1:] + active[:1]
    if any(row["clean_comparison"] not in ("", "equal")
           for _, _, results, _ in runs for row in results):
        raise ValueError("Refresh differed from clean evidence. See clean_comparison.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("version", choices=["before", "after", "graphify"])
    parser.add_argument("--pin", type=Path, required=True)
    parser.add_argument("--cli", type=Path, default=CLI)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--history-only", action="store_true")
    parser.add_argument("--candidate", nargs=2, type=Path, metavar=("PIN", "CLI"),
                        help="With before, interleave after and Graphify on the same inputs")
    args = parser.parse_args()
    arms = [(args.version, args.pin, args.cli)]
    if args.candidate:
        if args.version != "before":
            parser.error("--candidate requires before")
        arms.extend([("after", *args.candidate), ("graphify", args.pin, args.cli)])
    campaign(args.out.resolve(), arms, args.rounds, not args.history_only)


if __name__ == "__main__":
    main()
