"""Build paired, isolated saved graphs. Run from the monorepo root."""

import hashlib
import io
import json
import os
import platform
import re
import subprocess
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
CLI = ROOT / "packages/octocode-graph/bin/octocode-graph.mjs"
REPOS = ROOT / "packages/octocode-benchmark/local/repos"
CLONES = {
    "tsx": ("f3d99c42e905706c1899bd887cfec59f2e92f425", "packages/math/src", ".ts"),
    "python": ("4fab678a0739d54401ccee7eb587553657c9f76e", "django/utils", ".py"),
    "go": ("ea954809ceafceb53ecfa295ab0947753929de9e", "model", ".go"),
    "rust": ("facc6fc47eb2ba13a465a3179f8e34db620561ec", "tokio/src/sync", ".rs"),
    "java": ("4d41665af1b05bad09039b82cb2a1a474a7bceaf", "guava/src/com/google/common/base", ".java"),
    "cpp": ("f422b753cca0143b2c8545df2e1422171a2f9cd5", "include", ".hpp"),
}
WHEELS = {
    "fastapi": ("0.169.1", "36fc8b54417050d6f22dda732c604764e0a433130430019cca8b9ade5ebca995"),
    "requests": ("2.34.2", "2a0d60c172f83ac6ab31e4554906c0f3b3588d37b5cb939b1c061f4907e278e0"),
    "flask": ("3.1.3", "f4bcbefc124291925f1a26446da31a5178f9483862233b23c0c96a20701f670c"),
}
TOOLS = ["octocode", "graphify"]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def sources(key):
    if key in CLONES:
        rev, folder, suffix = CLONES[key]
        git = ["git", "-C", str(REPOS / key)]
        names = subprocess.check_output(git + ["ls-tree", "-r", "--name-only", rev, folder])
        return {
            p: subprocess.check_output(git + ["show", f"{rev}:{p}"])
            for p in names.decode().splitlines()
            if p.endswith(suffix)
        }
    version, digest = WHEELS[key]
    with urllib.request.urlopen(f"https://pypi.org/pypi/{key}/{version}/json", timeout=60) as r:
        url = next(x["url"] for x in json.load(r)["urls"] if x["digests"]["sha256"] == digest)
    with urllib.request.urlopen(url, timeout=60) as r:
        data = r.read()
    if sha(data) != digest:
        raise ValueError(f"Unexpected wheel digest for {key}")
    with zipfile.ZipFile(io.BytesIO(data)) as wheel:
        return {
            p: wheel.read(p)
            for p in wheel.namelist()
            if p.startswith(key + "/") and p.endswith(".py") and ".." not in Path(p).parts
        }


def environment(folder, pin):
    return {
        "PATH": os.environ["PATH"],
        "HOME": str(folder / "home"),
        "TMPDIR": str(folder / "temp"),
        "OCTOCODE_HOME": str(folder / "home/.octocode"),
        "NODE_ENV": "development",
        "OCTOCODE_NATIVE_BIN": pin["path"],
        "PYTHONHASHSEED": "0",
        "OCTOCODE_LANE": "graphify-benchmark",
    }


def run(folder, cmd, pin, log, *, env_root=None):
    timed = sys.platform == "darwin" and cmd[0] != "/usr/bin/time"
    if timed:
        cmd = ["/usr/bin/time", "-l", *cmd]
    load = os.getloadavg()[0]
    start = time.perf_counter_ns()
    result = subprocess.run(
        cmd, check=False, cwd=folder / "repo", env=environment(env_root or folder, pin), capture_output=True
    )
    elapsed = (time.perf_counter_ns() - start) / 1e6
    (folder / f"{log}.out").write_bytes(result.stdout)
    (folder / f"{log}.err").write_bytes(result.stderr)
    usage = dict(load1=load, exit=result.returncode)
    if timed:
        cpu = re.search(rb"real\s+([0-9.]+) user\s+([0-9.]+) sys", result.stderr)
        rss = re.search(rb"(\d+)\s+maximum resident set size", result.stderr)
        if cpu and rss:
            usage.update(user_s=float(cpu[1]), system_s=float(cpu[2]), max_rss_bytes=int(rss[1]))
    (folder / f"{log}.usage.json").write_text(json.dumps(usage))
    result.check_returncode()
    return elapsed, result.stdout


def build(folder, tool, files, pin, *, cli=None):
    repo = folder / "repo"
    for sub in ["home", "temp", "repo/.git/objects", "repo/.git/refs"]:
        (folder / sub).mkdir(parents=True)
    # Empty discovery boundary to block inherited ignore rules. No git writes.
    (repo / ".git/HEAD").write_text("ref: refs/heads/main\n")
    for p, data in files.items():
        (repo / p).parent.mkdir(parents=True, exist_ok=True)
        (repo / p).write_bytes(data)
    if tool == "octocode":
        cmd = ["node", cli or CLI, "build_graph", "--path", ".", "--lsp", "off", "--json"]
    else:
        cmd = [Path(sys.executable).with_name("graphify"), "update", "."]
    ms, output = run(folder, cmd, pin, "build")
    if tool == "octocode":
        info = json.loads(output)
        path = Path(info["out"]) / "data.json"
        if info["cache"]["chunks"]["hit"] or info["lsp"] != "off":
            raise ValueError(info)
    else:
        path = repo / "graphify-out/graph.json"
    graph = json.loads(path.read_bytes())
    if tool == "graphify" and graph["graph"]["graphify_version"] != "0.9.137":
        raise ValueError(graph["graph"])
    if any((repo / p).read_bytes() != data for p, data in files.items()):
        raise ValueError("Input modified")
    return {"ms": round(ms, 3), "export": str(path.relative_to(folder)), "bytes": path.stat().st_size}


def trials(work, rounds, cli, inputs):
    pin = json.loads((work / "pin.json").read_text())
    if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
        raise ValueError("Pin changed")
    base = work / "runs"
    base.mkdir()
    metadata = {
        "native": pin["version"],
        "sha256": pin["sha256"],
        "platform": platform.platform(),
        "python": platform.python_version(),
        "node": subprocess.check_output(["node", "-v"]).decode().strip(),
        "graph": json.loads((cli.parents[1] / "package.json").read_bytes())["version"],
        "revision": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip(),
        "inputs": {},
    }
    for key, files in inputs.items():
        if not files:
            raise ValueError(key)
        digest = sha(json.dumps({p: sha(v) for p, v in files.items()}, sort_keys=True).encode())
        metadata["inputs"][key] = {"files": len(files), "sha256": digest}
    (base / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n")
    for i in range(rounds):
        for j, (key, files) in enumerate(inputs.items()):
            for tool in TOOLS if (i + j) % 2 == 0 else TOOLS[::-1]:
                folder = base / str(i) / key / tool
                result = build(folder, tool, files, pin, cli=cli)
                (folder / "trial.json").write_text(json.dumps(result))
                print(work.name, i, key, tool, result["ms"], flush=True)
            yield i, key


def corpus():
    return {key: sources(key) for key in [*CLONES, *WHEELS]}


def main(work, rounds, cli=CLI):
    for _ in trials(work, rounds, cli, corpus()):
        pass


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), int(sys.argv[2]))
