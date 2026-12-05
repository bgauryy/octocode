# Follow-up: continue the v20 token and quality work

Handoff written on 2026-12-05 for the agent who continues this work. It is self-contained: everything needed to go
on is here or in tracked files it links. Read it with [AGENTS.md](../../../AGENTS.md) and
[tool quality](TOOL_QUALITY.md). Delete an item when it is done; delete the file when the lists are empty.

## Bottom line

v20 costs 0.42 times v19 at equal or better quality, and is level with the `gh` CLI on GitHub questions with half
the tool calls ([final round](../../../packages/octocode-benchmark/results/rounds/20.0.0-2026-12-05-v20-final/README.md)).
The remaining cost is file reading after a hit. Wording changes did not move it; the next step is a native read
default, measured in a same-window A/B.

## First task: verify the tree

| What | State on 2026-12-05, 13:45 |
|---|---|
| Git | Nothing is committed. Changes sit in the working trees of `octocode` and `../octocode-mcp-host`. The owner commits, after the gates pass |
| Benchmarked build | Release `20.0.0+92775355`, native SHA-256 `e94ebe7a…2b8b`: all 16 gates, `dev e2e --tier all` (226 checks) and the replay (0 of 339 calls lose evidence) passed on it |
| Changes after that build | Three by this work, which passed 15 of 16 gates at 12:58 (the 16th, one doc link, is fixed): labelled secret rules leave versions and dependency specifiers alone; `localSearch` file and count views use the folder-group form and the alignment allowlist's `KEPT` list is gone; `bench analyze` reports the lines a session received twice. From 12:59 to 13:36 a second lane (`redaction-fix`) changed the same security files: the `token` label narrowed to auth names, a credential-file policy, `docs/SECURITY.md` |
| Verification | Not finished. At 13:43, on a tree quiet since 13:36, it compiled and the security (56) and runtime-base (1,193) tests passed; a `dev gates` run started then. At 13:50 the `redaction-fix` lane edited again (`providers/src/classification/jev/tests.rs`, `runtime-base/src/security/content/tests/sanitization.rs`), so that run does not cover the final tree. Not yet run on the combined tree: a clean `dev gates`, `dev e2e --tier all`, the replay, a release build |

Do this before anything else, in order, and stop at the first failure:

```bash
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
dev slots                 # another lane's name here means someone else is building: wait, never revert its edits
dev gates                 # 16 rows, the end-to-end local tier among them
dev build:dev && dev e2e --tier all      # every tool against fixtures, gh api, npm, OSV, deps.dev; CLI and MCP
dev bench replay <round manifest> --base <benchmarked build> --cand <new build>   # 0 calls may lose evidence
node packages/octocode-native/scripts/build-slot.cjs -- node packages/octocode-native/scripts/build-native.cjs --release
```

Then check three things by hand: a `package.json` with `"pbkdf2-password": "1.2.1"` reads back with the version
visible while `"password": "…"` is masked; `crates/runtime/tests/runtime_output_alignment/allowlist.rs` has no `KEPT`
list; `dev bench analyze` prints a repeated-lines table. Untracked `*.orig` files in `../octocode-mcp-host` are
`patch` backups: do not commit them.

## Results

One pass each, every arm fresh in one window on Claude Code 2.1.336, release build
([final round](../../../packages/octocode-benchmark/results/rounds/20.0.0-2026-12-05-v20-final/README.md); the
[same-version round](../../../packages/octocode-benchmark/results/rounds/20.0.0-2026-12-05-v20-same-host/README.md)
explains why earlier ratios were wrong).

| Round | Quality | Cost | Tool calls (failed) | Notes |
|---|---|---|---|---|
| v20 vs `gh`, 34 GitHub questions | 9.76 vs 9.47 | $4.28 vs $4.47 | 216 (1) vs 402 (15) | Level without the one `gh` session that ended without an answer; cost ratio 0.98 (0.91 to 1.06) |
| v20 vs v19, 68 questions | 9.88 vs 9.75 | $6.91 vs $15.06 | 355 (2) vs 621 (66) | Cost ratio 0.42 (0.38 to 0.48), lower on 68 of 68; local questions $1.77 vs $5.88 |

## What this work changed

| Area | Change |
|---|---|
| Row grammar | A numbered row is `N:text` (selected or matched) or `N-text` (context); a span is `A-B:text` (declarations, outlines, `[hits]` rows as `12-40:name (hits 15, 22)`); a match with context is its window alone; patches keep line number and tab. One writer and reader: `crates/runtime-base/src/response/numbered.rs` |
| Paths | Every path a local row states is accepted unchanged by the next call; listings group names under a folder key (`{"src/": [names]}`); a not-found names the base it resolved against. Property test: `crates/runtime/tests/runtime_local/path_rule.rs` |
| Reply rows | `lspSearch` and `astSearch` hits as one-line rows; one count-view form; `status` before `data`, disclosures and counts before evidence; a commit read states `login (Name <email>)`; long repository descriptions whole; no total on a listing window cut by size or time |
| Instructions | A legend for the row grammar; "size each read from a reply… never guess a window or reread"; "once each claim has its path:line or whole walk, write the answer itself"; a mistyped cursor is `correctInput`; GitHub code search is one search per `matchString` entry (GitHub reads `OR` as AND) |
| `clasify` | Declaration, section and hunk units packed into one request; the read opens the union of likely parts; yes at 0.7, no below 0.3, the band between read separately; question wording inline; provider errors classed by what the caller must do; evidence framed as untrusted text |
| Engine | A language server starts only after a session's first `lspSearch`, never in a one-shot run, and never downloads modules; the symbol cache is redacted before saving; a match in a huge file walks its windows with a cursor (107 s to 5 s on the test file); search candidates handed out in batches; the secret scan's lazy DFA limit raised (1.85 s to 0.15 s per 6 MB, spans identical); `--version --json` states the build profile |
| Skills | One research loop generated from the served instructions (`skills/common/tool-flow.mjs`, then `skills/common/build.mjs` after any regeneration that changes the instructions); triggers for research, PR review and debugging |
| Checks | `dev gates` includes the end-to-end local tier; the suite has one parser per row kind (`scripts/e2e/fixtures.mjs`); `bench analyze` prints each arm's host version, build profile, rate-limited sessions, timeouts, sessions without an answer and repeated lines |

## What was learned (measured)

| Fact | Number |
|---|---|
| Where an Octocode session's reply characters go | File reads about 70%; history items 16%; code search 10%; key names 4.4% of all reply characters |
| Where v20 spends more than a `gh` agent, by stage | Orient 3% of the gap, locate 7%, reads after a hit 73%, history 14%, calls after the last cited line 3%. Locating is already cheaper (26 calls against 57) |
| How agents read GitHub files | Explicit ranges 43% of file-read characters (about 80 lines each), match with context 21%, whole file 15%, match with block 10%, match alone 8% |
| Rereads of the same file | 35% of file-read characters; 44 of 49 range reads after a search guessed their window; a search reply's declaration span was copied into 21 of 123 range reads |
| Lines a session receives twice | 5.0% of reply characters: within one call 0.19%, same tool later 2.04%, across tools 2.77%, across pages of one walk 0. About two thirds on purpose (find, then read around); 65% are lines the answer cites |
| The `N:` / `N-` line prefix | 5.1% fewer tokens per reply; 9% fewer input tokens on 68 questions |
| Instruction and description rewrites | No change in session tokens (973,113 against 973,309 reply characters on the same 30 questions) |
| Smaller reply rows | 5.4% fewer characters on the replay sample (`lspSearch` -37%, listings -18.5%); under 1% on file reads, so sessions do not show it |
| Scoring before reading (`clasify`) | Keeps 70% of cited lines in 56% of the characters at one more model call; costs about $0.002 per 50,000 tokens scored |
| One more model call | Costs about as much as 5,000 to 10,000 reply characters |
| Sessions that end without an answer | 0 of 1,014 MCP sessions before 2026-12-03, 16 of 712 after, always on a final turn without thinking; 0 of 102 with the prompt sentence below |

## Benchmark rules that cost a day to learn

- Compare arms only when they ran in one window on one Claude Code version. Agent behavior changed on 2026-12-03
  without a version change (thinking tokens about ten times higher, output doubled); every ratio across that day is
  wrong, including "v20 costs 3.3 times `gh`".
- Run nothing else against GitHub during a round. A replay beside a round used up the code-search quota (10 a
  minute) and 15 searches were refused.
- Use release builds for timing. `dev build:dev` is a debug build, about six times the instructions.
- Keep the machine awake and on power (`caffeinate -i`); idle sleep ends sessions with exit code 124.
- End every arm's prompt with: "Your last message is the graded answer: write it out in full. A line saying you are
  about to write it counts as no answer."
- One pass varies by about 10% in tokens and 0.3 in quality: the same v19 build scored 9.47 and 9.75 two hours apart.
- A round is `dev bench run <manifest>`, `dev bench judge <manifest> first`, `… judge <manifest> swap`,
  `dev bench analyze <manifest>`; stored answers and verdicts are never overwritten, so a stopped round resumes.
  Manifests of the final rounds: `packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-05-final-*.json`. A pin
  is an installed package folder whose `octocode-mcp` binary is replaced by the build under test.
- A reply-shape change updates the end-to-end readers and the replay reducer
  (`packages/octocode-benchmark/harness/evidence.mjs`) in the same step. Extending the reducer can hide a loss: the
  end-to-end suite compares with ground truth and is the independent check.

## Working rules that were learned the hard way

- Two sessions can edit this tree at once. `dev slots` names the lane holding a build; file times show edits. Never
  revert another lane's edit; wait until its run ends and the tree is quiet, then run the gates once for both.
- Only one lane edits core and regenerates the contract. A regeneration carries every unfinished core edit.
- `cargo typify` runs out of memory (9 GB) on an `allOf` schema with a large variant: bisect the schema, do not retry.
- A lane that applies a patch file leaves `*.orig` backups: remove your own before reporting.
- A reviewer's finding is a claim: reproduce it first. Two engine findings and one listing defect had another cause
  than reported, and all 19 end-to-end failures of one run were stale readers, not tool defects.

## Open work, highest value first

| # | Task | Evidence and place | Done when |
|---|---|---|---|
| 1 | A read that is enough the first time: a match read returns the declaration around each hit by default, or leads with the hit map on one-page reads | Rereads are 35% of file-read characters; a forced `block: true` was measured at 1.16 times the characters, so shape it as a default with a bound. `crates/tools-shared/src/source_view/` | Same-window A/B, three passes: new input lower with facts and quality not worse; rereads per read fall |
| 2 | A hit moved into a `readHits` read loses the Markdown section around it | Two declared items in the final replay; `crates/tool-github/src/gh_search_code/` | The follow-up read states the section; the replay declares nothing for `ghSearchCode` |
| 3 | `lspSearch` sizes call rows before they become strings, so pages are underfilled | Seven rows moved to page 2 in the final replay; `crates/tool-lsp/` paging | Pages fill to their window; the page count on the replay sample falls |
| 4 | Rows outside the workspace still state `root` plus a path | Left by the path-rule change: fixing it repeats the root on every path unless grouped | The path-rule test covers them |
| 5 | `graphQuery` row compaction (`path` and `symbolName` repeat `id`; values equal on every row) | -15% measured, then reverted in part for the typify failure; `cycles` rows have no import line to cite | Regeneration passes with compact rows; a cycle finding carries its lines |
| 6 | `ghSearchHistory` `fields` scoped per row kind | A commit-only key asked on pull requests answers "No row has commitSha"; the text costs 217 to 331 characters over the ceilings | Fits by cutting repeated text |
| 7 | Reply-key leftovers | `matchKeys` in two shapes; `clientWaits` per row, never used; two outline keys; the `data` wrapper of the row envelope (0.4%, touches every tool) | Each lands with core, regeneration and native in one step |
| 8 | Engine timings and disk | Every wall time of 2026-12-05 came from a loaded machine or a debug build; about nine stores of 2 GiB each | A timing table per tool on a quiet machine with the release build; the stores' budgets sum to one constant |
| 9 | `clasify` leftovers | The provider request id is in error text, not a field; the live check script (kept outside git) forgot `--json` | A contract field with its native change; a live check whose verdict lines are true |
| 10 | Skills | The graph skill's description claims single-symbol callers, which belong to research; the engineer skill fires on any "implement"; plugin prompts are staged copies | Trigger tables pass on realistic requests |
| 11 | Examples that run anywhere | `lspSearch` and syntax-tree examples need a source file that exists in every repository | The examples run unchanged or say what they need |

## Tried and rejected, with the measurement

| Idea | Why not |
|---|---|
| Context lines on every search hit | Adds 224,000 characters to save 2,500 |
| A signature line on each hit | No read was avoided in the stored sessions |
| Smaller pages (2,000 to 6,000 characters) | Adds 19,000 to 63,000 characters and 29 to 133 calls |
| A cap on range size | A 60-line cap loses 519 cited lines |
| A match read forced before every narrow read | Breaks even |
| Compact or minified source by default | Agents asked for the exact view on 308 of 324 reads; comments are cited as often as code |
| Plain-text replies by default (`output.mcpResult: text`) | 22% less input, and 120 right facts against 134 of 160: find the cause first |
| Scoring as the normal way to read | Breaks even on files the agent already chose and misses 30% of cited lines; it pays for a long file with a narrow question |
| A server-side record of lines already sent | The warm daemon is shared by every session in a directory, requests carry no connection id, and the server cannot see what a model still holds. Try it only in an offline simulation with compaction and subagent cases (the simulator package AGENTS.md lists was removed on 2026-12-04; its row there is stale) |
| Merging overlapping lines inside one reply | Saves 0.14% and needs a cross-reference row agents would meet in one session of eight |
| One GitHub code search for several names | GitHub reads `a OR b` as AND: `HashMap` 9 files, `BTreeMap` 2, both with `OR` 0 |
| More instruction wording to shrink reads | Three wordings differed by at most 8%; the final rewrite changed nothing measurable |

## Rulings by the owner

- No evidence is dropped to save characters; a commit read keeps the git name and email beside the login.
- `mainGoal` and `reasoning` stay optional on every tool. No opt-in tools for grep.app, DeepWiki or Context7.
- A labelled secret rule never redacts a version or a dependency specifier; real password assignments stay redacted.
- The alignment allowlist takes no new entries: fix the reply or the rule instead.
- The surface ceilings are never raised (27,000 / 48,200 / 58,300 / 72,100 characters).
- The final comparison is one pass against each rival; do not start a paid round without being asked.
- Commits, pushes and every other git write are the owner's.

## Local records (not in git; useful while they last, not required)

Frozen builds in `.octocode/tmp/final/bin/`; benchmark campaigns and pins in `~/octocode-bench-20261202/`; the full
session log in `.octocode/tmp/swarm/plan.md`; every reply key with its use and verdict in
`.octocode/tmp/keys/*/inventory.md`; the provider's documentation digest in `.octocode/tmp/clasify/typesafe-digest.md`;
the day's reply-shape changes in `.octocode/tmp/lanes/K/shape-changes.md`; the last lane's file lists and gate
baselines in `.octocode/tmp/lanes/S/log.md`.
