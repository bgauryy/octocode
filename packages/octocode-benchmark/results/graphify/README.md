# Octocode Graph and Graphify on the same source

28 December 2026 · Octocode Graph 0.1.0, local native 20.4.0+9b50d904 · [Graphify 0.9.137](https://pypi.org/project/graphifyy/0.9.137/)

See the [before and after study](rfc/README.md) for the latest measurements, including cache replay, language coverage and MCP tokens. The original run below uses a different native pin.

## What the graphs found

Octocode recovered **1,224 of 1,228 directed calls (99.7%)** and Graphify recovered **1,217 (99.1%)**. The seven-link difference comes from Go. On Python alone Graphify recovered all 643 links and Octocode missed four. The tools tied on TypeScript. Each pair counts once even if the caller invokes the target on several lines.

| Source | Reference pairs | Octocode pairs | Graphify pairs | Octocode exact lines | Graphify exact lines |
|---|---:|---:|---:|---:|---:|
| Excalidraw math · TypeScript | 92 | 92 | 92 | 128/128 | 116/128 |
| Prometheus model · Go | 493 | 493 | 482 | 854/854 | 737/854 |
| Django utils · Python | 216 | 216 | 216 | 268/268 | 268/268 |
| FastAPI · Python | 296 | 293 | 296 | 374/377 | 377/377 |
| Requests · Python | 96 | 95 | 96 | 107/108 | 108/108 |
| Flask · Python | 35 | 35 | 35 | 36/36 | 36/36 |
| **All** | **1,228** | **1,224** | **1,217** | **1,767/1,771** | **1,642/1,771** |
| Cross-file subset | 537 | 536 | 531 | 866/867 | 859/867 |

These are **recall** measurements for statically identifiable calls by name. They do not measure all calls, runtime behavior or the precision of every edge. Prometheus supplies 40% of pairs and 48% of lines. The table weights each pair or line equally. Calls sharing a symbol or project are correlated.

- All four Octocode misses occur on the left of an assignment. FastAPI calls `_get_fastapi_scope` at `routing.py` lines 2034, 2060 and 3218. Requests calls `to_native_string` in the subscript at `models.py` line 572.
- Graphify missed four recursive Go pairs and seven calls to `parseFloat` from distinct functions. On 105 of the 129 missing lines it already connected the right definitions. For example, Excalidraw's `radiansBetweenAngles` calls `normalizeRadians` on lines 52–54 and the graph cites line 52.

### How the reference set works

[Python](oracle.py), [TypeScript](oracle.mjs) and [Go](oracle.go) read the source without consulting either graph. The first build's input files are checked against the input digest. A match needs both definitions' relative files, names and declaration lines in the right direction. A line hit also needs the caller's file and one-based call line. Multiple calls between the same functions on the same line count once.

- Python uses `ast` and `symtable` to resolve global names in module functions and direct methods to a single module function or one explicit from-import. It skips nested scopes, comprehensions and ambiguous definitions. Dynamic rebinding and decorator effects remain outside this model.
- TypeScript uses the compiler's symbol and alias resolution between module functions and const function expressions, skipping nested functions and classes.
- Go uses `go/types` on each directory and package. It accepts successful bindings to unique local package functions, including callers in tests and methods. It skips function literals and selector calls. These partial packages lack dependencies and include build variants, so the checker tolerates type errors.

[Scoring](score.py) reads the complete saved graphs. It uses Octocode's call lines and Graphify's `calls` and `indirect_call` relations, including canonical direction, reverse calls and additional sites. Each result column in [calls.csv](calls.csv) counts the builds with a hit out of four. Filter to `source` for the table above. The `chain` rows form a separate, overlapping regression suite.

## CLI questions and controls

| Historical tests | Octocode | Graphify |
|---|---:|---:|
| Exported links citing the selected line | 18/18 | 15/18 |
| Complete three-link chains in the export | 6/6 | 4/6 |
| CLI callees | 18/18 | 16/18 |
| CLI callers | 18/18 | 16/18 |
| CLI two- and three-hop routes | 18/18 | 14/18 |
| **Distinct CLI questions** | **54/54** | **46/54** |

Graphify missed the Tokio link from `add_permits` to `release` and the Guava link from `badPositionIndex` to `Strings.lenientFormat`. Each affected four [CLI questions](queries.csv). In Django it returned the correct relationship but cited the callback passed to `map` on line 143 instead of the direct call on line 144.

The [original six chains](../../../octocode-graph/docs/benchmarks.md) were selected by hand and previously used for improvement. They are a regression test. For each A → B → C → D the CLI cases ask for callees of A, B and C, callers of B, C and D, then A → C, B → D and A → D within two, two and three calls respectively. Several questions depend on a single link. Two runs per question use the first two saved builds with tool order reversed. Each answer is scored once. An alternate route within budget counts.

Octocode uses exact symbol IDs and `--tokens 16384`. The runner rejects paginated replies. Graphify uses file-qualified names. Its caller cross-check with ripgrep counts towards time, while only graph rows count towards hits. The scorer verifies Graphify's name-only answers against directed links in the export. Octocode's region returns more than a single path. The scorer follows `nextCall` from the entry to the requested target.

[Two small controlled projects](controls.py) separately test same-named exports, aliases, recursion, mutual recursion, calls through shadowing parameters, string literals and bare references. Each has 13 known definitions and eight expected directed pairs. We count all returned pairs between those definitions, including unexpected ones. Each tool found **16/16** expected pairs. Octocode returned **zero** extra pairs and Graphify returned **two**, both in TypeScript where a parameter hid an import. These [fixture results](controls.csv) cannot estimate precision in the nine open-source inputs.

## Time and coverage

Graphify finished first in **34 of 36 paired clean builds**. The table shows medians. Brackets show the middle 50% across individual trials.

| Task | Octocode | Graphify |
|---|---:|---:|
| Clean build, 36 per tool | 6.78 s [5.25–10.57] | 2.53 s [1.56–5.18] |
| Build medians by round, seconds | 4.25 / 6.53 / 10.79 / 10.50 | 1.44 / 1.82 / 4.80 / 4.37 |
| CLI query, 108 per tool | 210 ms [145–471] | 172 ms [118–465] |
| CLI medians by round, milliseconds | 172 / 357 | 136 / 287 |
| Correct in both tools, 92 per tool | 214 ms [147–460] | 175 ms [117–448] |

Each query starts a fresh process. Latency includes misses. Both rounds returned the same answers, but median times more than doubled from the first to the second round. The timing order differs from December 13. The machine load, Graphify version and native pin changed, so this comparison cannot attribute a speed change to a particular release. A preliminary invocation stopped at the first answer because the harness mistook an optional LSP suggestion for pagination. Both complete rounds followed the correction. All 108 Octocode replies fit one page.

Each input has four paired clean builds with alternating order, separate source roots and new homes. Timing covers CLI startup and default outputs, including Octocode's native pin and verified export and Graphify's visualization. The runs use no LSP or model calls. Operating system caches were shared. Other jobs were active on this M2 Pro. Treat the medians as observations on this host. [Build samples](builds.csv) include only the main JSON file's bytes in `export_bytes`. The products store different evidence.

Both tools represented 358/358 files in each round. Graphify flagged partial extraction in two Guava files and 20 C++ headers. They stayed in the denominator. In [builds.csv](builds.csv), `partial` is Graphify's count of flagged files or Octocode's graph-level partial flag. Those diagnostics use different criteria.

## What Graphify published

[Graphify's benchmark report](https://github.com/Graphify-Labs/graphify/blob/v8/BENCHMARKS.md) reports 82.0% key-fact coverage for an agent with Graphify versus 70.8% with file search and reading on six ERPNext questions. Its FastAPI audit checked 12 inferred cross-file edges of several kinds. This run uses a pinned FastAPI wheel and measures source-derived calls. Neither the agent study nor its manual audit supplies a comparable Octocode score. Graphify's [built-in benchmark](https://github.com/Graphify-Labs/graphify/blob/v8/graphify/benchmark.py) compares estimated query size with reading the corpus. We did not test agent accuracy, token savings, incremental builds, persistent servers or whole monorepos.

## Reproduce

From the Octocode root, use the [local benchmark clones](../../local/README.md) named `tsx`, `python`, `go`, `rust`, `java` and `cpp`. The [input list](build.py) specifies commits, subtrees and extensions, plus checksums for the FastAPI 0.169.1, Requests 2.34.2 and Flask 3.1.3 wheels. Only Python source under each package is extracted. No application code runs. The harness uses the local graph launcher and an already built native binary. Compare its hash with [metadata.json](metadata.json) before comparing builds. The reference tools here were Python 3.12.13, TypeScript 6.0.3 and Go 1.27.3.

```sh
export OCTOCODE_LANE=graphify-benchmark
B="$PWD/packages/octocode-benchmark/results/graphify"
W="$PWD/.octocode/tmp/graphify-$(date +%s)"
mkdir -p "$W/results"
export TMPDIR="$W" UV_CACHE_DIR="$W/uv"
uv venv --python 3.12 "$W/venv"
P="$W/venv/bin/python"
uv pip install --python "$P" -r "$B/requirements.txt"
node skills-dev/octocode-dev/scripts/dev.mjs pin --dir "$W/pins" > "$W/pin.json"
"$P" -B -m unittest discover -s "$B"
"$P" -B "$B/build.py" "$W" 4
"$P" -B "$B/query.py" "$W" "$W/results" 2
"$P" -B "$B/controls.py" "$W" "$W/results"
"$P" -B "$B/score.py" "$W" "$W/results" 4
"$P" -B "$B/summary.py" "$W/results"
```

The run keeps raw logs and exports under `$W`. Each fresh Octocode home caches its own executable, so allow roughly 13 GiB for a run with this development build. The checked-in CSVs can be summarized independently with `python3 -B "$B/summary.py" "$B"`.
