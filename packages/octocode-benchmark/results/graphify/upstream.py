"""Replay the published Graphify microbenchmarks on one isolated FastAPI input."""
import argparse
import json
import os
import subprocess
import sys
import urllib.request
from pathlib import Path

from graphify.benchmark import run_benchmark

from build import sha, sources

REVISION = "1ecd1cd3829bd02332ef0f11e3ea66ded9602560"
SCRIPTS = {
    "bench_extract.py": "29e867a44c354be70ddf35f2a07c52b2e56d4486969a04a7fcc5ef2e9d9dc94e",
    "bench_query_scoring.py": "ea156c08bd19aeedbc16138c2a0e32fa9e069176b9c2f0a6a0ddc100be6e77f9",
}


def replay(out, graph):
    files = sources("fastapi")
    repo = out / "repo"
    for name, content in files.items():
        path = repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    home = out / "home"
    home.mkdir()
    env = dict(PATH=os.environ["PATH"], HOME=str(home), TMPDIR=str(out), PYTHONHASHSEED="0")
    for name, digest in SCRIPTS.items():
        url = f"https://raw.githubusercontent.com/Graphify-Labs/graphify/{REVISION}/tests/{name}"
        with urllib.request.urlopen(url, timeout=60) as response:
            data = response.read()
        if sha(data) != digest:
            raise ValueError(f"Unexpected upstream script content for {name}")
        (out / name).write_bytes(data)
    for label, command in [
        ("extract", ["bench_extract.py", repo]),
        ("synthetic", ["bench_query_scoring.py"]),
        ("scoring", ["bench_query_scoring.py", "--graph", graph, "--query", "what calls extract",
                     "--query", "symbol resolution", "--repeats", "10"]),
    ]:
        with (out / f"{label}.log").open("wb") as output:
            subprocess.run([sys.executable, "-B", *command], cwd=out, check=True,
                           env=env, stdout=output, stderr=subprocess.STDOUT)
    words = sum(len(data.decode().split()) for data in files.values())
    result = run_benchmark(str(graph), corpus_words=words)
    (out / "token.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("graph", type=Path, help="FastAPI graph.json from the Graphify trial")
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    replay(args.out.resolve(), args.graph.resolve(strict=True))
