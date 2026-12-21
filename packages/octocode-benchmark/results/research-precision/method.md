# How the comparison works

## What changed

Three Astra 6.3 agents alternated as implementers and independent reviewers for first-call guidance, the two file readers and history item output. The integration review covered the CLI and MCP parity reader and the benchmark observer. This comparison uses the [original decision rule](../research-batching/README.md) and the [same question bank](https://github.com/bgauryy/octocode/tree/684c17db9cf8479e36c4b26095fb8b74ac34ac1e/packages/octocode-benchmark/questions/github).

The [previous run](../research-batching/follow-up.md) spent 95.2% of estimated MCP reply tokens on GitHub file reads and history items. The 61.8% estimate for localFetch plus ghGetHistoryItem came from a [separate offline suite](../research-batching/astra-pairs.md). That suite includes repeated walks of a long Unicode line. The default GitHub server does not expose localFetch.

| First-call decision or output | Change | Safeguard |
|---|---|---|
| File evidence | The tool guidance distinguishes a condition with nearby lines from a whole declaration. | Keep exact content and line numbers as the default. |
| Large PRs | Identify paths from the file list when unknown. Select implementation and test patches directly when paths are known. | Agents choose scope. A request for complete evidence still requires every page. |
| File match windows | Restore omitted separator lines from the line numbers, including windows that begin with context. | Keep the hit and context markers. Keep ambiguous spans, suppressed blanks and incomplete context in their original form. |
| Filtered patches | Store labels once for compatible records containing match counts or full patch lengths. | Preserve every patch and explicit missing field. Leave split rows intact so text pointers still resolve. |
| PR batches | Share equal pull request fields across unambiguous single-PR rows. | Require equal number and head revision and compare each value separately. Retain row indexes and file selections. |
| Measurement | Read patch tables, shared PR fields and commit lists in the overlap observer. | Full and compact examples must give equal coordinates. Distinct repositories remain separate. The observer has no effect on the agents or token counters. |

See the [wire contract](../../../../docs/TOOL_DATA_CONTRACT.md), [lean presenter](../../../octocode-native/crates/cli/src/cli/lean.rs), [parity reader](../../../../skills-dev/octocode-dev/scripts/e2e/mcp-evidence.mjs) and [coordinate observer](../../scripts/overlap.mjs). The description source lives in the sibling octocode-core repository. The generated CLI presentation contains the new guidance.

## Controlled checks before scoring

Both frozen binaries were host builds of 20.4.0. Their SHA-256 digests were `01eb5e0051a2a8312cbf65f9826a050e4bfded61f74894ca5c9231a29edd1ba5` before this pass and `90580444e067be276205b0214dff5a790148205277796a4783a53d6684fb18fd` for the scored run. These builds come from a shared working tree. The previous agent benchmark used an earlier server. The new head-to-head comparison cannot isolate the causal contribution of each edit.

| Bare MCP probe | UTF-8 bytes before → after | Estimated tokens before → after |
|---|---:|---:|
| Startup instructions and seven tools | 18,786 → 18,771 | 4,673 → 4,671 |
| Vue PR 15035, two filtered patch selections | 7,164 → 6,816 | 2,164 → 2,069 |
| Express application, two context selections | 1,902 → 1,845 | 635 → 592 |

The catalog uses compact JSON with instructions and tools. Each live probe counts a JSON list containing one complete reply. Normalize volatile metadata, then expand each form independently. Both pairs restored equivalent evidence. All seven catalog entries agreed after removing descriptions.

- [Vue](https://github.com/vuejs/core/pull/15035/files) used `sections: ["patches"]` on both queries. Select `**/src/*.ts` matching `hydrate`, and `**/__tests__/*.ts` matching `expect(`.
- [Express](https://github.com/expressjs/express/blob/43fca52d28a422c8be48fd489cbd4f2d6152bab6/lib/application.js) used shared repository and revision, matching `router` and `app.route` with one line before and after.

The 52-case offline end-to-end suite used 324 recorded provider answers, 477 calls and 930 successful checks, with zero unverified. Core tests passed 2,195, CLI crate tests 702, config tests 277, launcher tests 74 and development script tests 259. The generated tool contract check, static checks, skills and documentation checks passed. The documentation check initially rejected an MCP-only path presented like a canonical field. The corrected documentation shows the lean JSON example and distinguishes the canonical representation.

## Measured sessions

Each of four independent [headless Codex sessions](../../HARNESS.md) used Codex 0.174.0 with low reasoning effort and one persistent thread. The model IDs were `gpt-6.3-astra` and `gpt-6.2-sol`. The sessions started together, each in an empty working directory with a private home, tool cache and conversation. Each received Q1 through Q30 from main revision `684c17db9cf8479e36c4b26095fb8b74ac34ac1e`, one question per turn. No answers, keys or prefilled catalog appeared in the research prompt. An unrelated ripgrep metadata pilot used separate homes and threads on the earlier build and is excluded.

The [common instructions](../../instructions/system.md) and [session instructions](../../instructions/session.md) were unchanged. The [gh agent](../../instructions/cli.md) used shell access, gh, npm metadata and local filtering. The [MCP agent](../../instructions/mcp.md) had the default bare server and no shell. The Octocode CLI was absent from both research arms. Provider caching stayed enabled. The host controls prefix reuse, including any shared prefix across independent sessions. The recorded opening requests show actual cache usage.

The [provider request counters](requests.csv) include the first request. Each turn reconciles against a difference of cumulative totals and the sum of turns against the final provider counters. Input minus cache is input minus cached input. Output is separate. First and later requests refer to position within each question. Agent input can include prior context many times. The [action estimates](actions.csv) use o200k_base over compact MCP arguments and returned text or shell commands and captured output. They cannot be subtracted from the provider totals. Provider counters do not attribute input or cached input to individual tools.

Session time adds startup once to the sum of turn times. Median and nearest-rank p95 use turn times alone. Parallel actions can overlap. An MCP action can contain multiple queries and a shell pipeline can contain multiple commands. Failed actions count actions with one or more detected errors. An error printed by a successful pipeline also has its own text flag. The [observer](../../scripts/metrics.mjs) checks exact duplicates, failed requests and retry links. Overlap metrics include only reconstructable revision and path coordinates. Zero exact retries does not rule out reformulated lookups. The research sessions, separate blind reviews and some verification work overlapped on this machine.

## Blind review

Astra and Sol judged each answer pair in fresh tool-free sessions using the [shared rubric](../../instructions/judge.md). The only extra format control was a JSON result schema for extraction. For each researcher model the answer order was randomly balanced 15 each way. The second judge received the reverse. Neither judge received agent names, tool assignments, timings or costs. The researchers could still mention an interface in an answer.

Scores average the two judgments per answer. Joint support means both judges found every material claim supported. A split means disagreement on support. The keys are revision-specific. A mismatch can require verification even when a claim is correct. Both judges received the same supplemental checks for the same answer pair.

- Q21 used [current LangChain routing](https://github.com/langchain-ai/langchainjs/blob/a0e1669cada3558eb9946d11ddc05eca07252a1a/libs/langchain/src/agents/ReactAgent.ts) alongside the older key.
- Q22 used all 61 commits of the [Axios comparison](https://github.com/axios/axios/compare/v1.18.0...v1.19.0). The supplement listed all 46 eligible lib file changes across 29 commits and included matching patches for the candidates named by either answer.
- Q26 used the [Zustand relocation notice](https://github.com/pmndrs/zustand/blob/e76346b36c1e29e4de747996748fda3b22cda6d9/docs/README.md), the [website tree](https://github.com/zustandjs/zustand-website/tree/cb539cf8a8414eb6b328a85c71f6bb346c71f0eb/docs/en/reference) and a full-file keyword check of the new create page.

This is one paired run per model. Question order and context reuse make questions within a session dependent. Treat differences as descriptive. A general performance claim needs independent repeat rounds.

### Independent checks after judging

Q26 cites two additional historical layouts. The [Astra gh revision](https://github.com/pmndrs/zustand/tree/9c6dff713a1d269e0f530eb2bd9536b8e63ae32e/docs) and the [Sol MCP v5.0.8 tag](https://github.com/pmndrs/zustand/tree/v5.0.8/docs) both have eight top-level directories. Both older create pages lack the middleware names. The [v5.0.8 middleware list](https://github.com/pmndrs/zustand/blob/v5.0.8/docs/llms.txt#L15-L22) confirms all six. A judge can flag a real reference when the supplied notes cover different revisions. These checks did not change any grade.
