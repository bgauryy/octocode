# Octocode Graph before and after the Graphify RFC

28 December 2026 · Graphify 0.9.137 · Octocode Graph 0.1.0 with two local all-grammar engines

**The changes recovered all four missing Python calls and eliminated the repeated cache misses on the numeric-root fixture.** Discovery reduced the first MCP response to about 745 tokens. Default search still spent more tokens than Graphify on the first response, and Graphify finished clean builds faster. The timing samples came from a busy development machine.

## Source evidence

| Check | Before | After | Graphify |
|---|---:|---:|---:|
| Directed pairs from source | 1,224/1,228 | 1,228/1,228 | 1,217/1,228 |
| Exact call lines | 1,767/1,771 | 1,771/1,771 | 1,642/1,771 |
| Cross-file subset | 536/537 | 537/537 | 531/537 |
| Python assignment fixture | 6/12 | 12/12 | 12/12 |
| Controlled links and extras | 16 and 0 | 16 and 0 | 16 and 2 |
| CLI questions | 54/54 | 54/54 | 46/54 |

The [source protocol](../README.md#how-the-reference-set-works) identifies selected direct calls in TypeScript, Go and Python. The [CLI questions](../README.md#cli-questions-and-controls) cover six known chains including Rust, Java and C++. These samples overlap. They cannot establish precision on arbitrary code. Both tools received the same 358 files across nine inputs, four paired build rounds per input and two CLI trials per question, with tool order alternating within each block.

The Python fix distinguishes names introduced by assignment from expressions evaluated to find the destination. It recovered `_get_fastapi_scope` on FastAPI routing lines 2034, 2060 and 3218, and `to_native_string` on Requests models line 572. The [assignment controls](binding.csv) also check that a shadowed parameter stays local. The graph facts schema moved from 50 to 51 and the native analysis version from 59 to 60. Old extraction and linking results must rebuild.

## Language coverage

| Static fixture | Before | After | Graphify | Graphify with extras |
|---|---:|---:|---:|---:|
| Files represented out of 67 | 35 | 45 | 41 | 46 |
| Files with both named declarations | 35 | 45 | 40 | 44 |
| Same-file links out of 59 | 34 | 43 | 39 | 41 |
| Cross-file links out of 13 | 13 | 13 | 11 | 11 |
| Same tests with a duplicate definition | 13 | 13 | 10 | 10 |

The [67-extension screen](grammar.csv) adds `bash`, `kts` and `psm1` to the RFC fixtures. It counts extensions, so one language can contribute several times. Eight inputs have no expected call, including the Python stub and the SQL view. The [optional Graphify installation](grammar-extras.csv) uses `graphifyy[sql,terraform,erlang,r,solidity]==0.9.137`. The screen measures these snippets only. A missed target can reflect discovery, extraction, linking or the saved representation.

In a [separate import check](imports.csv) the candidate recovered **4/4** against 0/4 before and 3/4 for Graphify. With the intended target removed and only a decoy left, Octocode emitted zero wrong links. Graphify linked to the PowerShell and PHP decoys. These are independent clean roots. The scripts were never executed.

- Bash, PowerShell and PHP link literal relative loads. Kotlin resolves explicit top-level imports and aliases. Dynamic paths, wildcard Kotlin imports and runtime dispatch remain outside the check.
- Vue and Svelte analyze one inline JS or TS script with original positions. Templates and multiple script scopes remain unsupported. SQL tables and views are searchable. Local `reads_from` facts stay in the syntax layer and have no saved query traversal.
- The [native matrix](../../../../octocode-native/docs/engine/SUPPORTED_LANGUAGES_AND_FEATURES.md) lists 20 graph extensions in the standard configuration and 45 with all grammars. The latter includes 17 structural parsers and the graph providers. The prior development pin covered 35 extensions. The binaries grew from 301,866,192 to 322,746,912 bytes across these builds. Automatic extension selection works. Explicit `parser` and `parserGlobs` overrides for the new languages still require the corresponding core schema.
- The [language battery](language-battery.csv) finished 15/15 workflows, caller page walks and unchanged rebuild reuses on each pin. Caller-file recall and precision were unchanged for every probe. The new pin indexed 5,932 files versus 5,900 and linked 176,885 eligible sites versus 176,811. Lexical recall remains below 1 for Go, JavaScript and Scala. Assembly/C precision remains 8/9. These probes use a lexical reference, so disagreements need inspection before classification. Three dirty workspaces used clean archives of their recorded commits on both sides. Other workflow operations smoke-test the initial response.

## Answer latency and tokens

[FastAPI MCP sample](mcp.csv) · [Pins, prompts and source sites](mcp-metadata.json) · [Runner](../mcp_compare.py)

| Warm first reply | Before | After | After with discovery | Graphify |
|---|---:|---:|---:|---:|
| Median over five questions × five repeats | 23.28 ms | 13.36 ms | 2.37 ms | 10.37 ms |
| 95th percentile | 42.53 ms | 47.33 ms | 5.86 ms | 25.00 ms |
| Mean text tokens | 557 | 547 | 267 | 1,468 |
| Mean tokens for complete MCP result | 2,447 | 2,397 | 745 | 1,545 |
| Exact-name search median | 28.81 ms | 28.07 ms | 2.85 ms | 17.63 ms |
| Direct callers median | 7.77 ms | 2.40 ms | — | 2.93 ms |

One local stdio server per revision and one for Graphify ran on the same 55 FastAPI files. The candidate served both search modes. Round zero warmed the operations. The first response used a requested 2,000-token budget. Token counts use `o200k_base` on text and on the serialized MCP result including structured content. A tool's budget may exclude wrapper and metadata costs. The counts exclude model prompts, schemas and any final answer.

Use `search how does authentication work --discovery` to get the top lead or exact choices. The new first match is `HTTPBasic.__init__` in place of a deprecation warning. The data-layer question still points to OpenID Connect. For each prompt, opening the first lead with `rows[].detail` increased the mean to **1,372** complete-result tokens for both calls combined. Use `next.full` for the original search and follow `next.query` until absent. Discovery preserved the route to the full candidate rows, and the five prose searches preserved the same 627 rows across versions. A changed snapshot requires a new search.

Exhaustive default replay grew from **119 to 120 pages** and **335,284 to 338,477** complete-result tokens. Graphify returned nine responses including four expanded-budget retries, totaling 200,503 tokens. Graphify returns graph neighborhoods and Octocode returns ranked declarations. The answers cover different evidence. All three caller runs found the five direct `solve_dependencies` source sites. Graphify returned seven rows across those sites. No model judged the prose answers, so tokens per credited fact remain unknown.

## Additional ranking check

We selected [15 source anchors and questions](../ranking.py) before querying these graphs. Each project also has five exact-name controls. Score the first ten returned locations by path and declaration line. A missing anchor receives zero reciprocal rank. The [per-question results](ranking.csv) compare Octocode search rows with Graphify BFS `NODE` lines at a 16,384-token budget. Graphify's displayed traversal order and a declaration ranker serve different purposes.

| Five prose prompts per project | Before and after MRR | Graphify MRR | Octocode at 10 | Graphify at 10 |
|---|---:|---:|---:|---:|
| Starlette 0.47.3 | 0.729 | 0.650 | 5/5 | 5/5 |
| Saleor checkout 3.21.0 | 1.000 | 0.550 | 5/5 | 4/5 |
| Go 1.27.3 encoding/json, excluding tests and v2 files | 0.667 | 0.900 | 5/5 | 5/5 |

All engines returned every exact-name anchor first. The change to question weighting improved the FastAPI authentication example but left all 15 additional ranks unchanged. This falls short of the proposed ranking improvement. The questions reflect source names and were manually selected. Other locations may also answer a prompt. This small test lacks independent blinded grading and negative controls.

## Build and CLI time

| Median / p95 | Before | Graphify paired with before | After | Graphify paired with after |
|---|---:|---:|---:|---:|
| Clean build, 36 observations each | 7.11 / 14.83 s | 2.60 / 6.10 s | 11.54 / 36.35 s | 3.84 / 18.04 s |
| Fresh CLI, 108 observations each | 163 / 377 ms | 151 / 340 ms | 135 / 168 ms | 127 / 176 ms |

Graphify was faster on 34/36 clean pairs in the second block. Both clean-build medians rose while both fresh CLI medians fell. The two revisions ran in successive blocks on a shared M2 Pro with concurrent builds and tests. These times cannot isolate a code change. Latency includes misses and default artifact writes. Both tools ran without LSP or model calls. Graphify flagged partial extraction on two Java files and 20 C++ headers. Those files remained in scope. CPU time and memory below cover a separate one-file probe.

The median [elapsed time to Octocode’s first list event](phases.csv) grew from 4.33 to 5.81 seconds. The remaining wall interval grew from 2.17 to 4.44 seconds, including CLI overhead outside the event clock. Medians need not add up. The native override requires a verified private copy in each new home.

The [one-file probe](startup.csv) used fresh roots with home order A/A/B/B/A and an immediate unchanged refresh after each build. Every build started with zero chunk hits. In the candidate, the two new homes reached list after a median 14,816 ms and the three reused homes after 17 ms. Median wall times were 15.63 s and 1.05 s. Graphify measured 3.92 s and 0.93 s. The candidate's new-home median was 1.07 CPU seconds and 164 MB maximum RSS, versus Graphify's 0.63 CPU seconds and 63 MB, as reported by macOS `time -l`. Peak RSS does not sum concurrent children. This points to first-use overhead and leaves its cause unresolved.

## Cache correctness and refresh cost

The replay alternated two one-file inputs in one repository. The first encounter of each input must miss. On the next 99 builds, [the old cache](cache-before.csv) hit **68/99** and recorded 31 engine misses. [The new cache](cache-after.csv) hit **99/99**. Every exported call had the expected target. Both runs used root tag `700073`. Same-second collisions created 24 suffixed IDs before and 13 after, so the baseline count is timing dependent. The fix keeps the six-digit tag in scope when stripping a sequence. An ambiguous suffix requires separate manifest evidence.

[FastAPI edit sequence](history.csv), medians across three runs per tool, in milliseconds

| Operation | Before | After | Graphify |
|---|---:|---:|---:|
| First unchanged refresh | 545 | 547 | 1,066 |
| Add | 3,292 | 4,891 | 12,051 |
| Edit | 3,976 | 4,529 | 4,526 |
| Revert | 2,523 | 3,081 | 3,924 |
| Delete | 2,258 | 3,336 | 3,129 |
| Restore | 3,434 | 3,454 | 8,021 |
| Final unchanged refresh | 449 | 507 | 967 |

Every return to a previous state reproduced that tool's normalized directed calls and witnesses. The median final repository output was 9.76 MB for both Octocode builds versus 4.13 MB for Graphify. This excludes the executable home and its caches. Retention, update tails and clean-build equivalence across arbitrary history and configuration changes remain open.

## Upstream comparisons and release status

The [Graphify benchmark report](https://github.com/Graphify-Labs/graphify/blob/1ecd1cd3829bd02332ef0f11e3ea66ded9602560/BENCHMARKS.md) covers other tasks. The [upstream replay](../upstream.py) pins the two original scripts by commit and content digest.

- [Extraction](https://github.com/Graphify-Labs/graphify/blob/1ecd1cd3829bd02332ef0f11e3ea66ded9602560/tests/bench_extract.py) on 55 Python files took 2.67 s sequentially and 2.06 s with eight workers. Both reported 982 nodes and 3,600 edges. Eighteen files yielded no symbols. The script compares counts.
- [Query scoring](https://github.com/Graphify-Labs/graphify/blob/1ecd1cd3829bd02332ef0f11e3ea66ded9602560/tests/bench_query_scoring.py) on 100,000 synthetic nodes measured legacy and optimized medians of 236.58 and 317.57 ms for three terms, 1,102.91 and 1,239.79 ms for ten. On FastAPI the optimized scorer took 0.03 ms for “what calls extract” and 0.02 ms for “symbol resolution”. The latter returned zero seeds. These are Graphify internals.
- [Graphify's token estimate](graphify-token.json) compares 106,004 estimated full-corpus tokens with 1,381 estimated query tokens, a 76.8× ratio. The estimate uses words and characters. The MCP panel uses a tokenizer.
- The original ERPNext agent and history runs lack the complete runner, prompts, gold facts, checkpoints and judge configuration here. The 12-edge FastAPI audit lacks the original revision and edge identities. No model spend, conversational memory trial or reproduction of the published agent accuracy score is claimed.
- The empty-project npm dry run for `@octocodeai/octocode-graph@0.1.0` failed with `ETARGET` for `@octocodeai/octocode-mcp@^20.4.0`. These are local builds. Installed-release performance remains unmeasured.

## Reproduce

[Before metadata](before/metadata.json) · [After metadata](after/metadata.json) · [Before calls](before/calls.csv) · [After calls](after/calls.csv) · [Before queries](before/queries.csv) · [After queries](after/queries.csv) · [Before builds](before/builds.csv) · [After builds](after/builds.csv) · [Before controls](before/controls.csv) · [After controls](after/controls.csv)

Use the [original environment and clone instructions](../README.md#reproduce) for `B`, `W` and `P`. Supply two frozen graph package launchers as `OLD` and `NEW` and their native `dev pin` receipts as `$W/before.json` and `$W/after.json`. The two native executables both report `20.4.0+9b50d904`. Verify the distinct hashes against the receipts. The working tree included concurrent changes. These hashes identify the measured bytes more precisely than the base commit. The CSVs can be checked without those binaries.

```sh
"$P" -B "$B/summary.py" "$B/rfc/before"
"$P" -B "$B/summary.py" "$B/rfc/after"
"$P" -B -m unittest discover -s "$B"
```

To repeat the study with fresh outputs, allow space for two sets of private executable copies. Set `OLD` and `NEW` to absolute paths.

```sh
mkdir "$W/before" "$W/after"
cp "$W/before.json" "$W/before/pin.json"
cp "$W/after.json" "$W/after/pin.json"
"$P" -B "$B/compare.py" "$W/before" --cli "$OLD"
"$P" -B "$B/compare.py" "$W/after" --cli "$NEW"
"$P" -B "$B/phases.py" "$W"
"$P" -B "$B/history.py" "$W/probes" before --pin "$W/before.json" --cli "$OLD"
"$P" -B "$B/history.py" "$W/probes" after --pin "$W/after.json" --cli "$NEW"
"$P" -B "$B/history.py" "$W/probes" graphify --pin "$W/before.json"
"$P" -B "$B/binding_cases.py" "$W" "$OLD" "$NEW"
"$P" -B "$B/cache_replay.py" "$W/retain" "$W/before.json" "$W/cache-before.csv" "$OLD"
mv "$W/retain" "$W/retain-before"
"$P" -B "$B/cache_replay.py" "$W/retain" "$W/after.json" "$W/cache-after.csv" "$NEW"
"$P" -B "$B/upstream.py" "$W/upstream" "$W/before/runs/0/fastapi/graphify/repo/graphify-out/graph.json"
uv pip install --python "$P" 'graphifyy[mcp]==0.9.137' 'mcp==2.4.1' 'tiktoken==0.14.0'
for probe in startup ranking mcp_compare
do
  "$P" -B "$B/$probe.py" "$W/$probe" --before-cli "$OLD" --after-cli "$NEW" \
    --before-pin "$W/before.json" --after-pin "$W/after.json"
done
```

`startup.py` uses macOS `/usr/bin/time -l`. The ranking run requires Go 1.27.3 source. Use a separate environment with the Graphify extras above to repeat the optional grammar screen with `history.py --rounds 0`. Each version's grammar CSV includes the script imports and removed-target rows, published separately here. The [language battery](../../../../../skills-dev/octocode-graph-dev/references/battery.md) uses the recorded repository revisions. Do not combine those per-language probes with the nine-input direct-call denominator.
