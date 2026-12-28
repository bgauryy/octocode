"""Score saved graph exports against source references and save auditable CSV."""

import csv
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

from build import CLONES, TOOLS, sha
from oracle import CHAINS, chain, references


def location(text):
    m = re.match(r"L?(\d+)", str(text))
    return int(m[1]) if m else None


def label(name):
    return name.removesuffix("()").split(".")[-1]


def normalize(graph, tool):
    """Map directed definition pairs to cited lines, including folded call sites."""
    edges = defaultdict(set)
    if tool == "octocode":
        nodes = {n["id"]: (n["file"], n["line"], n["name"]) for n in graph["symbols"]}
        for e in graph["calls"]:
            if e["source"] not in nodes or e["target"] not in nodes:
                continue
            edges[nodes[e["source"]], nodes[e["target"]]].update(e.get("lines") or [e.get("line")])
        return nodes, edges

    nodes = {
        n["id"]: (n.get("source_file"), location(n.get("source_location")), label(n["label"]))
        for n in graph["nodes"]
    }

    def add(a, b, stamp):
        sites = edges[a, b]
        if isinstance(stamp, dict):
            for ev in [stamp, *stamp.get("also_seen", [])]:
                if (ev.get("source_file") or stamp.get("source_file")) == a[0]:
                    sites.add(location(ev.get("source_location")))

    for e in graph["links"]:
        if e["relation"] in ("calls", "indirect_call"):
            a, b = nodes[e.get("_src") or e["source"]], nodes[e.get("_tgt") or e["target"]]
            add(a, b, e)
            if e.get("reverse_call"):
                add(b, a, e["reverse_call"])
    return nodes, edges


def save(path, rows):
    with path.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def symbol(node):
    return "{}:{}#{}".format(*node)


def load(folder):
    trial = json.loads((folder / "trial.json").read_bytes())
    path = folder / trial["export"]
    return trial, path, json.loads(path.read_bytes())


def main(base, out, rounds):
    meta = json.loads((base / "metadata.json").read_bytes())
    trials, details = [], []
    for key, info in meta["inputs"].items():
        root = base / "0" / key / "octocode/repo"
        scope, suffix = CLONES[key][1:] if key in CLONES else (key, ".py")
        inputs = {
            str(p.relative_to(root)): sha(p.read_bytes()) for p in (root / scope).rglob("*" + suffix)
        }
        if sha(json.dumps(inputs, sort_keys=True).encode()) != info["sha256"]:
            raise ValueError(f"Source digest mismatch for {key}")
        suites = {}
        if key in CHAINS:
            ids = chain(key)
            suites["chain"] = {(a, b, spec[3]) for a, b, spec in zip(ids, ids[1:], CHAINS[key])}
        if key not in ("rust", "java", "cpp"):
            suites["source"] = references(key, root)
        scores = {}
        for i in range(rounds):
            for tool in TOOLS:
                folder = base / str(i) / key / tool
                trial, _, graph = load(folder)
                if tool == "octocode":
                    pinned = folder / "home/.octocode/cache/pinned-cli" / meta["sha256"]
                    if not pinned.is_file():
                        raise ValueError(f"Native pin not found in {folder}")
                _, edges = normalize(graph, tool)
                partial = (
                    len({n["source_file"] for n in graph["nodes"] if n.get("partial_extraction")})
                    if tool == "graphify"
                    else int(graph["coverage"]["isPartial"])
                )
                files = (
                    {n["id"] for n in graph["files"]}
                    if tool == "octocode"
                    else {n.get("source_file") for n in graph["nodes"] if n.get("source_file")}
                )
                represented = len(files.intersection(inputs))
                trials.append(
                    {
                        "project": key,
                        "round": i + 1,
                        "tool": tool,
                        "ms": trial["ms"],
                        "export_bytes": trial["bytes"],
                        "supplied": info["files"],
                        "represented": represented,
                        "partial": partial,
                        **(json.loads((folder / "build.usage.json").read_bytes())
                           if (folder / "build.usage.json").is_file() else {}),
                    }
                )
                for suite, refs in suites.items():
                    result = {
                        (a, b, line): (int((a, b) in edges), int(line in edges.get((a, b), ())))
                        for a, b, line in refs
                    }
                    scores[suite, tool, i] = result
        for suite, refs in suites.items():
            if not refs:
                raise ValueError(key)
            for a, b, line in sorted(refs):
                row = {
                    "suite": suite,
                    "project": key,
                    "caller": symbol(a),
                    "target": symbol(b),
                    "line": line,
                    "cross": int(a[0] != b[0]),
                }
                for tool in TOOLS:
                    values = [scores[suite, tool, i][a, b, line] for i in range(rounds)]
                    row[tool] = sum(x for x, y in values)
                    row[tool + "_line"] = sum(y for x, y in values)
                details.append(row)
            pairs = {(a, b) for a, b, _ in refs}
            print(key, suite, len(pairs), "pairs", len(refs), "lines")
            for tool in TOOLS:
                results = [scores[suite, tool, i] for i in range(rounds)]
                print(
                    tool,
                    [
                        (
                            len({(a, b) for (a, b, l), (x, y) in r.items() if x}),
                            sum(y for x, y in r.values()),
                        )
                        for r in results
                    ],
                )
    out.mkdir(exist_ok=True)
    save(out / "builds.csv", trials)
    save(out / "calls.csv", details)
    (out / "metadata.json").write_bytes((base / "metadata.json").read_bytes())


if __name__ == "__main__":
    main(Path(sys.argv[1]) / "runs", Path(sys.argv[2]), int(sys.argv[3]))
