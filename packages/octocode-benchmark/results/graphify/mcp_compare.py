"""FastAPI stdio MCP probe. Use a fresh output directory and two frozen CLI/native pairs.

Install requirements.txt plus graphifyy[mcp]==0.9.137, mcp==2.4.1 and tiktoken==0.14.0.
Pass OUT --before-cli FILE --before-pin PIN.json --after-pin PIN.json [--after-cli FILE].
Round zero warms each operation. Time only the first reply to each question. Independently
walk the warmup continuations to check coverage. Preserve raw replies locally in OUT.
"""

import argparse
import ast
import contextlib
from collections import Counter, defaultdict
import csv
import json
import math
import os
import re
import statistics
import subprocess
import sys
import time
from importlib.metadata import version
from pathlib import Path

import tiktoken
from graphify.benchmark import _SAMPLE_QUESTIONS

from build import CLI, build, environment, sha, sources


TARGET = "solve_dependencies"
OCTO_ID = f"fastapi/dependencies/utils.py#{TARGET}"
GF_ID = f"fastapi_dependencies_utils_{TARGET}"
BUDGET = 2000


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def checked_pin(path):
    pin = json.loads(path.read_bytes())
    if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
        raise ValueError("Native pin differs from its receipt")
    return pin


def package_hash(cli):
    root = cli.parents[1]
    paths = [cli, root / "package.json", *sorted((root / "dist").rglob("*.js"))]
    return sha(compact({str(p.relative_to(root)): sha(p.read_bytes()) for p in paths}).encode())


def call_sites(files):
    """Direct-name sites only. This verifies line evidence, not the identity of each caller."""
    return {
        (path, node.lineno)
        for path, data in files.items()
        for node in ast.walk(ast.parse(data, path))
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == TARGET
    }


@contextlib.contextmanager
def server(folder, pin, cli, graph, *, env=None, usage=None):
    command = (
        ["node", cli, "mcp"] if cli else
        [sys.executable, "-B", "-c", "from graphify.serve import serve; import sys; serve(sys.argv[1])", graph]
    )
    if usage is not None and sys.platform == "darwin":
        command = ["/usr/bin/time", "-l", *command]
    with (folder / "mcp.err").open("w") as errors:
        start = time.perf_counter_ns()
        proc = subprocess.Popen(command, cwd=folder / "repo", env=environment(folder, pin) if env is None else env,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors, text=True)
        seq = 0

        def send(method, params, notify=False):
            nonlocal seq
            seq += 1
            request = dict(jsonrpc="2.0", method=method, params=params)
            if not notify:
                request["id"] = seq
            payload = compact(request)
            begin = time.perf_counter_ns()
            proc.stdin.write(payload + "\n")
            proc.stdin.flush()
            if notify:
                return
            for line in proc.stdout:
                reply = json.loads(line)
                if reply.get("id") != seq:
                    continue
                ms = (time.perf_counter_ns() - begin) / 1e6
                if "error" in reply or reply["result"].get("isError"):
                    raise RuntimeError(reply)
                return reply["result"], round(ms, 3)
            raise RuntimeError(f"Unexpected EOF. Inspect {errors.name}")

        try:
            send("initialize", dict(protocolVersion="2025-06-18", capabilities={},
                                    clientInfo=dict(name="graph-bench", version="1")))
            send("notifications/initialized", {}, notify=True)
            tools, _ = send("tools/list", {})
            if not any(t["name"] == "query_graph" for t in tools["tools"]):
                raise RuntimeError("Missing query_graph")
            yield send, round((time.perf_counter_ns() - start) / 1e6, 3)
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.terminate()
                proc.wait()
            proc.stdout.close()
            if usage is not None:
                usage["exit"] = proc.returncode
                if sys.platform == "darwin":
                    stats = (folder / "mcp.err").read_text()
                    cpu = re.search(r"real\s+([0-9.]+) user\s+([0-9.]+) sys", stats)
                    rss = re.search(r"(\d+)\s+maximum resident set size", stats)
                    if cpu and rss:
                        usage.update(user_s=float(cpu[1]), system_s=float(cpu[2]), max_rss_bytes=int(rss[1]))


def questions():
    return {**{f"q{i}": q for i, q in enumerate(_SAMPLE_QUESTIONS, 1)},
            "lookup": TARGET, "about": TARGET, "callers": TARGET}


def request(arm, task, graph):
    question = questions()[task]
    if arm == "graphify":
        if task == "about":
            return "get_node", dict(node_id=GF_ID)
        if task == "callers":
            return "get_neighbors", dict(node_id=GF_ID, relation_filter="calls")
        return "query_graph", dict(question=question, depth=1 if task == "lookup" else 3, token_budget=BUDGET)
    operation = f"{task} {OCTO_ID}" if task in ("about", "callers") else f"search {question}"
    mode = " --discovery" if arm == "discovery" else ""
    return "query_graph", dict(result=str(graph.parent), query=f"{operation}{mode} --tokens {BUDGET}")


def measure(args):
    out = args.out.resolve()
    out.mkdir(parents=True)
    os.environ.setdefault("TIKTOKEN_CACHE_DIR", str(out / "tokenizer"))
    enc = tiktoken.get_encoding("o200k_base")
    files = sources("fastapi")
    digest = sha(json.dumps({p: sha(v) for p, v in files.items()}, sort_keys=True).encode())
    expected = json.loads(Path(__file__).with_name("metadata.json").read_bytes())["inputs"]["fastapi"]
    if expected != dict(files=len(files), sha256=digest):
        raise ValueError("FastAPI inputs differ from the baseline")
    sites = call_sites(files)
    pins = {"before": checked_pin(args.before_pin), "after": checked_pin(args.after_pin)}
    pins["graphify"] = pins["before"]
    clis = {"before": args.before_cli.resolve(), "after": args.after_cli.resolve(), "graphify": None}
    package = {arm: package_hash(cli) for arm, cli in clis.items() if cli}
    meta = dict(package=package, native={k: pins[k]["sha256"] for k in package}, inputs=expected,
                versions={k: version(k) for k in ["mcp", "tiktoken", "graphifyy"]}, prompts=questions())
    folders = {arm: out / sub for arm, sub in zip(clis, "abc")}
    graphs = {}
    for arm, cli in clis.items():
        folder = folders[arm]
        info = build(folder, "octocode" if cli else "graphify", files, pins[arm], cli=cli)
        graphs[arm] = folder / info["export"]
        print("built", arm, info["ms"], flush=True)
    rows = []
    with contextlib.ExitStack() as stack:
        raw = stack.enter_context((out / "raw.jsonl").open("w"))
        meta["server_usage"] = {arm: {} for arm in clis}
        servers = {arm: stack.enter_context(server(folders[arm], pins[arm], cli, graphs[arm],
                                                   usage=meta["server_usage"][arm]))
                   for arm, cli in clis.items()}
        meta["startup_ms"] = {arm: ms for arm, (_, ms) in servers.items()}

        collected = defaultdict(list)
        complete_queries = {}

        def ask(arm, task, trial, page, name, arguments):
            engine = "after" if arm == "discovery" else arm
            reply, ms = servers[engine][0]("tools/call", dict(name=name, arguments=arguments))
            text = "\n".join(c["text"] for c in reply["content"] if c["type"] == "text")
            result = compact(reply)
            data = reply.get("structuredContent", {})
            evidence = data.get("rows", [])
            first = evidence[0] if evidence else {}
            if trial == 0 and arm != "graphify":
                collected[arm, task].extend(evidence)
                if arm == "discovery" and task in questions() and page == 1:
                    complete_queries[task] = data["next"]["full"]
            token = re.search(r"token_budget=(\d+)", text) if "TRUNCATED" in text else None
            more = data.get("next", {}).get("query")
            args_next = None
            if more:
                args_next = dict(arguments, query=more)
            elif token and arm == "graphify":
                args_next = dict(arguments, token_budget=int(token[1]))
            elif data.get("pagination", {}).get("hasMore") or "TRUNCATED" in text:
                raise ValueError("Missing continuation")
            ident = dict(arm=arm, task=task, trial=trial, page=page)
            row = dict(**ident, ms=ms, load1=os.getloadavg()[0], evidence_rows=len(evidence),
                       text_tokens=len(enc.encode_ordinary(text)),
                       structured_tokens=len(enc.encode_ordinary(compact(data))) if data else 0,
                       cursor_tokens=len(enc.encode_ordinary(more)) if more else 0,
                       result_tokens=len(enc.encode_ordinary(result)), result_bytes=len(result.encode()),
                       more=int(args_next is not None), oversized=int(data.get("pagination", {}).get("oversized", False)),
                       first=first.get("symbol") or first.get("id") or "",
                       caller_rows="", correct_sites="", extra_sites="")
            if task == "callers":
                pairs = ([(r["loc"]["path"], r["loc"]["line"]) for r in evidence]
                         if arm != "graphify" else
                         [(p, int(n)) for p, n in re.findall(r"<-- .*?at=(\S+):L(\d+)", text)])
                row.update(caller_rows=len(pairs), correct_sites=len(set(pairs) & sites),
                           extra_sites=len(set(pairs) - sites))
            rows.append(row)
            raw.write(compact({**ident, "arguments": arguments, "reply": reply}) + "\n")
            return args_next

        pending = []
        for trial in range(args.repeats + 1):
            for i, task in enumerate(questions()):
                arms = ["before", "after", "graphify"]
                if task not in ("about", "callers"):
                    arms.append("discovery")
                start = (trial + i) % len(arms)
                for arm in arms[start:] + arms[:start]:
                    graph = graphs["after" if arm == "discovery" else arm]
                    name, arguments = request(arm, task, graph)
                    nxt = ask(arm, task, trial, 1, name, arguments)
                    if trial == 0 and nxt:
                        pending.append((arm, task, name, nxt))
            print("trial", trial, flush=True)
        def walk(arm, task, name, nxt, first):
            seen = set()
            while nxt:
                key = compact(nxt)
                if key in seen:
                    raise RuntimeError(f"Continuation loop for {arm}, {task}")
                seen.add(key)
                nxt = ask(arm, task, 0, len(seen) + first - 1, name, nxt)

        for arm, task, name, nxt in pending:
            walk(arm, task, name, nxt, 2)

        # Optional follow-ups are separate tasks. They cannot improve first-reply latency or coverage.
        def follow(task, query):
            walk("discovery", task, "query_graph", dict(result=str(graphs["after"].parent), query=query), 1)
            return collected["discovery", task]

        expected_tasks = {task for task in questions() if task not in ("callers", "about")}
        if set(complete_queries) != expected_tasks:
            raise ValueError("Incomplete discovery coverage")
        if collected["before", "callers"] != collected["after", "callers"]:
            raise ValueError("Changed caller evidence")
        for task, query in complete_queries.items():
            expected_rows = collected["after", task]

            def identities(arm):
                return Counter((r.get("symbol"), r.get("id"), compact(r.get("loc")))
                               for r in collected[arm, task])

            if identities("before") != identities("after"):
                raise ValueError(f"{task}: ranking added or removed a source location")
            if collected["before", task] != expected_rows:
                raise ValueError(f"{task}: changed ordered row content despite equal source locations")
            if follow("full_" + task, query) != expected_rows:
                raise ValueError(f"{task}: full continuation did not reproduce all candidate rows")
            for lead in collected["discovery", task]:
                detail = follow(f"detail_{task}_{lead['rank']}", lead["detail"])
                if len(detail) != 1:
                    raise ValueError(f"{task}: expected one declaration")
                original = expected_rows[lead["rank"] - 1]
                for key in ("id", "symbol", "kind", "loc", "params", "returns", "callSites", "exported"):
                    if detail[0].get(key) != original.get(key):
                        raise ValueError(f"{task}: detail differs from candidate at {key}")
            print(task, len(expected_rows), "full and exact details verified", flush=True)

    if any(package_hash(clis[arm]) != digest for arm, digest in package.items()):
        raise ValueError("Graph package changed during the run")
    meta["caller_sites"] = sorted(sites)
    (out / "mcp-metadata.json").write_text(json.dumps(meta, indent=2) + "\n")
    with (out / "mcp.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    for arm in ("before", "after", "discovery", "graphify"):
        prompts = [r for r in rows if r["arm"] == arm and r["task"].startswith("q")]
        warm = [r for r in prompts if r["trial"] > 0]
        times = sorted(r["ms"] for r in warm)
        print(arm, dict(median_ms=statistics.median(times), p95_ms=times[math.ceil(.95 * len(times)) - 1],
                        text_tokens=statistics.mean(r["text_tokens"] for r in warm),
                        result_tokens=statistics.mean(r["result_tokens"] for r in warm),
                        pages=sum(1 for r in prompts if r["trial"] == 0)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--before-cli", required=True, type=Path)
    parser.add_argument("--before-pin", required=True, type=Path)
    parser.add_argument("--after-cli", type=Path, default=CLI)
    parser.add_argument("--after-pin", required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=5)
    opts = parser.parse_args()
    if opts.repeats < 1:
        parser.error("--repeats must be positive")
    measure(opts)
