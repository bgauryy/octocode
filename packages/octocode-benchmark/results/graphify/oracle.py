"""Reference calls derived only from source, including the original six chains."""

import ast
import importlib.util
import json
import subprocess
import symtable
from collections import defaultdict
from pathlib import Path

from build import CLONES

# Relative file, definition line, name, outgoing call line (zero for endpoint).
CHAINS = {
    "tsx": [
        ("curve.ts", 394, "curveOffsetPoints", 405),
        ("vector.ts", 147, "vectorNormalize", 148),
        ("vector.ts", 137, "vectorMagnitude", 138),
        ("vector.ts", 127, "vectorMagnitudeSq", 0),
    ],
    "python": [
        ("html.py", 100, "json_script", 117),
        ("html.py", 135, "format_html", 144),
        ("html.py", 120, "conditional_escape", 132),
        ("html.py", 53, "escape", 0),
    ],
    "go": [
        ("labels/matcher.go", 73, "MustNewMatcher", 74),
        ("labels/matcher.go", 56, "NewMatcher", 63),
        ("labels/regexp.go", 56, "NewFastRegexMatcher", 61),
        ("labels/regexp.go", 361, "optimizeAlternatingLiterals", 0),
    ],
    "rust": [
        ("semaphore.rs", 568, "add_permits", 569),
        ("batch_semaphore.rs", 231, "release", 237),
        ("batch_semaphore.rs", 306, "add_permits_locked", 316),
        ("batch_semaphore.rs", 551, "assign_permits", 0),
    ],
    "java": [
        ("Preconditions.java", 1523, "checkPositionIndexes", 1526),
        ("Preconditions.java", 1530, "badPositionIndexes", 1532),
        ("Preconditions.java", 1501, "badPositionIndex", 1503),
        ("Strings.java", 265, "lenientFormat", 0),
    ],
    "cpp": [
        ("nlohmann/detail/input/lexer.hpp", line, name, site)
        for line, name, site in [
            (2150, "scan", 2160),
            (2123, "skip_whitespace", 2145),
            (1866, "get_ignoring_pending_unget", 1873),
            (1835, "track_after_read", 0),
        ]
    ],
}


def chain(key):
    return [(CLONES[key][1] + "/" + file, line, name) for file, line, name, _ in CHAINS[key]]


FUNCTION = (ast.FunctionDef, ast.AsyncFunctionDef)


def body_calls(node):
    if isinstance(
        node,
        (*FUNCTION, ast.ClassDef, ast.Lambda, ast.ListComp, ast.DictComp, ast.SetComp, ast.GeneratorExp),
    ):
        return
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
        yield node.func
    for child in ast.iter_child_nodes(node):
        yield from body_calls(child)


def python_calls(files):
    """Resolve unambiguous module-level functions and direct from-imports."""
    bindings = defaultdict(list)
    callers = []
    for path, text in files.items():
        module = path[:-3].replace("/", ".").removesuffix(".__init__")
        package = module if path.endswith("/__init__.py") else module.rpartition(".")[0]
        tree = ast.parse(text, path)
        table = symtable.symtable(text, path, "exec")
        for decl in tree.body:
            if isinstance(decl, FUNCTION):
                bindings[module, decl.name].append((path, decl.lineno, decl.name))
            if isinstance(decl, ast.ImportFrom):
                src = importlib.util.resolve_name("." * decl.level + (decl.module or ""), package)
                for alias in decl.names:
                    bindings[module, alias.asname or alias.name].append((src, alias.name))
            if isinstance(decl, ast.ClassDef):
                scope = next(
                    t
                    for t in table.get_children()
                    if t.get_lineno() == decl.lineno and t.get_name() == decl.name
                )
                body = decl.body
            else:
                scope, body = table, [decl]
            for fn in body:
                if not isinstance(fn, FUNCTION):
                    continue
                local = next(
                    t
                    for t in scope.get_children()
                    if t.get_lineno() == fn.lineno and t.get_name() == fn.name
                )
                for stmt in fn.body:
                    for call in body_calls(stmt):
                        if local.lookup(call.id).is_global():
                            callers.append(((path, fn.lineno, fn.name), call.lineno, (module, call.id)))
        for sym in table.get_symbols():
            name = sym.get_name()
            choices = bindings[module, name]
            if len(choices) == 1 and len(choices[0]) == 2 and sym.is_assigned():
                choices.clear()
    for source, line, key in callers:
        choices = bindings[key]
        if len(choices) == 1 and len(choices[0]) == 2:
            choices = bindings[choices[0]]
        if len(choices) == 1 and len(choices[0]) == 3:
            yield source, choices[0], line


def references(key, root):
    if key in ("tsx", "go"):
        cmd = (
            ["node", Path(__file__).with_name("oracle.mjs")]
            if key == "tsx"
            else ["go", "run", Path(__file__).with_name("oracle.go")]
        )
        output = subprocess.check_output([*cmd, root])
        return {(tuple(a), tuple(b), line) for a, b, line in json.loads(output)}
    folder = "django" if key == "python" else key
    return set(
        python_calls({str(p.relative_to(root)): p.read_text() for p in (root / folder).rglob("*.py")})
    )
