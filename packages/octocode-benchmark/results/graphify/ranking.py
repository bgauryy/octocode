"""Score the first ten returned source locations on additional, fixed plain-language questions."""

import argparse
import json
import re
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

from build import WHEELS, build, environment, sha, sources
from score import save

# Chosen from source before querying either engine. One acceptable anchor per prompt.
QUESTIONS = {
    "starlette": [
        ("routing.py", 124, "compile_path", "how does routing compile a path pattern"),
        ("requests.py", 303, "is_disconnected", "how do we tell if a client disconnected"),
        ("websockets.py", 183, "send_denial_response", "where do websockets send the denial response"),
        ("concurrency.py", 36, "run_in_threadpool", "how does synchronous work run in the threadpool"),
        ("staticfiles.py", 199, "is_not_modified", "where do static files check if content was modified"),
    ],
    "saleor/checkout": [
        ("checkout_cleaner.py", 103, "validate_checkout_email", "where is the checkout email validated"),
        ("base_calculations.py", 67, "calculate_undiscounted_base_line_total_price",
         "how do we calculate the undiscounted line total"),
        ("tasks.py", 27, "delete_expired_checkouts", "how are expired checkouts deleted"),
        ("actions.py", 80, "_trigger_checkout_sync_webhooks", "where are synchronous checkout webhooks triggered"),
        ("payment_utils.py", 82, "update_checkout_payment_statuses", "what updates payment statuses for a checkout"),
    ],
    "encoding/json": [
        ("decode.go", 103, "Unmarshal", "how does json unmarshal data into a value"),
        ("encode.go", 220, "MarshalIndent", "where do we marshal with indentation"),
        ("indent.go", 16, "HTMLEscape", "how does encoding escape html characters"),
        ("scanner.go", 24, "Valid", "where do we check if json is valid"),
        ("stream.go", 206, "NewEncoder", "how do we create a new encoder"),
    ],
}


def inputs(base):
    WHEELS["starlette"] = ("0.47.3", "89c0778ca62a76b826101e7c709e70680a1699ca7da6b44d38eb0a7e61fe4b51")
    yield "starlette", sources("starlette")
    rev = "85cf5208a1d017db74dc4d1e89c3e5e8d6685513"
    archive = base / "saleor.tgz"
    if not archive.exists():
        url = f"https://codeload.github.com/saleor/saleor/tar.gz/{rev}"
        with urllib.request.urlopen(url, timeout=120) as r:
            archive.write_bytes(r.read())
    if sha(archive.read_bytes()) != "cb8dce3f6b26db4c5f63b7243c0c4a3b17acfb81115b536ecb2fd5274cc318a8":
        raise ValueError("Unexpected Saleor archive")
    with tarfile.open(archive) as f:
        yield "saleor/checkout", {
            m.name.split("/", 1)[1]: f.extractfile(m).read() for m in f
            if m.isfile() and re.fullmatch(r"[^/]+/saleor/checkout/[^/]+\.py", m.name)
        }
    root = Path(subprocess.check_output(["go", "env", "GOROOT"], text=True).strip()) / "src"
    yield "encoding/json", {str(p.relative_to(root)): p.read_bytes()
                            for p in (root / "encoding/json").glob("*.go")
                            if not p.name.endswith("_test.go") and not p.name.startswith("v2_")}


def ranked(folder, graph, cli, pin, prompts):
    if cli is None:
        from graphify.serve import _query_graph_text, _read_graph
        g = _read_graph(str(graph))
        for q in prompts:
            answer = _query_graph_text(g, q, mode="bfs", depth=3, token_budget=16384)
            yield [(p, int(n) if n.isdigit() else 0) for p, n in
                   re.findall(r"^NODE .*?\[src=(\S*) loc=L?([^ ]*) community=", answer, re.M)][:10]
    else:
        commands = "".join(f"search {q} --tokens 16384\n" for q in prompts)
        result = subprocess.run(["node", cli, "query", graph.parent, "--stdin", "--json"],
                                input=commands, check=True, cwd=folder / "repo", text=True,
                                env=environment(folder, pin), capture_output=True)
        for line in result.stdout.splitlines():
            reply = json.loads(line)
            if not reply["ok"] or (len(reply["rows"]) < 10 and reply.get("pagination", {}).get("hasMore")):
                raise ValueError(reply["summary"])
            yield [(r["loc"]["path"], r["loc"]["line"]) for r in reply["rows"][:10]]


def main(args):
    base = args.out.resolve()
    base.mkdir(parents=True, exist_ok=True)
    rows = []
    for project, files in inputs(base):
        digest = sha(json.dumps({p: sha(data) for p, data in files.items()}, sort_keys=True).encode())
        questions = QUESTIONS[project]
        for name, line, symbol, _ in questions:
            if symbol + "(" not in files[f"{project}/{name}"].decode().splitlines()[line - 1]:
                raise ValueError(f"Missing declaration for {symbol}")
        for version, cli, receipt in [("before", args.before_cli, args.before_pin),
                                      ("after", args.after_cli, args.after_pin),
                                      ("graphify", None, args.before_pin)]:
            folder = base / project / version
            pin = json.loads(receipt.read_bytes())
            if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
                raise ValueError("Pin mismatch")
            cli = cli.resolve() if cli else None
            if not (folder / "trial.json").exists():
                trial = build(folder, "octocode" if cli else version, files, pin, cli=cli)
                (folder / "trial.json").write_text(json.dumps(dict(trial, inputs=digest, native=pin["sha256"])))
            trial = json.loads((folder / "trial.json").read_bytes())
            if (trial["inputs"], trial["native"]) != (digest, pin["sha256"]):
                raise ValueError("Stale ranking graph")
            prompts = [r[-1] for r in questions] + [r[2] for r in questions]
            results = ranked(folder, folder / trial["export"], cli, pin, prompts)
            for i, (q, locations) in enumerate(zip(prompts, results, strict=True)):
                name, line, symbol, _ = questions[i % len(questions)]
                target = (f"{project}/{name}", line)
                rank = locations.index(target) + 1 if target in locations else 0
                rows.append(dict(project=project, inputs=digest, files=len(files), arm=version,
                                 task="prose" if i < len(questions) else "name", prompt=q,
                                 target=f"{target[0]}:{line}", symbol=symbol, rank=rank,
                                 locations=" ".join(f"{p}:{n}" for p, n in locations)))
            print(project, version, [x["rank"] for x in rows[-len(prompts):]], flush=True)
            save(base / "ranking.csv", rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    for arm in ["before", "after"]:
        for arg in ["cli", "pin"]:
            parser.add_argument(f"--{arm}-{arg}", type=Path, required=True)
    main(parser.parse_args())
