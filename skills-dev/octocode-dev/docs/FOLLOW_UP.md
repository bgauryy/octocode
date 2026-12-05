# Follow-up: continue the v20 token and quality work

Handoff written on 2026-12-05 for the agent who continues this work. Read it with
[AGENTS.md](../../../AGENTS.md) and [tool quality](TOOL_QUALITY.md). Delete an item when it is done; delete the
file when the list is empty.

## Bottom line

v20 costs 0.42 times v19 at equal or better quality, and is level with the `gh` CLI on GitHub questions with half
the tool calls ([final round](../../../packages/octocode-benchmark/results/rounds/20.0.0-2026-12-05-v20-final/README.md)).
The remaining cost is file reading after a hit. Wording changes did not move it; the next step is a native read
default, measured in a same-window A/B.

## State

| What | State on 2026-12-05 |
|---|---|
| Git | Nothing is committed. Changes sit in the working trees of `octocode` and `../octocode-mcp-host`. The owner commits |
| Benchmarked build | Release `20.0.0+92775355`, native SHA-256 `e94ebe7a…2b8b`; all 16 gates, `dev e2e --tier all` (226 checks) and the replay (0 of 339 calls lose evidence) passed on it |
| After that build, not yet verified together | Three changes passed 15 of 16 gates at 12:58 (the 16th, one doc link, is fixed): labelled secret rules leave versions and dependency specifiers alone (34 wrong redactions on real manifests and lock files became 0); `localSearch` file and count views use the folder-group form and the alignment allowlist's `KEPT` list is gone; `bench analyze` reports the share of lines a session received twice. From 12:59 a second session changed the same security files and added a credential-file policy (`allow_credential_files`); the tree did not compile when this was written |
| First task | When the tree compiles: update the label list of the version test in `crates/security/src/detector/tests/versions.rs` to the labels the rules still read, then `dev gates`, `dev build:dev`, `dev e2e --tier all`, a replay against the benchmarked build with no call losing evidence, and a release build. File lists and baselines: `.octocode/tmp/lanes/S/log.md` |
| Open rulings | None. Every decision asked of the owner was answered (see "Rulings") |

## What was learned (measured)

| Fact | Number |
|---|---|
| Where an Octocode session's reply characters go | File reads about 70%; history items 16%; code search 10% |
| Where v20 spends more than a `gh` agent | 73% of the gap is in reads after a hit; locating is already cheaper (26 calls against 57) |
| Rereads of the same file | 35% of file-read characters; 44 of 49 range reads after a search guessed their window |
| Lines a session receives twice | 5.0% of reply characters; about two thirds on purpose (find, then read around); 65% are lines the answer cites; 0 across pages of one walk |
| The `N:` / `N-` line prefix | 5.1% fewer tokens per reply; 9% fewer input tokens on 68 questions |
| Instruction and description rewrites | No change in session tokens (973,113 against 973,309 reply characters on the same 30 questions) |
| Smaller reply rows | 5.4% fewer characters on the replay sample; under 1% on file reads, so sessions do not show it |
| Plain-text replies (`output.mcpResult: text`) | 22% less input and fewer right facts (120 against 134 of 160) in a stored round: find the cause before trying again |
| Scoring before reading (`clasify`) | Keeps 70% of cited lines in 56% of the characters at one more model call: pays only for a long file with a narrow question |
| One more model call | Costs about as much as 5,000 to 10,000 reply characters |

## Benchmark rules that cost a day to learn

- Compare arms only when they ran in one window on one Claude Code version. Agent behavior changed on 2026-12-03
  without a version change (thinking tokens about ten times higher, output doubled); every ratio across that day is
  wrong. `bench analyze` prints each arm's host version and marks a mixed round.
- Run nothing else against GitHub during a round: a replay beside a round used up the code-search quota. The analysis
  counts rate-limited sessions, timeouts and sessions that end without an answer.
- Use release builds for timing (`octocode-mcp --version --json` states the profile). `dev build:dev` is a debug build.
- Keep the machine awake and on power (`caffeinate -i`); idle sleep ends sessions with exit code 124.
- End every arm's prompt with: "Your last message is the graded answer: write it out in full. A line saying you are
  about to write it counts as no answer." Without it about 2% of headless sessions end on an announcement.
- One pass varies by about 10% in tokens and 0.3 in quality. The same v19 build scored 9.47 and 9.75 two hours apart.
- A reply-shape change updates the end-to-end readers (`scripts/e2e/`, one parser per row kind) and the replay reducer
  (`packages/octocode-benchmark/harness/evidence.mjs`) in the same step. Extending the reducer can hide a loss: the
  end-to-end suite is the independent check.

## Open work, highest value first

| # | Task | Done when |
|---|---|---|
| 1 | A read that is enough the first time: a match read returns the declaration around each hit by default, or leads with the hit map on one-page reads. A forced `block: true` was measured at 1.16 times the characters, so shape it as a default with a bound | Same-window A/B, three passes: new input lower with facts and quality not worse; rereads per read fall |
| 2 | A hit moved into a `readHits` read loses the Markdown section around it | The follow-up read states the section; replay declares nothing for `ghSearchCode` |
| 3 | `lspSearch` sizes call rows before they become strings, so pages are underfilled | Pages fill to their window; page count on the replay sample falls |
| 4 | Rows outside the workspace still state `root` plus a path | The path rule test (`crates/runtime/tests/runtime_local/path_rule.rs`) covers them |
| 5 | `graphQuery` row compaction: `cargo typify` runs out of memory on the `allOf` variant schema | Regeneration passes with the compact rows; `cycles` rows carry the import line |
| 6 | `ghSearchHistory` `fields` scoped per row kind: the text does not fit the surface ceilings | Fits by cutting repeated text, never by raising a ceiling |
| 7 | Reply-key leftovers: `matchKeys` one shape, `clientWaits` to telemetry, one outline key, the `data` wrapper of the row envelope | Each lands with core, regeneration and native in one step |
| 8 | Engine: time every tool on a quiet machine with the release build; one shared disk budget for the stores | A timing table per tool; the stores' budgets sum to one constant |
| 9 | `clasify`: the provider request id as a reply field; `--json` in the live check script | Contract field lands with native; the script's verdict lines are true |
| 10 | Skills: the graph skill's description claims single-symbol callers; the engineer skill's trigger; plugin prompts | Trigger tables pass on realistic requests |

Not to build: a server-side record of lines already sent to a connection. The warm daemon is shared by every
session in a directory, requests carry no connection id, and the server cannot see what a model still holds. Try it
only in `packages/octocode-agentic-simulator`, with compaction and subagent cases.

## Rulings by the owner

- No evidence is dropped to save characters; a commit read keeps the git name and email beside the login.
- `mainGoal` and `reasoning` stay optional on every tool. No opt-in tools for grep.app, DeepWiki or Context7.
- A labelled secret rule never redacts a version or a dependency specifier; real password assignments stay redacted.
- The alignment allowlist takes no new entries: fix the reply or the rule instead.
- The surface ceilings are never raised (27,000 / 48,200 / 58,300 / 72,100 characters).
- The final comparison is one pass against each rival; do not start a paid round without being asked.

## Verify the state before changing anything

```bash
dev() { node skills-dev/octocode-dev/scripts/dev.mjs "$@"; }
dev gates                 # 16 rows, the end-to-end local tier among them
dev e2e --tier all        # every tool against fixtures, gh api, npm, OSV, deps.dev
dev bench analyze packages/octocode-benchmark/harness/rounds/20.0.0-2026-12-05-final-gh.json   # needs the local campaign
```

Local records, not in git: the frozen builds in `.octocode/tmp/final/bin/`, the benchmark campaigns and pins in
`~/octocode-bench-20261202/`, the review notes under `.octocode/tmp/` (`swarm/plan.md` is the full log;
`keys/*/inventory.md` holds every reply key with its use and verdict; `clasify/typesafe-digest.md` is the provider's
documentation; `lanes/K/shape-changes.md` lists every reply-shape change of the day).
