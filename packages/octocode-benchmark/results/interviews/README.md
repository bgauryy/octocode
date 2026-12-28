# When to choose Octocode MCP over gh

20 December 2026 · [First impressions and interview answers](interviews.txt) · [Session usage and attempts](usage.csv) · [Independent 20-question benchmark](../README.md)

**Start with the missing fact.** A package release, unknown source location or review patch often requires several linked reads. The interviewees preferred MCP for those tasks. A known repository's metadata, raw bytes or a simple list of PRs needs little interpretation. Direct gh usually sufficed.

## Decisions by tool

The recommendations below apply to the task in each row. Votes count the four completed initial interviews. The usage column comes from a different experiment, the [40 MCP answers](../tools.csv) to G01–G20 on Astra and Sol. One answer can use several tools. The agent chooses which tools to call.

| Tool | Pick over gh? | When and why | What gh does well | MCP answers / calls / failures |
|---|---|---|---|---:|
| `artifactSearch` | **Yes** for release → source | Resolve a published package or range to a repository, subdirectory and commit. Check the verification method before citing it. | Use `npm view` for the registry record and `gh api` for the tag. A GitHub search cannot identify an npm build on its own. | 8 / 8 / 0 |
| `ghSearchRepo` | **No** for known repository facts | Use search to disambiguate an unknown project or list candidates under one owner. Confirm upstream identity from a link. Skip discovery when the repository is known. | `gh api repos/OWNER/REPO` returns explicit canonical identity and structured metadata. | 0 / 0 / 0 |
| `ghStructure` | **Yes** for exploration | Check a ref, list siblings and locate tests before asking for content. Multiple paths or refs fit in a batch. | The contents or tree endpoint exposes raw object types and blob identities for automation. | 2 / 3 / 1 |
| `ghSearchCode` | **Yes** for locating a symbol | Identify likely files, line numbers and declarations. Supply a release ref to check candidates there. The candidate index still comes from the default branch. | `gh search code` is enough for a simple file list. Neither indexed search proves absence in history. | 1 / 1 / 0 |
| `ghGetFileContent` | **Yes** for targeted reading | Read numbered ranges, implementations or assertions at a pinned revision. Combine known paths and matches. | Use raw contents from `gh api` for exact whitespace or whole-file processing. | 29 / 59 / 4 |
| `ghSearchHistory` | **No** for simple PR lists | Use it to find IDs when the question spans commits, issues, PRs or runs. Filters and projections vary by operation. | `gh search prs` is direct for one title and state. A link or named JSON field is easier to interpret than a positional row. | 18 / 24 / 1 |
| `ghGetHistoryItem` | **Yes** for review and patch evidence | Start with a known number, SHA or run ID. Ask for the sections that decide the claim. Check patch sides and the merge revision. | `gh pr view` or one API read is enough for a single fact. Raw patches preserve diff formatting. | 33 / 59 / 1 |
| `ghCloneRepo` | **No** for one file, **yes** for repeated local work | Opt in for a pinned working tree and repeated local searches. Check the skipped paths before reasoning about absence. | A single contents request avoids materializing the tree. Repeated-work preference was hypothetical. | Disabled by default |

## What each model understood initially

| Choice for the interview task | Terra 6.1 | Luna 6 | Astra 6.3 | Sol 6.2 |
|---|---|---|---|---|
| Package → source | MCP | MCP | MCP | MCP |
| Repository search or metadata | MCP for discovery | gh for metadata | gh for metadata | gh for metadata |
| Tree or ref | MCP | MCP | MCP | MCP |
| Symbol search | MCP | MCP¹ | MCP | MCP |
| Targeted file read | MCP | MCP for lines, gh for raw text | MCP | MCP |
| History search | MCP | MCP | gh | gh |
| History detail | MCP | MCP | MCP | MCP |
| Clone | gh once, MCP repeatedly | gh once, MCP repeatedly | gh once, MCP repeatedly | gh once, MCP repeatedly |

¹ Luna compared the current index with a file at a different release. This supports a preference for discovery but cannot establish search accuracy. Its clone comparison checked a blob identifier without independently verifying the declaration text.

- **Terra** traced [p-map 7.0.3](https://github.com/sindresorhus/p-map/blob/2ba3a002acac080c60c47ca1dfa2fad3e17f5b7c/index.js#L281) and [PR 81](https://github.com/sindresorhus/p-map/pull/81). It understood discovery and pinned reads, recovered from a title search with no results and caught that the indexed SHA differed. The PR concerns abort cleanup, so it provides weaker evidence for the chosen skip symbol.
- **Luna** checked [p-retry 6.2.1](https://github.com/sindresorhus/p-retry/blob/0a288cc203d657eb20e317163ae21834b86ba1bb/index.js#L33) and [PR 59](https://github.com/sindresorhus/p-retry/pull/59). It understood the package handoff and patch selection. It questioned whether the whole enclosing declaration had been read. Its first session stopped after describing the tools. A fresh session asking for feedback after using them completed every lookup.
- **Astra** linked [p-limit 7.2.0](https://github.com/sindresorhus/p-limit/blob/7bdd25c703337360236722ed7d4da5ffadcb7a08/index.js#L95-L100) to [PR 88](https://github.com/sindresorhus/p-limit/pull/88). It understood the question but tried `type: "pr"`, flat line bounds and `include: ["patches"]`. The first was rejected, the second normalized with a warning and the third silently returned metadata.
- **Sol** traced [p-queue 8.1.0](https://github.com/sindresorhus/p-queue/blob/70dd11f35ae1853f002e017f3ed06a2497715d99/source/index.ts#L421-L441) and [PR 131](https://github.com/sindresorhus/p-queue/pull/131). It recognized a default-branch test missing at the pinned ref, correctly compared numbered patch assertions and found the history placeholders and enclosing-block warning confusing.

## Changes from the interviews

| Finding | Implementation and trade-off |
|---|---|
| PR file filters silently produced metadata | A file filter alone requests the changed-file inventory. A text search still takes precedence and reads patches. Explicit section choices stay intact. A filtered PR skips the general review menu. A previously ignored filter now requires the file lookup. |
| Exact repository reads lost the owner in compact output | Keep the canonical `owner/repo` together in direct rows, including after a rename. Multi-row listings can still share one owner. |
| Package evidence lost the release label | Details retain the resolved name and version. Summaries continue to omit exact input repeats. The description distinguishes tag evidence from package contents. |
| Agents guessed selectors | Show the PR operation and closed-state filter, distinguish patch sections from file globs, and give a working nested range example. The same example and blank-line warning apply to local reads. Keep validation strict. |
| Some results looked more complete than they were | Explain `atRef:false`, directory counts, the history row order, and withheld credential filenames in clone results. Preserve status codes, file evidence and pagination. The detailed prior-merge recipe moved to the history output schema. |

## Retest on the rebuilt server

Each model started fresh with the same package and interview instructions as in its completed initial session. Each could choose a different example. The questions were about expectations, inputs, when to use a tool, what evidence it returned, how the equivalent gh read compared, how failures were handled and what would prevent a retry. We asked each model to make a yes or no choice for its particular use.

| Agent | Preferred MCP in the retest | Preferred gh | Evidence and limitations |
|---|---|---|---|
| Terra | Package, tree, file, PR search and patch | Repository metadata and a path list | [p-map PR 77](https://github.com/sindresorhus/p-map/pull/77) matched the symbol more closely this time. The gh path list was shorter. The two PR searches returned different sets, so neither proved absence. |
| Luna | Package, tree, code, file, PR search and patch | Repository metadata | [p-retry PR 94](https://github.com/sindresorhus/p-retry/pull/94) was closed and unmerged. Luna distinguished main from the release. Its gh checks confirmed the blob identity and PR state, leaving the exact source lines and patch without an independent content check. |
| Astra | Package, tree, code, file and patch | Repository metadata and PR search | Same [p-limit PR 88](https://github.com/sindresorhus/p-limit/pull/88) and 7.2.0. Seven MCP calls, down from ten. Astra used the documented PR filter, requested the enclosing block and put the patch selector in sections and the paths in include. Its input minus cache still rose from 6,945 to 8,629. |
| Sol | Package, tree, code, file and patch | Repository metadata and PR search | On [p-queue PR 52](https://github.com/sindresorhus/p-queue/pull/52), Sol checked the setter and its assertion. It recovered from a partial tree by narrowing the directory and from two empty title searches by changing terms. Both interfaces missed the first terms. |

All four preferred MCP for package provenance, tree navigation, focused reading and PR patches. Three preferred MCP for symbol discovery. Terra preferred gh for a path list. All four chose gh for known repository facts. The split on simple PR search stayed two to two. The optional clone interviews ran separately before the changes.

| Four complete mixed sessions | Input | Cached | Input minus cache | Output | MCP calls | MCP failures | Sum of elapsed seconds |
|---|---:|---:|---:|---:|---:|---:|---:|
| Initial | 415,138 | 358,122 | 57,016 | 13,719 | 35 | 1 | 354.53 |
| Retest | 320,817 | 255,948 | 64,869 | 12,654 | 32 | 0 | 403.47 |

**Input minus cache increased by 7,853 tokens (13.8%).** Cached input fell by more than total input. Different agent choices and cache reads prevent attributing that change to the server. These numbers cover both interfaces and the interview answers together. The initial row includes Luna's completed retry. Its abandoned first attempt cost another 8,511 input minus cache and 467 output. All 17 sessions, including four blocked clone attempts, are in the ledger.

The retest had two empty MCP queries, both Sol's title searches. Five calls carried warnings about index coverage, omitted patches or enclosing blocks. Two shell actions exited nonzero. Luna quoted query strings after shell expansion failed and Terra removed an unsupported field from gh search. A successful call alone cannot establish that every relevant line was read.

## What still needs work

1. Measure search on ambiguous projects across maintainers and ecosystems. All four interviews used small JavaScript packages under one owner. In the scored benchmark one agent needed code search and none needed repository search. A forced call tests usability, and cannot measure spontaneous tool choice.
2. Separate requested range completeness from unread enclosing code in the reply. Keep line numbers, exact citations and a route to the remaining context. Agents still need raw gh for byte-level comparisons.
3. Test optional permalinks and labeled history projections against real citation errors and total model input. Adding URLs to every hit would duplicate request fields. Search refinement and exhaustive historical search need separate cost and coverage tests.
4. Compare cold and reused clone sessions across many files before making a speed claim. No tool approval setting was changed for normal users.

## How we checked the claims

Each interview ran with headless Codex 0.174.0, low reasoning effort, a fresh home and conversation, an empty workspace, one pinned stdio MCP server and read-only gh, npm metadata and shell filters. Researchers chose their own versions, symbol and record. The prompt explicitly required trying every tool. The answers are agent reports. I checked recorded calls, statuses, inputs and evidence against those reports. No Octocode CLI was used for the interviews. Separate engineering tests exercised MCP and CLI parity.

The package interviews used the seven default tools. For the optional clone interviews I enabled local tools, persistent storage and clone in disposable homes. The first four attempts were blocked because the headless host could not ask to approve a cache write. I configured approval for that one tool in the isolated follow-ups using [Codex's per-tool setting](https://developers.openai.com/codex/config-reference/). All four then cloned and read a file. Each saw `.npmrc` withheld. No fetched code was run.

The [ledger](usage.csv) includes incomplete and rejected attempts. Every row reconciles the per-request provider counters with the session. Input includes cached input, and input minus cache is their difference. Output is counted independently. A shell action can contain several commands. The exit status can hide a failed intermediate command, including shell glob errors from unquoted query strings. MCP failures count host-reported failed calls. Status-empty results and normalization warnings are separate. Both interfaces share the session, so these costs cannot be attributed to either one. No agent was given another agent's answers.

| Live stdio comparison | Before | After |
|---|---|---|
| PR 88 and PR 81 with only `include: ["index.js"]` | Both omitted files | `M +7 -0 index.js` and `M +16 -4 index.js` |
| Same PRs with a path that matched nothing | Metadata with no file result | Two explicit empty results with recovery, 0 of 4 and 0 of 1 files |
| Same PRs with explicit patches for index.js | Two patch arrays | Both arrays identical |
| Direct lookup of both upstream repositories | Bare names | Both names include the canonical owner |
| Two npm releases in details | Name and exact version omitted | Both identities present, commits unchanged |
| Same releases in summary | Compact rows | Same evidence, excluding the observation timestamp |

The six GitHub readers together fell from 4,020 to 4,008 o200k tokens in the actual stdio catalog. Adding the package tool brought the total from 4,560 to 4,569 tokens. The seven definitions grew from 18,269 to 18,361 bytes, and startup instructions stayed at 405 bytes. These count compact JSON using the same serialization before and after. The separate contract budget test uses the core schema representation and measured 16,378 bytes and 4,042 tokens on the GitHub preset. No structural input differences were found.

The initial binary's SHA-256 was `0728736f1053db35f936193d41356952ca85fba1b8dd3cd74c6eede2e1b94385`. The retest used `5937a9bc3f1dbfb466b08cce796205b0cc21502d8843e70b71569485b525c22a`. Both identified as `20.4.0+e0ec3e60`. The separate 20-question results predate these changes.

The GitHub end-to-end suite passed 310 checks across 30 cases and 139 calls on the retest binary. Provider responses included 315 recorded and two live answers. The interviews and direct stdio comparisons used live public repositories.
