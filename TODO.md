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
| [2. Gates](#2-gates) | Build, lint, types, contract, docs, all Rust tests, local end-to-end | 13 min |
| [3. End to end](#3-end-to-end-on-every-tool) | Every tool, on the CLI and MCP, against the source | 5 min |
| [4. GitHub search](#4-github-search-by-hand) | AND, OR and NOT answer what GitHub answers | 5 min |
| [5. Input spellings](#5-input-spellings) | Natural spellings run; refusals keep every filter | 2 min |
| [6. Benchmark](#6-benchmark-round-the-owner-starts-it) | v20 against v19 and `gh`, as an agent uses them | 15 min an arm |
| [Release](#release) | Core, then the platforms, then the launcher | Owner |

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
holds the build slots. The gates took 12 min 34 s on 2026-12-12 with both slots within reach; a build in another
repository that holds them adds its whole time. Nobody edits or builds in this tree while they run: a rebuild replaces the
binary under the tests.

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

Done for this release ([round](packages/octocode-benchmark/results/rounds/20.4.0-2026-12-12/GITHUB-30.md)):

| 30 GitHub questions, 2026-12-12 | `gh` | v19 | v20 before the fixes | v20 after |
|---|---:|---:|---:|---:|
| Quality (0–10), three arms judged together | **9.73** | 9.60 | 9.60 | |
| Quality, the two v20 builds judged together | | | 9.63 | **9.70** |
| Questions with a false statement | 2 | **0** | 2 | **0** |
| Cost | **$1.91** | $3.30 | $2.22 | $2.18 |
| Tool calls | 204 | 169 | 152 | **138** |

To run another one:

1. Build the release binary, `cd packages/octocode-native && yarn build`, and freeze it with `dev pin`.
2. Follow [METHOD.md](packages/octocode-benchmark/METHOD.md): the same [30 questions](packages/octocode-benchmark/questions/github/README.md),
   a fresh agent per question, live GitHub, `claude-sonnet-5-5` with `--effort high`.
3. Run one arm at a time, in this order, with 30 minutes between arms: `gh`, v19, v20. Warm the prompt cache of every
   arm the same way: one question outside the set.
4. Judge blind with `claude-opus-5-5 --effort medium`. Ask a second judge, with the order reversed, for every gap of two
   points or more.
5. Read the transcripts of every question v20 lost. A wrong reply, a refusal or a missing lead is a defect: fix it with
   a failing test first.
6. Publish it in `packages/octocode-benchmark/results/rounds/<version>-<date>/`, then update the
   [version timeline](packages/octocode-benchmark/results/README.md), the "Latest" table of the
   [benchmark README](packages/octocode-benchmark/README.md) and "Results" in [docs/V20.md](docs/V20.md#results).

## Open, known limits

| Where | Limit |
|---|---|
| Secret masking | A value with a blank in it, the later lines of a value in plain quotes, and a string that interpolates are not recognised ([SECURITY.md](docs/SECURITY.md)) |
| `localSearch` | The first page of a search over a whole source tree takes about twice as long as `rg` |
| `ghSearchCode`, `ghSearchRepo` | The first search is 0.5–1.0 s slower than in v19; the cause is not known yet ([V20.md](docs/V20.md#what-is-slower-or-different)) |

Decided, so not limits:

- **MCP over stdio:** a line that is not JSON gets no `-32700` reply. The `rmcp` library removed that reply because it
  caused a message storm in a real client ([issue 938](https://github.com/modelcontextprotocol/rust-sdk/issues/938));
  the next request is answered.
- **`ghGetHistoryItem`:** a later section of the same pull request states its title and author again, because the server
  keeps nothing between calls.

## Before the release commit

- [ ] Stop tracking the Scala language server's files, which hold home-directory paths:
  `git rm -r --cached .metals .scala-build` (both are in `.gitignore` now). An older copy has been on GitHub since
  2026-11-08, so this cleans the tree, not the history
- [x] Three stray backup files (`*.ts.orig`) are deleted in core; the commit there records it

## Release

Publishing is the owner's step, in this order:

1. Core 21.9.0 (`../octocode-mcp-host/packages/octocode-core`).
2. Pin it in `packages/octocode-config`, run `dev contracts:regen`, then step 2
   again. The generated contract must not change.
3. Every platform package, then `@octocodeai/octocode-mcp`: [publishing guide](packages/octocode-native/docs/PUBLISHING.md).
   npm serves 20.3.2 as `latest`, so the [upgrade note](docs/V20.md#upgrade-from-2032) has readers.

Remove this file when every step is done.
