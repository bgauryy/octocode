"""Graph footprint. Count logical paths, deduplicate blocks and writes by device and inode.

Written bytes count retained new identities and growth (including append-only logs).
They are a lower bound on data produced, not I/O counters. APFS clones with different
inodes can still share extents. Only output trees enter snapshots, never input files.
"""
import stat
from pathlib import Path

BUCKETS = ("current", "previous", "chunk", "index", "event", "doc", "native",
           "image", "cache", "other", "temporary")


def bucket(root, path):
    if root == "temporary":
        return root
    if root == "home":
        if "pinned-cli" in path.parts:
            return "image"
        if "graph.bin" == path.name or "graph" in path.parts:
            return "native"
        return "cache"
    if path.parts[0] == "graph":
        return "native"
    if "chunks" in path.parts:
        return "chunk"
    if path.name in ("data.json", "graph.json"):
        return "current"
    if path.name == "previous.json":
        return "previous"
    if path.name == "events.jsonl":
        return "event"
    if path.name == "listing.json" or "index" in path.name or "search" in path.name:
        return "index"
    if path.suffix in (".md", ".html", ".svg", ".txt") or "wiki" in path.parts:
        return "doc"
    return "other"


def snapshot(repo: Path, home: Path, temp: Path):
    files = {}
    for scope, root in (("octocode", repo / ".octocode"), ("graphify", repo / "graphify-out"),
                        ("home", home), ("temporary", temp)):
        for file in root.rglob("*"):
            try:
                info = file.lstat()
            except FileNotFoundError:
                continue  # A transient file can disappear during sampling.
            if stat.S_ISREG(info.st_mode):
                path = file.relative_to(root)
                files[scope, path] = (bucket(scope, path), (info.st_dev, info.st_ino),
                                      info.st_size, info.st_blocks * 512)
    return files


def delta(before, after):
    result = {f"{kind}_{unit}": 0 for kind in (*BUCKETS, "total")
              for unit in ("bytes", "allocated", "written", "created", "removed")}
    prior = {identity: size for _, identity, size, _ in before.values()}
    seen = set()
    # Attribute shared storage to the current export, even when previous is a hard link.
    for path, (kind, identity, size, allocated) in sorted(after.items(), key=lambda row: row[1][0]):
        result[f"{kind}_bytes"] += size
        result[f"{kind}_created"] += int(path not in before or before[path][1] != identity)
        if identity not in seen:
            seen.add(identity)
            result[f"{kind}_allocated"] += allocated
            result[f"{kind}_written"] += max(0, size - prior.get(identity, 0))
    for path, (kind, identity, _, _) in before.items():
        result[f"{kind}_removed"] += int(path not in after or after[path][1] != identity)
    for unit in ("bytes", "allocated", "written", "created", "removed"):
        result[f"total_{unit}"] = sum(result[f"{kind}_{unit}"] for kind in BUCKETS)
    return result
