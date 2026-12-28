"""Count text on the performance fixtures, separately from any timed run."""
import argparse
import csv
import ctypes as ct
import hashlib
import json
from pathlib import Path
import platform
import signal
import subprocess as sp
import shutil
import sys
from unittest.mock import patch

import performance as bench


def compact(obj):
    return json.dumps(obj, separators=(",", ":"), ensure_ascii=False)


def collect(entries, versions, raw, tick):
    token = sp.check_output(["gh", "auth", "token", "--hostname", "github.com"], text=True).strip()
    rpc = bench.rpc
    samples = []

    def observe(process, rid, method, params):
        reply = rpc(process, rid, method, params)
        if rid is None:
            return reply
        _, result = reply
        if method == "initialize":
            state["instructions"] = result.get("instructions", "")
        elif method == "tools/list":
            if result.get("nextCursor"):
                raise ValueError("Incomplete discovery")
            state["tools"] = result["tools"]
            samples.append((arm, workload, "discovery", "", compact(state)))
        elif method == "tools/call":
            text = "\n".join(part["text"] for part in result["content"])
            if not text:
                raise ValueError("Empty text channel")
            samples.append((arm, workload, next(phases), compact(params["arguments"]), text))
        return reply

    # The observer delegates every message, including notifications, to the
    # original transport. The fixture's own verifier still checks every reply.
    with patch.object(bench, "rpc", observe):
        for workload in ("github", "read", "search"):
            for arm, entry in entries.items():
                state = {}
                phases = iter(("first", "repeat"))
                signal.alarm(120)
                try:
                    with bench.private_home() as home:
                        list(bench.mcp(arm, entry, versions[arm], token, raw, tick, home, workload))
                finally:
                    signal.alarm(0)
    for phase in ("first", "repeat"):
        command = bench.gh_command(bench.TAG)
        payload = sp.check_output(command, timeout=60)
        bench.validate("gh", payload, raw)
        samples.append(("gh", "github", phase, " ".join(command), payload.decode()))
    if len(samples) != 20:
        raise ValueError("Missing phase")
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("install", type=Path, help="parent of v19, v20 and counters installs")
    parser.add_argument("manifest", type=Path, help="performance.json from these installs")
    args = parser.parse_args()
    root = args.install.resolve()
    meta = json.loads(args.manifest.read_text())
    entries = {"v19": root / "v19/node_modules/octocode-mcp/dist/index.js",
               "v20": root / "v20/node_modules/@octocodeai/octocode-mcp/dist/index.js"}
    suffix = "arm64" if platform.machine() == "arm64" else "x64"
    native = entries["v20"].parents[2] / f"octocode-native-darwin-{suffix}/octocode-mcp"
    for key, path in {**entries, "native": native, "gh": Path(shutil.which("gh")),
                      "node": Path(shutil.which("node"))}.items():
        if bench.digest(path) != meta["sha256"][key]:
            raise ValueError(f"{key} differs from timing manifest")
    raw = sp.check_output(bench.gh_command(bench.COMMIT), timeout=60)
    if hashlib.sha256(raw).hexdigest() != bench.RAW_SHA256:
        raise ValueError("Reference mismatch")
    bench.SCRATCH.mkdir(parents=True, exist_ok=True)
    signal.signal(signal.SIGALRM, bench.timeout)
    ratio = (ct.c_uint32 * 2)()
    if bench.LIB.mach_timebase_info(ct.byref(ratio)):
        raise OSError("mach_timebase_info failed")
    samples = collect(entries, meta["versions"], raw, ratio[0] / ratio[1] / 1e6)
    script = """
    const {encode} = require('gpt-tokenizer/encoding/o200k_base');
    const pkg = require('./node_modules/gpt-tokenizer/package.json');
    if (pkg.version !== '4.1.2') throw Error('Expected gpt-tokenizer@4.1.2');
    const texts = JSON.parse(require('node:fs').readFileSync(0, 'utf8'));
    console.log(JSON.stringify(texts.map(text => encode(text).length)));
    """
    counts = json.loads(sp.check_output(["node", "-e", script], cwd=root / "counters",
                       input=compact([text for row in samples for text in row[3:]]), text=True))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["arm", "fixture", "phase", "requestTokens", "textTokens", "textBytes"])
    for i, (arm, fixture, phase, _, text) in enumerate(samples):
        writer.writerow([arm, fixture, phase, *counts[2*i:2*i+2], len(text.encode())])


if __name__ == "__main__":
    main()
