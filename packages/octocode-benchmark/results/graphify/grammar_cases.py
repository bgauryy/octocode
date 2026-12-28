"""Static snippets only. Score direct calls separately from stubs and non-code relations."""

from build import build
from score import normalize
import gzip
import json

JS = "function leaf(){return 1}\nfunction entry(){return leaf()}"
JSX = "function leaf(){return 1}\nfunction entry(){return <b>{leaf()}</b>}"
C = "int leaf(void){return 1;}\nint entry(void){return leaf();}"
SCALA = "object Demo {\n def leaf(): Int = 1\n def entry(): Int = leaf()\n}"
TEMPLATES = {
    "ts mts cts": "function leaf(): number {return 1;}\nfunction entry(): number {return leaf();}",
    "tsx jsx": JSX,
    "js mjs cjs": JS,
    "py": "def leaf(): return 1\ndef entry(): return leaf()",
    "pyi": "def leaf() -> int: ...\ndef entry() -> int: ...",
    "go": "package probe\nfunc leaf() int {return 1}\nfunc entry() int {return leaf()}",
    "rs": "fn leaf() -> i32 {1}\nfn entry() -> i32 {leaf()}",
    "java cs": "class Demo {\n static int leaf() {return 1;}\n static int entry(){return leaf();}\n}",
    "c h": C,
    "asm assembly s": ".text\nleaf:\n ret\nentry:\n call leaf\n ret",
    "scala sc": SCALA,
    "sbt": "def leaf(): Int = 1\ndef entry(): Int = leaf()",
    "cpp hpp cc cxx hh hxx inl ipp tpp cppm ixx": "int leaf(){return 1;}\nint entry(){return leaf();}",
    "cu cuh": "__device__ int leaf(){return 1;}\n__device__ int entry(){return leaf();}",
    "kt kts": "fun leaf(): Int = 1\nfun entry(): Int = leaf()",
    "swift": "func leaf() -> Int {return 1}\nfunc entry() -> Int {return leaf()}",
    "php": "<?php\nfunction leaf(){return 1;}\nfunction entry(){return leaf();}",
    "rb": "def leaf()\n 1\nend\ndef entry()\n leaf()\nend",
    "dart": "int leaf() => 1;\nint entry() => leaf();",
    "lua": "function leaf() return 1 end\nfunction entry() return leaf() end",
    "sh bash": "leaf() { echo 1; }\nentry() { leaf; }",
    "ps1 psm1": "function leaf { return 1 }\nfunction entry { leaf }",
    "ex": "defmodule Demo do\n def leaf(), do: 1\n def entry(), do: leaf()\nend",
    "groovy": "int leaf() {return 1}\nint entry() {return leaf()}",
    "zig": "fn leaf() i32 { return 1; }\nfn entry() i32 { return leaf(); }",
    "jl": "function leaf()\n 1\nend\nfunction entry()\n leaf()\nend",
    "r": "leaf <- function() 1\nentry <- function() leaf()",
    "m": C,
    "vue": "<script setup>\n" + JS + "\n</script>\n<template><b>{{entry()}}</b></template>",
    "svelte": "<script>\n" + JS + "\n</script>\n<b>{entry()}</b>",
    "sql": "CREATE TABLE leaf (id INT);\nCREATE VIEW entry AS SELECT id FROM leaf;",
    "tf": 'resource "example" "leaf" {}\noutput "entry" { value = example.leaf.id }',
    "html": '<script src="app.js"></script>',
    "css": ".probe { color: red; }",
    "yaml": "name: probe\nversion: 1",
    "json": '{"name":"probe"}',
    "toml": 'name="probe"',
    "f90": "integer function leaf()\n leaf=1\nend function\ninteger function entry()\n entry=leaf()\nend function",
    "sol": "pragma solidity ^0.8.0;\ncontract Demo {function leaf() public pure returns(uint){return 1;}\nfunction entry() public pure returns(uint){return leaf();}}",
    "pl": "sub leaf { return 1; }\nsub entry { return leaf(); }",
    "fs": "module Demo\nlet leaf () = 1\nlet entry () = leaf ()",
    "hs": "module Demo where\nleaf () = 1\nentry () = leaf ()",
    "erl": "-module(demo).\nleaf() -> 1.\nentry() -> leaf().",
}

# Every item defines the intended destination. A second root adds a same-name
# definition under other/, outside the import or package in the caller.
CROSS = {
    "js": ("a.js", "dep.js", 'import { leaf } from "./dep.js";\nexport function entry(){return leaf()}', "export function leaf(){return 1}"),
    "ts": ("a.ts", "dep.ts", 'import { leaf } from "./dep";\nexport function entry(){return leaf()}', "export function leaf(): number {return 1}"),
    "tsx": ("a.tsx", "dep.tsx", 'import { leaf } from "./dep";\nexport function entry(){return <b>{leaf()}</b>}', "export function leaf(){return 1}"),
    "py": ("a.py", "dep.py", "from .dep import leaf\ndef entry(): return leaf()", "def leaf(): return 1"),
    "go": ("a.go", "dep.go", "package demo\nfunc entry() int {return leaf()}", "package demo\nfunc leaf() int {return 1}"),
    "rs": ("lib.rs", "dep.rs", "mod dep;\npub fn entry() -> i32 { dep::leaf() }", "pub fn leaf() -> i32 {1}"),
    "java": ("Main.java", "Dep.java", "package demo;\nclass Main { static int entry() {return Dep.leaf();} }", "package demo;\nclass Dep { static int leaf() {return 1;} }"),
    "scala": ("Main.scala", "Dep.scala", "package demo\nobject Main { def entry(): Int = Dep.leaf() }", "package demo\nobject Dep { def leaf(): Int = 1 }"),
    "cs": ("Main.cs", "Dep.cs", "namespace Demo { class Main { public static int entry() { return Dep.leaf(); } } }", "namespace Demo { class Dep { public static int leaf() {return 1;} } }"),
    "c": ("a.c", "dep.h", '#include "dep.h"\nint entry(void){return leaf();}', "static inline int leaf(void){return 1;}"),
    "cpp": ("a.cpp", "dep.hpp", '#include "dep.hpp"\nint entry(){return leaf();}', "inline int leaf(){return 1;}"),
    "cu": ("a.cu", "dep.cuh", '#include "dep.cuh"\n__device__ int entry(){return leaf();}', "__device__ int leaf(){return 1;}"),
    "s": ("a.s", "dep.s", '.include "dep.s"\n.text\nentry:\n call leaf\n ret', ".text\nleaf:\n ret"),
}


SCRIPT_IMPORTS = {
    "sh": ("a.sh", "dep.sh", "source ./dep.sh\nentry() { leaf; }", "leaf() { echo 1; }"),
    "ps1": ("a.ps1", "dep.ps1", ". './dep.ps1'\nfunction entry { leaf }", "function leaf { return 1 }"),
    "php": ("a.php", "dep.php", "<?php require_once './dep.php';\nfunction entry() { return leaf(); }", "<?php function leaf() { return 1; }"),
    "kt": ("a.kt", "Widgets.kt", "package app\nimport demo.leaf as action\nfun entry() = action()", "package demo\nfun leaf() = 1"),
}


def fixtures(case):
    files, targets = {}, {}
    if case == "single":
        for group, template in TEMPLATES.items():
            for ext in group.split():
                i = len(files) + 100
                path = f"p{i}.{ext}"
                files[path] = (template.replace("leaf", f"leaf{i}").replace("entry", f"entry{i}").replace("Demo", f"Demo{i}") + "\n").encode()
                targets[ext] = (path, path, i)
    elif case in {"cross", "decoy", "scripts", "removed"}:
        scripts = case in {"scripts", "removed"}
        if not scripts:
            files["py/__init__.py"] = b""
        cases = SCRIPT_IMPORTS if scripts else CROSS
        for i, (ext, (a, b, caller, callee)) in enumerate(cases.items()):
            for name, code in ((a, caller), (b, callee)):
                text = code.replace("entry", f"entry{i}").replace("leaf", f"leaf{i}") + "\n"
                files[f"{ext}/{name}"] = text.encode()
                if case != "cross" and name == b:
                    files[f"{ext}/other/{b}"] = text.replace("demo", "other").replace("Demo", "Other").encode()
                    if case == "removed":
                        del files[f"{ext}/{name}"]
            targets[ext] = (f"{ext}/{a}", f"{ext}/{b}", i)
    else:
        raise ValueError(case)
    return files, targets


def evaluate(folder, version, tool, pin, cli):
    for case in ("single", "cross", "decoy", "scripts", "removed"):
        files, targets = fixtures(case)
        root = folder / case
        trial = build(root, tool, files, pin, cli=cli)
        yield from score_case(root / trial["export"], version, tool, case, targets)


def score_case(path, version, tool, case, targets):
    graph = json.loads(path.read_bytes())
    nodes, edges = normalize(graph, tool)
    definitions = {(x[0], x[2]) for x in nodes.values()}
    if tool == "octocode":
        # Non-callables such as SQL views live in the searchable chunk sidecar.
        paths = {f["id"] for f in graph["files"]}
        for sidecar in (path.parent / "chunks").glob("*/data.json.gz"):
            chunk = json.loads(gzip.decompress(sidecar.read_bytes()))
            definitions.update((d["file"], d["name"]) for d in chunk["declarations"])
    else:
        paths = {n[0] for n in nodes.values()}
    for ext, (a, b, i) in targets.items():
        found = {y[0] for x, y in edges if x[0] == a and x[2] == f"entry{i}" and y[2] == f"leaf{i}"}
        yield dict(version=version, case=case, extension=ext, present=int(a in paths),
                   declarations=int({(a, f"entry{i}"), (b, f"leaf{i}")} <= definitions),
                   expected_call=int(case != "removed" and ext not in {"pyi", "html", "css", "yaml", "json", "toml", "tf", "sql"}),
                   call=int(b in found), wrong_target=int(bool(found - {b})))
