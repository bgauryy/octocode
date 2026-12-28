"""Closed-world definition pairs. These small precision checks are separate from real projects."""

import json
import sys
from pathlib import Path

from build import TOOLS, build
from score import normalize, save, symbol

# Both translations use the same line numbers and call graph. Each function
# occupies one line. Expect zero local targets for parameters and references.
CASES = [
    ("direct", "", "leaf()", "left", "leaf"),
    ("aliased", "", "other()", "right", "leaf"),
    ("recursive", "n", "recursive(n - 1) if n else 0", "main", "recursive"),
    ("shadow", "leaf", "leaf()", None, None),
    ("shadowAlias", "other", "other()", None, None),
    ("reference", "", "leaf", None, None),
    ("string", "", "'leaf()'", None, None),
    ("viaLocal", "", "direct()", "main", "direct"),
    ("mutualA", "n", "mutualB(n - 1) if n else 0", "main", "mutualB"),
    ("mutualB", "n", "mutualA(n - 1) if n else 0", "main", "mutualA"),
    ("both", "", "leaf() + other()", "left", "leaf"),
]


def fixture(lang):
    def function(name, param, expr):
        if lang == "py":
            return f"def {name}({param}): return {expr}\n"
        if " if n else 0" in expr:
            expr = "n ? " + expr.split(" if ")[0] + " : 0"
        return f"export function {name}({param}) {{ return {expr}; }}\n"

    files = {
        f"{src}.{lang}": function("leaf", "", str(i)).encode() for i, src in enumerate(["left", "right"])
    }
    main = (
        "from left import leaf\nfrom right import leaf as other\n"
        if lang == "py"
        else "import { leaf } from './left';\nimport { leaf as other } from './right';\n"
    )
    name = f"main.{lang}"
    ids = {(Path(file).stem, "leaf"): (file, 1, "leaf") for file in files}
    ids.update({("main", case[0]): (name, i, case[0]) for i, case in enumerate(CASES, 3)})
    expected = set()
    for caller, param, expr, file, target in CASES:
        main += function(caller, param, expr)
        if target:
            expected.add((ids["main", caller], ids[file, target]))
    expected.add((ids["main", "both"], ids["right", "leaf"]))
    files[name] = main.encode()
    return files, expected, set(ids.values())


def main(work, out, cli=None):
    pin = json.loads((work / "pin.json").read_bytes())
    rows = []
    for lang in ["py", "ts"]:
        files, expected, ids = fixture(lang)
        results = {}
        for tool in TOOLS:
            folder = work / "controls" / lang / tool
            result = build(folder, tool, files, pin, cli=cli)
            graph = json.loads((folder / result["export"]).read_bytes())
            _, edges = normalize(graph, tool)
            results[tool] = {(a, b) for a, b in edges if a in ids and b in ids}
        for a, b in sorted(expected.union(*results.values())):
            rows.append(
                {
                    "caller": symbol(a),
                    "target": symbol(b),
                    "expected": int((a, b) in expected),
                    **{t: int((a, b) in results[t]) for t in TOOLS},
                }
            )
    save(out / "controls.csv", rows)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
