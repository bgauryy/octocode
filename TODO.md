# To do: check and release v20

How to check everything in this tree, in order, and what is still open. Run every command from the repository root.

```bash
export OCTOCODE_LANE=<your name>                              # names you in the build queue
dev()  { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
octo() { node packages/octocode-mcp/dist/index.js "$@"; }
```

| Step | What it proves | Time |
|---|---|---|
| [1. Set up](#1-set-up) | The tree builds with the local core | 5 min |
| [2. Gates](#2-gates) | Build, lint, types, contract, docs, all Rust tests, local end-to-end | 10 min |
| [3. End to end](#3-end-to-end-on-every-tool) | Every tool, on the CLI and MCP, against the source | 5 min |
| [4. GitHub search](#4-github-search-by-hand) | AND, OR and NOT answer what GitHub answers | 5 min |
| [5. Input spellings](#5-input-spellings) | Natural spellings run; refusals keep every filter | 2 min |
| [6. Benchmark](#6-benchmark-round-the-owner-starts-it) | v20 against v19 and `gh`, as an agent uses them | 3 h |

## 1. Set up

The contract in this tree was generated from core changes that are not published yet, so link the sibling core
(`../octocode-mcp-host`) first. Steps 2 and 3 fail on the published core.

```bash
corepack enable && yarn install
dev setup --install            # use the sibling core; undo with: dev setup --reset --install
dev build:dev                  # this machine only, debug build
octo --version
```

After a change in core: `dev contracts:regen`, then `dev build:dev`, then restart any running MCP server.

## 2. Gates

```bash
dev gates                      # one summary table; exit 0 means every gate passed
```

While working on one crate, run only its tests: `dev test:dev --crate octocode-tool-github`. `dev slots` shows who
holds the build slots.

The gates skip the long tests. Run them once before a release (4 min); on 2026-12-12 they found a paging defect and a
broken test that no gate had seen:

```bash
for crate in octocode-native octocode-tool-local octocode-tools-shared octocode-syntax octocode-lsp octocode-runtime-base
do dev test:dev --crate $crate -- --ignored; done
```

Two failures in `octocode-runtime-base` are expected: `disk_writer_process` is the child process of another test, and
`…_on_recorded_outputs` needs `OCTOCODE_RECORDED_OUTPUTS=<folder of saved replies>`.

## 3. End to end, on every tool

```bash
dev e2e --tier all             # stored GitHub answers; asks GitHub only for what is missing
dev e2e --tier github --live   # before a release: asks GitHub for everything
```

What a script cannot judge is in [CHECKS.md](packages/octocode-benchmark/CHECKS.md): usefulness of replies, leads
and refusals, tool by tool. Check GitHub tools first, then local ones.

## 4. GitHub search, by hand

GitHub's own rules differ per endpoint, and v20 hides the difference. Counts move with time; the relation must hold.

| Call | Must hold |
|---|---|
| `ghSearchRepo` `keywords: ["http OR grpc"]` | More rows than either word alone |
| `ghSearchRepo` `keywords: ["http", "NOT web"]` | No row whose name or description holds the word `web` (`WebAssembly` is another word) |
| `ghSearchHistory` issue, `BurntSushi/ripgrep`, `keywords: ["unicode OR pcre2"]` | The total of `gh api 'search/issues?q=repo:BurntSushi/ripgrep+is:issue+unicode+OR+pcre2'` |
| The same with `["regex", "unicode OR pcre2"]` | Fewer rows than `["regex"]`: the OR filters, it does not only rank |
| The same with `filters.labels: ["bug,question"]` | Either label; `["bug", "question"]` needs both |
| `ghSearchHistory` commit, `BurntSushi/ripgrep`: `["regex"]`, `["regex", "unicode"]`, `["regex", "NOT unicode"]` | The first total less the second is the third (2026-12-12: 155 − 11 = 144) |
| `ghSearchHistory` commit, `["regex", "unicode OR pcre2"]` | Refused, with one ready call that runs a search per combination |
| `ghSearchCode` `keywords: ["a OR b"]` | Read as alternatives, with a warning, when no file holds the text itself |
| `ghSearchCode` `matchString: ["x", "y"]` | Files holding either one, each file once |
| `ghSearchCode` `vercel/swr`, `keywords: ["useState", "NOT useEffect"]` | The `useState` total less the total with both (2026-12-12: 54 − 21 = 33) |
| `ghGetFileContent` `path: "crates/ignore/src/Walk.rs"` in ripgrep | Reads `walk.rs`, with a warning |
| `ghGetHistoryItem` issue with a pull request's number | Reads the pull request, with a warning |

```bash
octo ghSearchHistory '{"queries":[{"operation":"issue","owner":"BurntSushi","repo":"ripgrep","keywords":["unicode OR pcre2"]}]}'
```

Code search allows 10 requests a minute, the other searches 30. `gh api rate_limit` costs nothing.

## 5. Input spellings

Each of these runs at the first call ([all readings](docs/TOOL_DATA_CONTRACT.md#requests)):

```bash
octo ghSearchRepo    '{"queries":[{"keywords":["ripgrep"],"language":"Rust","stars":">500","sort":"stars"}]}'
octo ghStructure     '{"queries":[{"repo":"BurntSushi/ripgrep","path":"crates"}]}'
octo ghSearchHistory '{"queries":[{"operation":"pullRequest","repo":"pallets/flask","state":"merged"}]}'
octo localSearch     '{"queries":[{"rgCommand":"rg -n -m 2 \"fn main\" packages/octocode-native packages/octocode-config"}]}'
octo localFetch      '{"queries":[{"path":"AGENTS.md","matchString":"Git history","contextLines":2}]}'
octo structureSearch '{"queries":[{"operation":"files","path":"docs","sort":"bytes"}]}'
```

Each of these is refused, names the field to use, and shows no example that leaves the filter out:

```bash
octo ghSearchHistory '{"queries":[{"operation":"commit","repo":"pallets/flask","since":"2025-01-01"}]}'
octo ghSearchCode    '{"queries":[{"repo":"BurntSushi/ripgrep","keywords":["hyperlink"],"language":"Rust"}]}'
octo ghSearchRepo    '{"queries":[{"operation":"search","keywords":["ripgrep"],"filters":{"stars":500}}]}'
```

## 6. Benchmark round (the owner starts it)

Not run on the current code. The last full round measured the build before these fixes:

| 30 GitHub questions, 2026-12-12 | `gh` | v19 | v20 before the fixes |
|---|---:|---:|---:|
| Quality (0–10) | **9.73** | 9.60 | 9.60 |
| False statements | 2 | **0** | 2 |
| Cost | **$1.91** | $3.30 | $2.22 |
| Tool calls | 204 | 169 | **152** |
| Time | 853 s | 1,038 s | **834 s** |

1. Build the release binary, `cd packages/octocode-native && yarn build`, and freeze it with `dev pin`.
2. Follow [METHOD.md](packages/octocode-benchmark/METHOD.md): the same [30 questions](packages/octocode-benchmark/questions/github/README.md),
   a fresh agent per question, live GitHub, `claude-sonnet-5-5` with `--effort high`.
3. Run one arm at a time, in this order, with 30 minutes between arms: `gh`, v19, v20. Warm the prompt cache of every
   arm the same way: one question outside the set.
4. Judge blind with `claude-opus-5-5 --effort medium`. Ask a second judge, with the order reversed, for every gap of two
   points or more. The last round still owes that for questions 15, 26 and 30.
5. Read the transcripts of every question v20 lost. A wrong reply, a refusal or a missing lead is a defect: fix it with
   a failing test first.
6. Publish both rounds, before and after the fixes, in `packages/octocode-benchmark/results/rounds/<version>-<date>/`.

Documents to update from that round:

- [ ] [Version timeline](packages/octocode-benchmark/results/README.md) and the "Latest" table of the [benchmark README](packages/octocode-benchmark/README.md)
- [ ] The benchmark numbers in [docs/V20.md](docs/V20.md)
- [ ] The lean against full schema result in the [lean protocols README](packages/octocode-lean-protocols/README.md): $0.735 against
  $0.796 on 10 questions, quality 9.5 against 9.8, tool prefix 14,849 against 42,396 tokens

## Open, known limits

| Where | Limit |
|---|---|
| `ghSearchRepo` | A search without `owner` leaves forks out, as GitHub does, and the reply does not say so. A `fork` filter needs about 60 bytes of tool schema; 2 of 26,700 are free |
| `structureSearch` symbols | Outlines leave out `async`, `static` and base classes |
| `structureSearch` unresolved | Imports with a computed path are not listed |
| `lspSearch` callers | A test callback is labelled by its file, not by the test's name |
| `localSearch` | One command over several paths repeats the same error for each path |
| MCP over stdio | A line that is not JSON gets no `-32700` reply: the `rmcp` library skips it, and the next request is answered |
| Secret masking | Values over several lines and values built by string formatting are not recognised ([SECURITY.md](docs/SECURITY.md)) |

## Release

Publishing is the owner's step. Core first, then the platform packages, then `@octocodeai/octocode-mcp`
([development guide](skills-dev/octocode-dev/docs/DEVELOPMENT.md)). Remove this file when every step is done.
