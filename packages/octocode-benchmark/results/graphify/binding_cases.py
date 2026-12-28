"""Verify assignment-target positives and the shadowing negative against both exports."""
import json
import sys
from pathlib import Path

from build import CLI, build, sha
from oracle import python_calls
from score import normalize, save


SOURCE = """def factory(): return {}
def key(): return 'abc'
def read(x): return factory()[key()]
def write(x): factory()[key()] = x
def update(x): factory()[key()] += x
def store(x): x[key()] = factory()
def prop(x): factory().attr = key()
def delete(x): del factory()[key()]
def shadow(x, key): x[key()] = 0"""


def evaluate(work, before_cli, after_cli):
    source = "\n\n".join(line.replace(": ", ":\n    ", 1) for line in SOURCE.splitlines()) + "\n"
    expected = {(caller[2], target[2]): line
                for caller, target, line in python_calls({"example.py": source})}
    for version, cli in [("before", before_cli), ("after", after_cli), ("graphify", None)]:
        root = work / "binding" / version
        tool = "octocode" if cli else "graphify"
        pin = json.loads((work / ("after.json" if version == "after" else "before.json")).read_bytes())
        if sha(Path(pin["path"]).read_bytes()) != pin["sha256"]:
            raise ValueError("Native pin mismatch")
        trial = build(root, tool, {"example.py": source.encode()}, pin, cli=cli)
        _, edges = normalize(json.loads((root / trial["export"]).read_bytes()), tool)
        observed = {(a[2], b[2]): sites for (a, b), sites in edges.items()}
        for caller, target in sorted(set(expected) | {("shadow", "key")} | set(observed)):
            line = expected.get((caller, target))
            sites = observed.get((caller, target), set())
            yield dict(version=version, caller=caller, target=target, expected_line=line,
                       linked=int((caller, target) in observed), lines=" ".join(map(str, sorted(sites))))


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    before = Path(sys.argv[2]).resolve()
    after = Path(sys.argv[3]).resolve() if len(sys.argv) > 3 else CLI
    save(work / "binding.csv", list(evaluate(work, before, after)))
