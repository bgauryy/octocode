"""macOS paired first-use probe. Requires the MCP extras used by mcp_compare.py.

Each pair gets a pristine home, then a second empty repository in the same home.
Supply --{before,after}-installed-cli only for an actual packed installation.
Before may be uninstrumented. After must emit the graph runtime spans.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

from build import CLI, environment, sha
from inventory import delta, snapshot
from mcp_compare import checked_pin, package_hash, server
from phases import list_start, spans
from query import graphify_answer
from score import normalize, save

SOURCE = b"def leaf(): return 1\ndef entry(): return leaf()\n"
PAIR = (("entry.py", 2, "entry"), ("entry.py", 1, "leaf"))
OBSERVER = Path(__file__).with_name("startup-observer.mjs").resolve()
GRAPHIFY = Path(sys.executable).with_name("graphify")


def verify_image(image, digest):
    with image.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError("Executed image differs from pin")


def installed_image(cli, pin):
    code = """import {resolveInstalledNativeBin} from '@octocodeai/octocode-mcp/native';
              process.stdout.write(resolveInstalledNativeBin());"""
    path = subprocess.check_output(["node", "--input-type=module", "-e", code],
                                   cwd=cli.parents[1], env={"PATH": os.environ["PATH"]}, text=True)
    image = Path(path).resolve(strict=True)
    if (image.parents[2].name != "node_modules" or image.parents[1].name != "@octocodeai"
            or not image.parent.name.startswith("octocode-native-")):
        raise ValueError("Installed cell resolved outside a platform package")
    verify_image(image, pin["sha256"])
    return image


def observe(stderr, image, private):
    observed = re.findall(r"^graph-probe ([a-f0-9]{64}) ([01])$", stderr, re.M)
    expected = sha(os.fsencode(image.resolve(strict=True)))
    selected = [int(schema) for path, schema in observed if path == expected]
    if not selected or (private.exists() and image != private):
        raise ValueError("Did not observe the expected installed or private image")
    return len(selected), sum(selected)


def timed(folder, cmd, env, phase):
    start = time.perf_counter_ns()
    result = subprocess.run(["/usr/bin/time", "-l", *cmd], check=False, cwd=folder / "repo",
                            env=env, capture_output=True)
    ms = (time.perf_counter_ns() - start) / 1e6
    (folder / f"{phase}.out").write_bytes(result.stdout)
    (folder / f"{phase}.err").write_bytes(result.stderr)
    result.check_returncode()
    stderr = result.stderr.decode()
    user, system = re.search(r"real\s+([0-9.]+) user\s+([0-9.]+) sys", stderr).groups()
    rss = re.search(r"(\d+)\s+maximum resident set size", stderr)[1]
    return dict(ms=round(ms, 3), user_s=user, system_s=system, max_rss_bytes=rss,
                stdout_bytes=len(result.stdout)), result.stdout, stderr


def check_callers(data):
    if (not data.get("ok") or data.get("next", {}).get("query") or data.get("pagination", {}).get("hasMore")
            or [(r["symbol"], r["loc"]["line"]) for r in data["rows"]] != [("entry.py#entry", 2)]):
        raise ValueError("Saved query changed the caller or requires another page")


def query_mcp(folder, pin, cli, graph, env):
    request = (dict(name="query_graph", arguments=dict(result=str(graph.parent), query="callers entry.py#leaf"))
               if cli else dict(name="get_neighbors", arguments=dict(node_id="entry_leaf", relation_filter="calls")))
    with server(folder, pin, cli, graph, env=env) as (send, start_ms):
        timings = {"mcp_start_ms": start_ms}
        for state in ("first", "warm"):
            reply, ms = send("tools/call", request)
            if cli:
                check_callers(reply["structuredContent"])
            else:
                text = "\n".join(c["text"] for c in reply["content"] if c["type"] == "text")
                if "at=entry.py:L2" not in text or "TRUNCATED" in text:
                    raise ValueError("Graphify MCP missed the caller")
            timings[f"mcp_{state}_ms"] = ms
        return timings


def sample(base, index, home, arm, branch, cli, pin, installed, traces, files):
    folder = base / arm / branch / str(home) / str(index)
    repo = folder / "repo"
    shared = folder.parent / "home"
    temp = folder.parent / "temp"
    fresh = not shared.exists()
    shared.mkdir(parents=True, exist_ok=True)
    temp.mkdir(exist_ok=True)
    for sub in ["repo/.git/objects", "repo/.git/refs"]:
        (folder / sub).mkdir(parents=True)
    (repo / ".git/HEAD").write_text("ref: refs/heads/main\n")
    (repo / "entry.py").write_bytes(SOURCE)
    env = environment(folder.parent, pin)
    if branch != "override":
        del env["OCTOCODE_NATIVE_BIN"], env["NODE_ENV"]
    if cli:
        env["OCTOCODE_GRAPH_TRACE"] = "1"
    cmd = ["node", "--import", OBSERVER, cli] if cli else [GRAPHIFY]
    private = shared / ".octocode/cache/pinned-cli" / pin["sha256"]
    image = installed or private
    graph = repo / "graphify-out/graph.json"
    for phase in ("build", "noop", "query"):
        ident = dict(root=index, home=home, first_use=int(fresh and phase == "build"),
                     arm=arm, branch=branch, phase=phase)
        if cli:
            args = {"build": ["build_graph", "--path", ".", "--lsp", "off"],
                    "noop": ["refresh_graph", "--result", graph.parent],
                    "query": ["query_graph", "--result", graph.parent, "--query", "callers entry.py#leaf"]}[phase]
            command = [*cmd, *args, "--json"]
        else:
            command = [*cmd, "callers", "entry.py:leaf"] if phase == "query" else [*cmd, "update", "."]
        before = snapshot(repo, shared, temp)
        load = os.getloadavg()[0]
        stats, output, stderr = timed(folder, command, env, phase)
        files.append(dict(**ident, **delta(before, snapshot(repo, shared, temp))))
        prelist = hits = children = schemas = limits = ""
        mcp = dict(mcp_start_ms="", mcp_first_ms="", mcp_warm_ms="")
        entries = []
        if cli:
            info = json.loads(output)
            entries = spans(stderr, stats["ms"], branch, pin["sha256"],
                            required=phase == "build" and arm == "after")
            traces.extend(dict(**ident, span=e["phase"], start_ms=e["startMs"], duration_ms=e["durationMs"],
                               operation=e.get("operation", ""), bytes=e.get("bytes", ""), hit=e.get("hit", ""))
                          for e in entries)
            if phase == "build":
                graph = Path(info["out"]) / "data.json"
                events = (graph.parent / "events.jsonl").read_text().splitlines()
                prelist = list_start(map(json.loads, events), stats["ms"])
                hits = info["cache"]["chunks"]["hit"]
                if hits or info["lsp"] != "off":
                    raise ValueError("Expected a clean build with LSP disabled")
                children, schemas = observe(stderr, image, private)
                if fresh:
                    verify_image(image, pin["sha256"])
                cache, = (private.parent / "contracts").glob("*.json")
                limits = sha(cache.read_bytes())
            elif phase == "noop":
                if Path(info["result"]) != graph.parent or any(info[k] for k in ("changed", "added", "removed", "chunks")):
                    raise ValueError("Unchanged refresh did work")
            else:
                check_callers(info)
        data = json.loads(graph.read_bytes())
        _, edges = normalize(data, "octocode" if cli else "graphify")
        if edges.get(PAIR) != {2} or (repo / "entry.py").read_bytes() != SOURCE:
            raise ValueError("Saved graph lost the entry-to-leaf witness")
        if phase == "query":
            if not cli and not graphify_answer(output, PAIR, edges, "callers", 1, 0):
                raise ValueError("Graphify CLI missed the caller")
            mcp = query_mcp(folder, pin, cli, graph, env)
        yield dict(**ident, **stats, load_1m=load, list_start_ms=prelist, chunk_hits=hits, **mcp,
                   native_calls=children, schema_calls=schemas, limits_sha256=limits,
                   copies=sum(e["phase"] == "copyDigest" for e in entries) if entries else "",
                   spans=len(entries), export_bytes=graph.stat().st_size)


def main(args):
    out = args.out.resolve()
    out.mkdir(parents=True)
    rows, traces, files, failures = [], [], [], []
    arms = []
    meta = dict(source=sha(SOURCE), pairs=args.pairs)
    for name in ["before", "after"]:
        cli = getattr(args, name + "_cli").resolve()
        pin = checked_pin(getattr(args, name + "_pin"))
        arms.append((name, "override", cli, pin, None))
        meta[name] = dict(package=package_hash(cli), native=pin["sha256"], installed="unavailable")
        installed = getattr(args, name + "_installed_cli")
        if installed:
            installed = installed.resolve()
            image = installed_image(installed, pin)
            arms.append((name, "installed", installed, pin, image))
            meta[name]["installed"] = package_hash(installed)
    arms.append(("graphify", "graphify", None, pin, None))
    (out / "startup-metadata.json").write_text(json.dumps(meta, indent=2) + "\n")
    for home in range(args.pairs):
        order = arms if home % 2 == 0 else arms[::-1]
        for index in [home * 2, home * 2 + 1]:
            for arm in order:
                try:
                    for row in sample(out, index, home, *arm, traces, files):
                        rows.append(row)
                        print(index, *arm[:2], row["phase"], row["ms"], flush=True)
                except Exception as error:
                    failures.append(dict(root=index, home=home, arm=arm[0], branch=arm[1], error=type(error).__name__))
                    print(index, *arm[:2], error, file=sys.stderr, flush=True)
                for label, records in [("startup", rows), ("spans", traces), ("files", files), ("failures", failures)]:
                    if records:
                        save(out / (label + ".csv"), records)
    if failures:
        raise RuntimeError("Incomplete probe, inspect failures.csv and local trial logs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--before-cli", type=Path, required=True)
    parser.add_argument("--after-cli", type=Path, default=CLI)
    parser.add_argument("--before-installed-cli", type=Path)
    parser.add_argument("--after-installed-cli", type=Path)
    parser.add_argument("--before-pin", type=Path, required=True)
    parser.add_argument("--after-pin", type=Path, required=True)
    parser.add_argument("--pairs", type=int, default=3)
    main(parser.parse_args())
