"""Sample a single macOS run.mjs round, including its detached workspace servers.

Use a private binary pin so no other round can match its executable path.
Read process names only. Never collect command arguments or environment.
"""

from collections import Counter
import json
from pathlib import Path
import subprocess
import sys

SAMPLE_SECONDS = 0.5


def snapshot(root, binary, seen):
    listing = subprocess.check_output(
        ["ps", "-Ao", "pid=,ppid=,time=,rss=,comm="], text=True
    )
    tree = {}
    for line in listing.splitlines():
        fields = line.split(None, 4)
        if len(fields) == 5:
            tree[int(fields[0])] = fields[1:]

    # A server can outlive its starting parent. Track known descendants
    # until exit and discover detached servers by this round's unique pin.
    group = {
        pid for pid, (parent, _, _, name) in tree.items()
        if int(parent) == root or name == binary or pid in seen
    }
    while True:
        new = {pid for pid, row in tree.items() if int(row[0]) in group} - group
        if not new:
            break
        group.update(new)

    rss = Counter()
    counts = Counter()
    for pid in group:
        _, clock, size, command = tree[pid]
        name = Path(command).name.strip("()")
        components = reversed(clock.split(":"))
        seconds = sum(float(value) * 60**i for i, value in enumerate(components))
        # An exiting process may report zero. Preserve its largest reading.
        if pid not in seen or seconds > seen[pid][1]:
            seen[pid] = (name, seconds)
        rss[name] += int(size)
        counts[name] += 1
    rss["total"] = sum(rss.values())
    return rss, counts


def measure(output, command):
    binary = str(Path(command[2]).resolve(strict=True))
    peak = Counter()
    counts = Counter()
    seen = {}
    samples = 0
    with subprocess.Popen(command) as driver:
        while driver.poll() is None:
            rss, current = snapshot(driver.pid, binary, seen)
            peak |= rss
            counts |= current
            samples += 1
            try:
                driver.wait(timeout=SAMPLE_SECONDS)
            except subprocess.TimeoutExpired:
                pass
        if driver.returncode:
            return driver.returncode
    if not peak["total"]:
        raise RuntimeError("No client processes observed")
    cpu = Counter()
    for name, seconds in seen.values():
        cpu[name] += seconds
    result = dict(samples=samples, peakKiB=peak, counts=counts, cpu=cpu)
    Path(output).write_text(json.dumps(result, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    if len(sys.argv) < 7 or Path(sys.argv[3]).name != "run.mjs":
        sys.exit("Usage: python3 measure.py metrics.json node run.mjs <pin> <workload> <load> ...")
    sys.exit(measure(sys.argv[1], sys.argv[2:]))
