# localSearch vs ripgrep

Fourteen search questions on the benchmark's pinned local clones ([local/README.md](../../../local/README.md)). Each
question sends the same ripgrep command to both: `localSearch` reads it in process as `rgCommand`, and `rg` runs it.
Compared: the complete evidence (every `localSearch` page read), time, characters and calls.

## TL;DR

**Use `localSearch` for AI agents. Use `rg` in a shell when a person or a script pipes the output (`rg … | sort | head`,
`| wc -l`).**

**How it works:**
- **Input:** one ripgrep command line, `rgCommand`, plus an optional `minify`. The engine runs it in process, with no
  shell. Pipes, redirects, `--json` and a second command are refused with the reason.
- **Reply:** each hit names its enclosing declaration and that declaration's line span. A page holds about 8,000
  characters, and a `next` cursor reaches every remaining row.
- **Secrets:** they are masked before matching, and credential files are withheld; the reply names their folder.
- **Coverage:** an empty result says what was scanned and what was skipped.

**Benchmark lines** (the improved build; [how we checked](#how-we-checked)):

| Line | `localSearch` | `rg` | What it means |
|---|---|---|---|
| **Quality** | Same evidence on 12 of 14; all 113 of 113 hits in a minified file | Same 12; 107 of 113, because 6 are cut at its window edge | Equal on plain questions. `localSearch` is complete on long lines; it withholds one credential-named file (Redis `auth.json`) |
| **Tokens, page 1** | 61,812 chars (about 15.5k tokens) | not paged: everything at once | 8 of 14 questions end on page 1 |
| **Tokens, all pages** | 154,915 chars (about 38.7k tokens) | 153,926 chars (about 38.5k tokens) | About equal when every row is read. VS Code count: page 1 is 7,110 chars (about 1.8k tokens) against `rg`'s 87,563 (about 21.9k) at once |
| **Time** | Page 1: median 2.07× `rg` (0.44× to 8.01×), a median gap of 38 ms | Faster on 13 of 14 | Both under 100 ms on 10 of 14. Kubernetes: 1.2 s against 0.6–0.7 s. `localSearch` is faster on the Django count, 63 against 144 ms |
| **Calls** | 29 for 14 questions | 16 commands (one question needs 3) | `localSearch` pages large results; `rg` returns them whole |
| **Safety** | No fake-token prefix found; a PEM body line stays hidden | Even with its shown lines redacted, `-c` counts rebuilt a fake token in 252 calls and showed a PEM body line | Mask-before-match closes the count side channel that output redaction leaves open |
| **Definition cost** | 1,976 bytes once per session (about 0.5k tokens); was 4,526 with 23 fields | none beyond the shell tool | The row is the command an agent already writes for `rg` |

Tokens are characters ÷ 4, an estimate, not a tokenizer count.

**Pick `localSearch`** when an agent explores unfamiliar code and will read definitions next, when results may be large,
when files may hold minified bundles or credentials, or when the context budget matters.

**Pick `rg`** in a trusted shell when the output goes to a pipe (`sort`, `head`, `wc -l`) to aggregate thousands of
matches without paging, or when credential-named files such as `auth.json` must be searched.

**Not measured here:**
- whether agents write `rgCommand` more accurately than the structured row it replaced;
- the time of the model turn an extra call costs;
- token counts from a real tokenizer.

## How we checked

**Setup:**
- **Builds:** two `octocode-mcp` 20.4.0 release builds over MCP stdio:
  - the first `rgCommand` build (`+9fa611e6`);
  - the improved tree of 2026-12-11 ([below](#after-the-localsearch-improvements)).
- **`rg`:** ripgrep 15.2.0 with `--no-config`.
- **Host and runs:** one host, the same as [EXECUTION.md](EXECUTION.md). Three runs alternated between the builds, back to
  back. Each time is the median of 3; `rg`'s is the median of all 6. Other sessions loaded the host, the same for both
  builds.
- **Flags:** the same on both sides: case, whole word, literal or regex, `--no-ignore`.
  - Both skip gitignored and hidden files by default; `localSearch` also skips default-excluded directories until
    `--no-ignore`.
  - Kubernetes also ran without `--no-ignore`, so each tool prunes as it does; the result was the same.

**Per call:**
- **`localSearch`:**
  - A fresh server with an empty home makes one warm-up call.
  - It then sends `{"queries":[{"rgCommand":"rg …"}]}` and follows every `next` cursor to the end.
  - Time runs from request to reply. It includes the MCP round trip, the declaration lookup and the reply envelope.
- **`rg`:** the same command, one process, run from the clone with stdin closed, after one warm-up run. `-n` is added
  where the comparison needs line numbers.

**Evidence compared, by kind of question:**
- content: the set of `(path, line)` pairs, and for context the set of context lines;
- files: the set of paths;
- counts: the count for each `path`;
- long line: which occurrences the shown windows cover, checked by offset against the file.

**Other checks:**
- **Security:** a fixture with fake secrets: a GitHub-format token in `config.ts` and a PEM block in a Go test file.
  - Probe 1 rebuilds the token from `-c` answers alone, by regex bisection per character.
  - Probe 2 asks for a PEM body line.
  - The `rg` arm adds credential-name globs and redacts the lines it shows, which is what a wrapper can do after a search.
  - The masked-span count on the fixture is compared across builds.
- **`minify`:** the same row with and without `"minify": true`, every page walked, on the improved build.
- **Profile:** `dev profile localSearch '{"rgCommand":"rg -c -F klog.Errorf"}' --phase first --cwd
  packages/octocode-benchmark/local/repos/huge-go`.

**Reproduce** (the scripts live in gitignored scratch paths):

```bash
CHALLENGE_BIN=<octocode-mcp binary> python3 .octocode/tmp/rg-challenge/challenge_rg.py   # writes results-rg-<time>.json
python3 .octocode/tmp/rg-review/security_poc.py   # runs packages/octocode-native/target/release/octocode-mcp
```

Results: `.octocode/tmp/rg-challenge/results-rg-20261211-150618.json`, `-150712` and `-150803` for the first build;
`-150646`, `-150735` and `-150828` for the improved one.

## Results

The improved build. Times are `localSearch` page 1 · all pages, then `rg`, in ms. Characters (÷ 4 ≈ tokens) are
`localSearch` all pages (page 1), then `rg`.

| Question (repository) | Command | `localSearch` | `rg` | Same | Time, ms | Characters | Calls |
|---|---|---|---|:-:|---|---|:-:|
| Whole-word `NewRegistry` in Go files (prometheus) | `rg -w -F NewRegistry -g '*.go'` | 135 hits | 135 | ✓ | 79 · 199 vs 21 | 18,524 (7,297) vs 10,694 | 3 |
| Files that use `spawn_blocking` (tokio) | `rg -l -F spawn_blocking` | 60 files | 60 | ✓ | 42 vs 21 | 1,862 vs 1,790 | 1 |
| `QuerySet` lines per file (django) | `rg -c -w -F QuerySet` | 1,452 in 251 files | same | ✓ | 63 · 76 vs 144 | 8,262 (6,274) vs 7,631 | 2 |
| `collect/` Java files without `@GwtCompatible` (guava) | `rg --files-without-match -F @GwtCompatible -g '*.java' DIR` | 36 files | 36 | ✓ | 14 vs 12 | 1,152 vs 2,165 | 1 |
| Regex `function\s+isIdentifier\w*\(` (TypeScript 7) | `rg -e 'function\s+isIdentifier\w*\(' DIR` | 7 hits | 7 | ✓ | 27 vs 13 | 1,479 vs 980 | 1 |
| `IInstantiationService` per file in `src/` (VS Code) | `rg --count-matches -F IInstantiationService src` | 4,434 in 1,197 files | same | ✓ | 507 · 687 vs 234 | 63,008 (7,110) vs 87,563 | 9 |
| `klog.Errorf` lines per file, own defaults (Kubernetes) | `rg -c -F klog.Errorf` | 428 in 165 files | same | ✓ | 1,227 · 1,276 vs 687 | 12,882 (7,322) vs 8,980 | 2 |
| `klog.Errorf`, `--no-ignore` on both (Kubernetes) | `rg --no-ignore -c -F klog.Errorf` | 428 in 165 files | same | ✓ | 1,205 · 1,253 vs 635 | 12,859 (7,299) vs 8,980 | 2 |
| `sentinel` in any case, lines per file (redis) | `rg -i -c -F sentinel` | 2,591 in 135 files | 2,592 in 136 | withheld file | 70 vs 33 | 4,156 vs 4,310 | 1 |
| Every `ecmaVersion` in a 121 KB one-line file (acorn in Next.js) | `rg ecmaVersion FILE`; `rg` adds `-o -b` windows | 113 of 113 shown | 107 of 113 | `localSearch` more | 47 · 67 vs 6 | 20,327 (7,457) vs 13,368 | 3 |
| Is `boost::asio` used? (nlohmann/json) | `rg -F boost::asio` | none, 1,232 files scanned | none, exit 1 | ✓ | 66 vs 27 | 736 vs 0 | 1 |
| `TODO` or `FIXME` (cats) | `rg -F -e TODO -e FIXME` | 21 hits | 21 | ✓ | 73 vs 28 | 3,981 vs 2,549 | 1 |
| `fn block_in_place`, 2 lines around (tokio) | `rg -C 2 -F 'fn block_in_place'` | 10 hits, 40 context lines | same | ✓ | 46 vs 20 | 3,619 vs 4,058 | 1 |
| `TODO` lines per file in lodash, Newtonsoft.Json and cats | `rg -c -F TODO REPO`, one row each | 175 in 18 files | same | ✓ | 85 vs 65 (3 commands) | 2,068 vs 858 | 1 |
| **All 14** | | | | **12** | **3,550 · 3,980 vs 1,945** | **154,915 (61,812) vs 153,926** | **29** |

- **Minified file:** the `rg` window recipe (`-o -b '.{0,60}T.{0,60}'`) shows 107 of the 113 occurrences; 6 fall on a
  window's edge and are cut. `localSearch` shows each one in full.
- **Withheld file:** `rg` counts one more line, in Redis's `src/commands/auth.json`. `localSearch` withholds that file by
  its credential-like name and reports a withheld file under `src/commands`.
- **All pages against page 1:** across all pages the two return about the same characters. `localSearch` sends them as
  pages, so an agent that needs only page 1 stops there.

## After the localSearch improvements

The same 14 questions on the first `rgCommand` build (`+9fa611e6`) and on the improved tree.

**What changed:**
- **Fuller pages:** a page is cut by what its reply holds (its skipped paths and listed warnings), not by a fixed
  2,000-char reserve. A grouped count or file row is priced as published.
- **Faster first page:** the stamps a search reads its files at prove the stored scan, so no file is stated twice. The
  proof dedupes paths by bytes.
- **`minify`:** a row field beside `rgCommand`. Hit lines lose indentation, enclosing declarations and JSON key paths.
- **CLI:** `octocode-mcp localSearch 'rg -c -F NewRegistry pkg/'` runs the command; its output equals the JSON form.

| Question | Calls | Characters, all pages | Page 1, ms | Page 1 ÷ `rg` |
|---|---|---|---|---|
| Whole-word `NewRegistry` (prometheus) | 3 → 3 | 18,511 → 18,524 | 89 → 79 | 4.22 → 3.75 |
| Files with `spawn_blocking` (tokio) | 1 → 1 | 1,862 → 1,862 | 42 → 42 | 2.02 → 2.01 |
| `QuerySet` lines per file (django) | 3 → 2 | 8,751 → 8,262 | 94 → 63 | 0.65 → 0.44 |
| Without `@GwtCompatible` (guava) | 1 → 1 | 1,152 → 1,152 | 16 → 14 | 1.35 → 1.15 |
| Regex `isIdentifier*` (TypeScript 7) | 1 → 1 | 1,479 → 1,479 | 28 → 27 | 2.10 → 1.99 |
| `IInstantiationService` per file (VS Code) | 15 → 9 | 64,893 → 63,008 | 569 → 507 | 2.43 → 2.17 |
| `klog.Errorf` per file (Kubernetes) | 3 → 2 | 13,346 → 12,882 | 1,435 → 1,227 | 2.09 → 1.79 |
| The same, `--no-ignore` | 3 → 2 | 13,323 → 12,859 | 1,720 → 1,205 | 2.71 → 1.90 |
| `sentinel`, any case (redis) | 2 → 1 | 4,765 → 4,156 | 82 → 70 | 2.47 → 2.13 |
| `ecmaVersion` in a minified file (Next.js) | 4 → 3 | 20,947 → 20,327 | 49 → 47 | 8.35 → 8.01 |
| `boost::asio` absent (nlohmann/json) | 1 → 1 | 736 → 736 | 68 → 66 | 2.57 → 2.47 |
| `TODO` or `FIXME` (cats) | 1 → 1 | 3,981 → 3,981 | 101 → 73 | 3.65 → 2.64 |
| `fn block_in_place`, 2 lines around (tokio) | 1 → 1 | 3,619 → 3,619 | 48 → 46 | 2.36 → 2.27 |
| `TODO` per file in three repositories | 1 → 1 | 2,068 → 2,068 | 95 → 85 | 1.46 → 1.32 |
| **All 14** | **40 → 29** | **159,433 → 154,915** | **4,435 → 3,550** | median **2.40 → 2.07** |

- **Evidence:** identical on every question; the same 12 of 14 agree with `rg`.
- **Page 1 carries more:** 55,651 → 61,812 characters, so walks end sooner. All pages together take 5,020 → 3,980 ms.
- **`minify`, every page walked** (`"minify": true` against the same row without it):

  | Command (repository) | Calls | Characters |
  |---|---|---|
  | `rg -F Errorf pkg/controller` (Kubernetes) | 42 → 31 | 303,614 → 220,634 (−28%) |
  | `rg -w -F NewRegistry -g '*.go'` (prometheus) | 3 → 2 | 18,524 → 10,312 (−45%) |
  | `rg -F -e TODO -e FIXME` (cats) | 1 → 1 | 3,981 → 2,969 (−26%) |
  | `rg -e 'function\s+isIdentifier\w*\(' DIR` (TypeScript 7) | 1 → 1 | 1,479 → 1,123 (−25%) |
  | `rg -F klog.Errorf pkg/kubelet` (Kubernetes) | 1 → 1 | 727 → 648 (−11%) |

- **Security:** unchanged. The token probe finds no prefix, the PEM body line stays hidden, and the fixture reports the
  same 7 masked spans.
- **Largest files first, kept:** the search still starts the largest files first. Without that order, Kubernetes' first
  page was about 150 ms faster, but three medium repositories searched in one call took 130 ms instead of 81 ms, and
  TypeScript took 2.56 s instead of 2.20 s.

## What each side returns beyond the matches

| | `localSearch` | `rg` |
|---|---|---|
| A hit | `path`, line, and the enclosing declaration with its span (`527-566:function TestTimeMetrics`), so the next read needs no guessed window | `path:line:text` |
| A long line | a window with its column, each occurrence shown in full | `-o -b '.{0,60}T.{0,60}'`: an occurrence that falls on a window's edge is cut |
| A large result | page 1 up to about 8k characters, then a `next` cursor that reaches every remaining row | everything at once |
| An empty result | files scanned and paths skipped (hidden, ignored, withheld), and the flag to try when the miss is the case or a literal reading | empty output, exit 1 |
| Several repositories | one call, one command per row | one command each |
| Secrets | masked before matching and redacted in what is shown; credential files withheld, and the reply says where | read like any other text |
| The input | the same command; `--json`, pipes, redirects and a second command are refused with the reason | the shell runs whatever it is given |

**Where `rg` wins:**
- **Speed:** `rg` is faster on 13 questions, by a median 2.07× on page 1.
  - Both run under 100 ms on 10 of 14.
  - The full Kubernetes scan takes 1.2 s against 0.6–0.7 s.
  - A sampled Kubernetes profile puts file-system calls (`lstat`, `open`, `stat`) at about half of `localSearch`'s CPU,
    and judging files for secrets at about 15%. `rg` does no judging.
- **Small result sets:** `rg` returns fewer characters, for example 980 against 1,479 for the regex, and 858 against 2,068
  for the three-repository count.
- **The withheld file:** Redis's `auth.json` is a command spec, not a credential, but `localSearch` withholds it by name and
  no flag lifts that. The reply names the folder and the reason, not the file.
