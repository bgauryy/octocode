"""Sample saved FastAPI MCP searches separately from latency trials (V8 leaf stacks)."""
import argparse
import json
from collections import Counter
from pathlib import Path

from build import environment
from mcp_compare import checked_pin, package_hash, questions, request, server
from score import save

# Leaf-most matching frame owns a sample. No sample can count toward two phases.
PHASES = {
    "load": {"openCachedGraph", "openGraph", "savedDir", "withSearchIndex"},
    "freshness": {"sourceChanges", "withStaleness", "readSidecarBytesOnce"},
    "index": {"searchIndexOf", "buildSearchIndex", "attachSearchIndex", "formsOf"},
    "names": {"nameMatch", "matchForm", "wordPrefixes"},
    "lexical": {"bm25f", "queryTerms", "ranked", "fuse"},
    "sort": {"compareHits", "byImportance", "sort", "ArraySort"},
    "render": {"formatResult", "answer", "declarationRow", "fileRow"},
    "page": {"fitPage", "pageResult", "accountPage", "encode", "deliver", "estimatedTokens"},
    "replay": {"putDerived", "getDerived", "writeAtomic", "freezeReplay", "replayQuery"},
    "serialize": {"structured", "text", "send", "writeMessage"},
}


def summarize(profile):
    nodes = {n["id"]: n for n in profile["nodes"]}
    parent = {child: i for i, n in nodes.items() for child in n.get("children", [])}
    counts = Counter()
    for i in profile["samples"]:
        stack = []
        while i in nodes:
            stack.append(nodes[i]["callFrame"]["functionName"])
            i = parent.get(i)
        if "queryGraph" not in stack and not any(name in stack for name in PHASES["serialize"]):
            continue
        counts[next((phase for f in stack for phase, names in PHASES.items() if f in names), "other")] += 1
    if not counts:
        raise ValueError("No attributed query samples")
    return counts


def main(args):
    rows = []
    metadata = json.loads((args.out / "mcp-metadata.json").read_bytes())
    for arm, sub in [("before", "a"), ("after", "b")]:
        pin = checked_pin(getattr(args, arm + "_pin"))
        cli = getattr(args, arm + "_cli").resolve()
        if package_hash(cli) != metadata["package"][arm] or pin["sha256"] != metadata["native"][arm]:
            raise ValueError("The profiled package must match the replay")
        folder = args.out.resolve() / sub
        graph = Path(json.loads((folder / "build.out").read_bytes())["out"]) / "data.json"
        env = environment(folder, pin)
        env["NODE_OPTIONS"] = '--cpu-prof --cpu-prof-interval=100 --cpu-prof-dir="' + str(folder) + '" --cpu-prof-name=search.cpuprofile'
        profile = folder / "search.cpuprofile"
        profile.unlink(missing_ok=True)
        with server(folder, pin, cli, graph, env=env) as (send, _):
            for trial in range(args.rounds):
                for task in questions():
                    if task in ("about", "callers"):
                        continue
                    name, arguments = request(arm, task, graph)
                    send("tools/call", dict(name=name, arguments=arguments))
        counts = summarize(json.loads(profile.read_bytes()))
        for phase in [*PHASES, "other"]:
            rows.append(dict(arm=arm, rounds=args.rounds, phase=phase, samples=counts[phase], total=counts.total()))
    save(args.out / "profile.csv", rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="Completed mcp_compare.py directory")
    parser.add_argument("--rounds", type=int, default=10)
    for name in ("before", "after"):
        for kind in ("cli", "pin"):
            parser.add_argument(f"--{name}-{kind}", type=Path, required=True)
    main(parser.parse_args())
