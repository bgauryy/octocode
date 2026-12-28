"""Replay the six historical chains over the saved graphs, one CLI per request."""

import json
import re
import sys
from pathlib import Path

from build import CLI, TOOLS, run
from oracle import CHAINS, chain
from score import label, load, normalize, save


def octocode_answer(text, ids, op, i, j):
    data = json.loads(text)
    if data.get("next", {}).get("query") or data.get("pagination", {}).get("hasMore"):
        raise ValueError("Paginated answer requires continuation")
    if not data.get("ok"):
        raise ValueError(data)
    rows = data["rows"]
    if op != "chain":
        return any(r.get("symbol") == ids[j] for r in rows)
    steps = {r["symbol"]: r["nextCall"]["target"] for r in rows if r.get("nextCall")}
    current = ids[i]
    for _ in range(abs(j - i)):
        current = steps.get(current)
        if current == ids[j]:
            return True
    return False


def graphify_answer(text, refs, edges, op, i, j):
    # The source grep cross-check is separate from graph evidence.
    lines = text.decode().splitlines()
    if op != "chain":
        a, b = (i, j) if op == "callees" else (j, i)
        if (refs[a], refs[b]) not in edges:
            return False
        for row in lines:
            if row.startswith("rg "):
                break
            m = re.fullmatch(r"(.+?):\d+\s+(.+)", row)
            if m and m[1] == refs[a][0] and label(m[2]) == refs[j][2]:
                return True
        return False
    hops = []
    for row in lines:
        match = re.match(r"(.+?):\d+\s+(\S+) -> (\S+)", row)
        if match:
            hops.append((match[1], label(match[2]), label(match[3])))
    if not 0 < len(hops) <= abs(j - i):
        return False
    # CLI renders names, so require a corresponding walk through exact definitions.
    current = {refs[i]}
    for file, source, target in hops:
        current = {
            b for a, b in edges if a in current and a[0] == file and a[2] == source and b[2] == target
        }
    return refs[j] in current


def projects(trial):
    """Switch each project's leading arm while keeping its tool-order index."""
    entries = list(enumerate(CHAINS))
    if len(entries) % 2 == 0 and trial % 2:
        entries.reverse()
    return entries


def trials(work, out, rounds, cli):
    pin = json.loads((work / "pin.json").read_bytes())
    rows = []
    cases = [("callees", i, i + 1) for i in range(3)] + [("callers", i + 1, i) for i in range(3)]
    cases += [("chain", 0, 2), ("chain", 1, 3), ("chain", 0, 3)]
    for r in range(rounds):
        for k, key in projects(r):
            root = work / "runs" / str(r) / key
            refs = chain(key)
            _, path, graph = load(root / "octocode")
            symbols, _ = normalize(graph, "octocode")
            ids = [next(s for s, n in symbols.items() if n == ref) for ref in refs]
            names = [Path(file).name + ":" + name for file, line, name in refs]
            _, _, graph = load(root / "graphify")
            _, edges = normalize(graph, "graphify")
            for n, (op, i, j) in enumerate(cases):
                params = [i, j] if op == "chain" else [i]
                query = " ".join(
                    ["region" if op == "chain" else op, *[ids[x] for x in params], "--tokens 16384"]
                )
                commands = {
                    "octocode": [
                        "node",
                        cli,
                        "query_graph",
                        "--result",
                        path.parent,
                        "--query",
                        query,
                        "--json",
                    ],
                    "graphify": [
                        Path(sys.executable).with_name("graphify"),
                        op,
                        *[names[x] for x in params],
                    ],
                }
                for tool in TOOLS if (r + k + n) % 2 == 0 else TOOLS[::-1]:
                    ms, text = run(root / tool, commands[tool], pin, f"q{n}")
                    hit = (
                        octocode_answer(text, ids, op, i, j)
                        if tool == "octocode"
                        else graphify_answer(text, refs, edges, op, i, j)
                    )
                    rows.append(
                        {
                            "project": key,
                            "round": r + 1,
                            "op": op,
                            "start": names[i],
                            "expected": names[j],
                            "tool": tool,
                            "hit": int(hit),
                            "ms": round(ms, 3),
                            "stdout_bytes": len(text),
                            **json.loads((root / tool / f"q{n}.usage.json").read_bytes()),
                        }
                    )
            print(r, key, sum(x["hit"] for x in rows[-18:]), flush=True)
            save(out / "queries.csv", rows)
            yield r, key


def main(work, out, rounds, cli=CLI):
    for _ in trials(work, out, rounds, cli):
        pass


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]), int(sys.argv[3]))
