"""Time GitHub and local workloads on macOS. See docs/GH_CLI_VS_OCTOCODE_V20.md."""
import argparse
import csv
import errno
import ctypes as ct
import hashlib
import itertools
import json
import os
import platform
import shlex
import shutil
import signal
import socket
import subprocess as sp
import sys
import tempfile
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path
from time import perf_counter_ns as now, sleep

ORDERS = tuple(itertools.permutations(("v19", "v20", "gh"))) * 2
COMMIT = "e50df40a1967708b9781486b1c017e48040bceb0"
RAW_SHA256 = "0f96a83840e146e43c0ec96a22ec1f392e0680e6c1226e6f3ba87e0740af850f"
FILE, TAG, TOOL = "LICENSE-MIT", "14.1.0", "ghGetFileContent"
FIELDS = "workload round position arm phase wallMs cpuMs footprintBytes sumPeakBytes processCount"
# Respect a short, private scratch directory linked into a deeply nested release checkout.
SCRATCH = (Path(__file__).resolve().parents[3] / ".octocode/tmp/bench-perf").resolve()
LIB = ct.CDLL(None, use_errno=True)


class Usage(ct.Structure):
    """macOS sys/resource.h, rusage_info_v4, with unused fields grouped."""
    _fields_ = [
        ("uuid", ct.c_uint8 * 16), ("user", ct.c_uint64), ("system", ct.c_uint64),
        ("events", ct.c_uint64 * 5), ("phys", ct.c_uint64), ("times", ct.c_uint64 * 2),
        ("child_user", ct.c_uint64), ("child_system", ct.c_uint64),
        ("io_qos", ct.c_uint64 * 16), ("peak", ct.c_uint64), ("rest", ct.c_uint64 * 6),
    ]


def counters(tree, ms_per_tick):
    ticks = sum(p.user + p.system + p.child_user + p.child_system for p in tree)
    return ticks * ms_per_tick, sum(p.phys for p in tree), sum(p.peak for p in tree), len(tree)


def read_usage(pid):
    usage = Usage()
    if LIB.proc_pid_rusage(pid, 4, ct.byref(usage)):
        return None
    return usage


def snapshot(root, ms_per_tick):
    # Never poll/wait the root before measuring. Even an exited gh has counters
    # until it is reaped. Child CPU transfers to its parent when reaped.
    tree, pending = [], [root]
    while pending:
        pid = pending.pop()
        usage = read_usage(pid)
        # A macOS reading can report less lifetime peak than current usage.
        # Resample the same PID, never clamp the peak or rerun a timed action.
        # The existing per-arm alarm aborts the run if the counters stay invalid.
        if usage is not None and usage.peak < usage.phys:
            print(f"Resampling memory counters: peak={usage.peak}, footprint={usage.phys}", file=sys.stderr, flush=True)
            while usage is not None and usage.peak < usage.phys:
                sleep(0.001)
                usage = read_usage(pid)
        if usage is None:
            if pid == root:
                raise OSError(ct.get_errno(), "Cannot measure process")
            continue  # a transient helper exited between enumeration and sampling
        tree.append(usage)
        size = 8
        while True:
            children = (ct.c_int * size)()
            count = LIB.proc_listchildpids(pid, children, ct.sizeof(children))
            if count < 0:
                raise OSError(ct.get_errno(), "Cannot enumerate children")
            if count < size:
                pending.extend(children[:count])
                break
            size *= 2
    return counters(tree, ms_per_tick)


def validate(arm, result, raw):
    lines = raw.decode().splitlines()
    if arm == "gh":
        ok = result == raw
    elif result.get("isError"):
        ok = False
    elif arm == "v19":
        [row] = result["structuredContent"]["results"]
        [file] = row["data"]["files"]
        ok = (file["path"] == FILE and file["totalLines"] == len(lines)
              and file["content"].encode() == raw.removesuffix(b"\n"))
    else:
        [item] = result["content"]
        data = json.loads(item["text"])["data"]
        expected = [f"{i}:{line}" for i, line in enumerate(lines, 1) if line.strip()]
        ok = (data["commitSha"] == COMMIT and data["totalLines"] == len(lines)
              and data["content"].splitlines() == expected)
    if not ok:
        raise ValueError(f"{arm} failed the pinned file check")


def gh_command(ref):
    return ["gh", "api", f"repos/BurntSushi/ripgrep/contents/{FILE}?ref={ref}",
            "-H", "Accept: application/vnd.github.raw"]


def cli(raw, tick, home=None, token=None):
    env = None if home is None else dict(PATH=os.environ["PATH"], HOME=str(home), GH_TOKEN=token,
                                        GH_CACHE_DIR=str(home / "cache"), TMPDIR=str(home),
                                        OCTOCODE_LANE=os.environ.get("OCTOCODE_LANE", "release-benchmark"))
    for phase in ("first", "repeat"):
        command = gh_command(TAG) + (["--cache", "1h"] if home else [])
        start = now()
        with sp.Popen(command, env=env, stdout=sp.PIPE) as process:
            reply = process.stdout.read()
            wall = now() - start
            cpu, _, peak, count = snapshot(process.pid, tick)
            if process.wait():
                raise RuntimeError("gh api failed")
        validate("gh", reply, raw)
        yield phase, wall / 1e6, cpu, None, peak, count


def rpc(process, rid, method, params):
    request = {"jsonrpc": "2.0", "method": method, "params": params}
    if rid is not None:
        request["id"] = rid
    process.stdin.write(json.dumps(request).encode() + b"\n")
    process.stdin.flush()
    if rid is None:
        return
    for line in process.stdout:
        received = now()
        reply = json.loads(line)
        if "id" not in reply:  # notification
            continue
        if reply["id"] != rid or "error" in reply:
            raise RuntimeError(f"Invalid response to {method} #{rid}")
        return received, reply["result"]
    raise EOFError(f"Missing response to {method} #{rid}")


def drain(home):
    # Never use cache clear here. It can also stop unrelated user servers.
    for path in home.glob(f"octocode-{os.getuid()}/serve-*.sock"):
        with socket.socket(socket.AF_UNIX) as worker:
            worker.settimeout(30)
            worker.connect(str(path))
            worker.sendall(b'{"stop":true,"drain":true}\n')
            with worker.makefile("rb") as stream:
                if not any(json.loads(line).get("stopped") for line in stream):
                    raise RuntimeError("Worker failed to confirm shutdown")


def local_fixture(src):
    src.mkdir()
    for i in range(100):
        lines = [f"const ROW_{j:04} = {1000 * i + j:06};" for j in range(1000)]
        if i % 20 == 0:
            lines[499] = f"const REFERENCE_MATCH_{i:03} = 42;"
        (src / f"file{i:03}.txt").write_text("\n".join(lines) + "\n")


def local_call(arm, workload, src):
    if workload == "search":
        query = (dict(operation="text", path=str(src), searchText="REFERENCE_MATCH_")
                 if arm == "v19" else dict(rgCommand="rg -n REFERENCE_MATCH_ " + shlex.quote(str(src))))
        return "localSearch", query
    bounds = dict(startLine=1, endLine=120)
    path = str(src / "file001.txt")
    if arm == "v19":
        return "localGetFileContent", dict(path=path, **bounds)
    return "localFetch", dict(path=path, ranges=[bounds])


def validate_local(arm, workload, result):
    if result.get("isError"):
        raise ValueError(f"{arm} failed local {workload}")
    if arm == "v19":
        [row] = result["structuredContent"]["results"]
        data = row["data"]
    else:
        [item] = result["content"]
        data = json.loads(item["text"])["data"]
    if workload == "read":
        sep = "→ " if arm == "v19" else ":"
        expected = [f"{j+1}{sep}const ROW_{j:04} = {1000+j:06};" for j in range(120)]
        ok = (Path(data["path"]).name == "file001.txt" and data["totalLines"] == 1000
              and [line.lstrip(" ") for line in data["content"].splitlines()] == expected)
    else:
        expected = [(f"file{i:03}.txt", f"500:const REFERENCE_MATCH_{i:03} = 42;") for i in range(0, 100, 20)]
        found = []
        for file in data["files"]:
            [hit] = file["matches"]
            if arm == "v19":
                [text] = [line for line in hit["value"].splitlines() if "REFERENCE_MATCH_" in line]
                hit = f"{hit['line']}:{text}"
            found.append((Path(file["path"]).name, hit))
        count = data["stats"]["totalOccurrences"] if arm == "v19" else data["matchCount"]
        ok = count == len(expected) and sorted(found) == expected
    if not ok:
        raise ValueError(f"{arm} local {workload} differs from fixture")


def mcp(arm, entry, version, token, raw, tick, home, workload):
    env = dict(PATH=os.environ["PATH"], HOME=str(home), TMPDIR=str(home),
               OCTOCODE_HOME=str(home / ".octocode"), GITHUB_TOKEN=token,
               OCTOCODE_LANE=os.environ.get("OCTOCODE_LANE", "release-benchmark"))
    # A longer socket path would move the private worker into a shared temp root.
    path = home / f"octocode-{os.getuid()}/serve-{'0' * 16}.sock"
    if len(os.fsencode(path)) >= 104:
        raise ValueError("Use a shorter checkout path for the macOS socket")
    query = {"owner": "BurntSushi", "repo": "ripgrep", "path": FILE}
    query.update({"branch": TAG} if arm == "v19" else {"ref": TAG, "view": "content"})
    tool = TOOL
    if workload != "github":
        del env["GITHUB_TOKEN"]
        env["GH_NO_TELEMETRY"] = "1"
        env["ENABLE_LOCAL" if arm == "v19" else "OCTOCODE_ENABLE_LOCAL"] = "true"
        src = home / "src"
        local_fixture(src)
        tool, query = local_call(arm, workload, src)
    call = {"name": tool, "arguments": {"queries": [query]}}
    start = now()
    with sp.Popen(["node", entry], cwd=home, env=env, stdin=sp.PIPE,
                  stdout=sp.PIPE, stderr=sp.DEVNULL) as process:
        try:
            _, init = rpc(process, 1, "initialize", {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "performance", "version": "1"},
            })
            rpc(process, None, "notifications/initialized", {})
            end, listing = rpc(process, 2, "tools/list", {})
            cpu, phys, peak, count = snapshot(process.pid, tick)
            if init["serverInfo"]["version"] != version or tool not in [t["name"] for t in listing["tools"]]:
                raise ValueError(f"{arm} unexpected version or missing tool")
            yield "startup", (end - start) / 1e6, cpu, phys, peak, count
            for rid, phase in enumerate(("first", "repeat"), 3):
                start = now()
                end, result = rpc(process, rid, "tools/call", call)
                total, phys, peak, count = snapshot(process.pid, tick)
                if workload == "github":
                    validate(arm, result, raw)
                else:
                    validate_local(arm, workload, result)
                yield phase, (end - start) / 1e6, total - cpu, phys, peak, count
                cpu = total
        finally:
            process.stdin.close()
            try:
                process.wait(timeout=10)
            except sp.TimeoutExpired:
                process.kill()
                process.wait()
                raise
            finally:
                drain(home)
            if process.returncode:
                raise RuntimeError(f"{arm} exited with {process.returncode}")


@contextmanager
def private_home():
    home = Path(tempfile.mkdtemp(prefix="", dir=SCRATCH))
    try:
        yield home
    finally:
        # A detached gh helper may create its device-id after the MCP worker exits.
        # Retry only that cleanup race, without repeating any measurements.
        for attempt in range(5):
            try:
                shutil.rmtree(home)
                break
            except OSError as error:
                if error.errno != errno.ENOTEMPTY or attempt == 4:
                    raise
                sleep(0.1 * 2**attempt)


def trial_plan(baseline, orders):
    pairs = [(baseline, "v20")[::1 if i % 2 == 0 else -1] for i in range(len(orders))]
    remote = ([("github", orders), ("github", [("gh-cache",)] * len(orders))]
              if baseline == "v19" else [("github", pairs)])
    return remote + [("read", pairs), ("search", pairs)]


def benchmark(entries, versions, trials, raw, tick):
    token = sp.check_output(["gh", "auth", "token", "--hostname", "github.com"], text=True).strip()
    rows = []
    for workload, runs in trials:
        for number, order in enumerate(runs, 1):
            for pos, arm in enumerate(order, 1):
                print(f"{workload} round {number}/{len(runs)}  {arm}", flush=True)
                signal.alarm(120)
                try:
                    with private_home() as home:
                        if arm == "gh":
                            phases = cli(raw, tick)
                        elif arm == "gh-cache":
                            phases = cli(raw, tick, home, token)
                        else:
                            phases = mcp(arm, entries[arm], versions[arm], token, raw, tick, home, workload)
                        for phase, wall, cpu, phys, peak, count in phases:
                            if min(cpu, wall, peak, count) <= 0 or phys == 0:
                                raise ValueError(f"Invalid counters for {arm} {phase}")
                            rows.append((workload, number, pos, arm, phase, wall, cpu, phys, peak, count))
                finally:
                    signal.alarm(0)
    return rows


def timeout(*_):
    raise TimeoutError("Benchmark arm exceeded 120 seconds")


def digest(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    baseline_arg = parser.add_mutually_exclusive_group(required=True)
    baseline_arg.add_argument("--v19", type=Path, help="v19 dist/index.js for the three-way comparison")
    baseline_arg.add_argument("--previous-v20", type=Path, help="prior v20 dist/index.js for paired trials")
    parser.add_argument("--v20", type=Path, required=True, help="current v20 dist/index.js")
    parser.add_argument("--out", type=Path, required=True, help="new CSV and sibling JSON manifest")
    parser.add_argument("--pilot", action="store_true", help="one round instead of all 12")
    args = parser.parse_args()
    if platform.system() != "Darwin" or args.out.suffix != ".csv":
        parser.error("Requires macOS and a .csv output")
    manifest = args.out.with_suffix(".json")
    if args.out.exists() or manifest.exists():
        parser.error("Choose a new output path")
    SCRATCH.mkdir(parents=True, exist_ok=True)
    signal.signal(signal.SIGALRM, timeout)
    ratio = (ct.c_uint32 * 2)()
    if LIB.mach_timebase_info(ct.byref(ratio)):
        raise OSError("mach_timebase_info failed")
    baseline = "v19" if args.v19 else "previous"
    entries = {baseline: (args.v19 or args.previous_v20).resolve(), "v20": args.v20.resolve()}
    suffix = "arm64" if platform.machine() == "arm64" else "x64"
    files = dict(entries, gh=Path(shutil.which("gh")), node=Path(shutil.which("node")))
    versions = {}
    # Resolve as the installed launcher does, including hoisted npm packages.
    resolve = "console.log(require('node:module').createRequire(process.argv[1]).resolve(process.argv[2]))"
    for arm, entry in entries.items():
        package = json.loads((entry.parents[1] / "package.json").read_text())["version"]
        if arm == "v19":
            if package != "19.1.0":
                parser.error("Expected v19.1.0")
            versions[arm] = package
            continue
        native = Path(sp.check_output(["node", "-e", resolve, entry,
                      f"@octocodeai/octocode-native-darwin-{suffix}/octocode-mcp"],
                      text=True, timeout=30).strip())
        files["native" if arm == "v20" else "previousNative"] = native
        actual = sp.check_output([native, "--version"], text=True, timeout=30).strip().split()[-1]
        if not actual.startswith("20.") or actual.split("+")[0] != package:
            parser.error(f"Expected matching {arm} v20 launcher and native package")
        versions[arm] = actual
    hashes = {key: digest(path) for key, path in files.items()}
    if hashes["native"] == hashes.get("previousNative"):
        parser.error("Paired measurements require different v20 executables")
    for tool in ("gh", "node"):
        versions[tool] = sp.check_output([tool, "--version"], text=True, timeout=30).splitlines()[0]
    raw = sp.check_output(gh_command(COMMIT), timeout=60)
    if hashlib.sha256(raw).hexdigest() != RAW_SHA256:
        raise ValueError("GitHub reference checksum mismatch")
    orders = ORDERS[:1] if args.pilot else ORDERS
    started = datetime.now(timezone.utc).isoformat(timespec="seconds")
    rows = benchmark(entries, versions, trial_plan(baseline, orders), raw, ratio[0] / ratio[1] / 1e6)
    if any(digest(files[key]) != value for key, value in hashes.items()):
        raise ValueError("An executable changed during measurement")
    with args.out.open("x", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(FIELDS.split())
        writer.writerows(rows)
    reads = sum(w == "github" and arm != "gh-cache" and phase != "startup"
                for w, _, _, arm, phase, *_ in rows)
    cached = sum(arm == "gh-cache" for _, _, _, arm, *_ in rows)
    local = sum(w != "github" and phase != "startup" for w, _, _, _, phase, *_ in rows)
    metadata = dict(started=started, sampler="consistent-rusage", host=platform.platform(), versions=versions, rounds=len(orders),
                    validatedReads=reads, cachedControlReads=cached,
                    validatedLocalCalls=local, commit=COMMIT, machTimebase=list(ratio),
                    sha256=dict(hashes, raw=RAW_SHA256, csv=digest(args.out)))
    manifest.write_text(json.dumps(metadata, indent=2) + "\n")
    print(json.dumps(metadata, indent=2))


if __name__ == "__main__":
    main()
