# RFC implementation and recovery checks

## Decision

Keep the changes that recover scoped evidence. Defer any claim of lower cost per verified answer. The [comparison](README.md) missed the acceptance rule on both models.

## Hypothesis

The [previous run](../research-value-30/README.md) lost depth on both models and spent more input after cache on Astra. If an incomplete search preserves scope, path recovery advances without a repeat, and patch pages stop repeating totals, researchers should need fewer follow-ups for the same evidence. For package research, a release commit without a directory should lead to candidate manifests without guessing the repository root. Test these paths using default discovery, while preserving provenance and every requested row.

A pass requires fewer input tokens after cache, lower elapsed time and p95, with no decrease in quality, depth or joint support on either model. Reject any suggestion that leaves the requested revision, drops supported filters or treats unread evidence as absent. Keep existing limits. Revert any compaction that cannot reconstruct the original evidence.

## Review process

One implementer and one independent reviewer per task. Tests exercise the behavior without injecting benchmark prompts into the server. The frozen candidate and control used their default seven tools over bare MCP. Both report 20.4.0+3626dbb1. The binary digests distinguish them.

| Build | SHA-256 |
|---|---|
| Before | `a411fe4051056f5bc2e190bc89f3e6744fa80d15c9443560f6144d5c2bdb3a3e` |
| Candidate | `e69ae3ff06b71fa6fe191e2970bbc2d05934069e1b8d1adbc39dc321f41483bc` |

## Implementation and review

| Task | Implementer → reviewer | What changed after review | Independent result |
|---|---|---|---|
| T1 · Search | Search → History | Preserve revision and available filters in empty and incomplete searches. Keep alternative calls within the requested scope. | Six live walks on Axios v1.7.9 and Vue v3.5.20 retained partial status and reached their tree at the resolved commit. |
| T2 · Paths | Paths → Search | A failed case correction cannot justify a second read of the same bad path. Keep the parent suggestion and distinguish an unverified parent. Propagate provider errors. | File and directory probes on Vue and Axios followed eight suggestions at the requested commit. All 16 missing-target integration tests passed. |
| T3 · PR evidence | History → Paths | Remove repeated totals only if the summary carries the same facts. Reuse patch preparation. Check paths, text, numbering and thread identities. | Vue and Axios evidence matched the control and GitHub. One boundary test saved a page. Live page counts stayed unchanged. |
| T4 · npm | Integration → Paths | Keep an absolute registry path absolute. Reject .git components regardless of case. Preserve safe commands in a mixed map. | The registry, proposed listing and manifest agreed on the Changesets commit, package name, version and command. Neither researcher took the listing suggestion. |
| T5 · Guidance | Integration → Search | Limit the old/new path rule to PRs. Explain that two pages may fit together. Avoid implying a hard cap. | All 2,194 core tests passed. The generated text and actual discovery were checked separately. |
| T6 · Evaluation | Integration → History and Paths | Isolate the package sample. Separate uncertainty from contradiction. Keep anonymous grades and assignments per researcher. Reconstruct only provable MCP omissions in the CLI comparison. | The observer passed 30 tests. The end-to-end harness passed 14 tests. One exercised partial scope, conflicting values, single children and nested paths. |

### Coverage and cost

- **Negative claims.** A live check on sindresorhus/is at `e9c026c` returned a pinned listing. A single agent-authored batch checked all three source files, 2,240 lines in total, and the manifest exports. The index miss by itself was inconclusive. The server cannot know what an agent already read. The agent still chooses which files to batch. GitHub imposed a 45-second search wait on this separate control.
- **Paged patches.** On Vue PR 15035 the 8,000-character walk went from 54,621 to 54,476 observed bytes over eight calls. The mixed read went from 73,702 to 73,578 over ten calls. Repeated change totals fell from seven and six to zero. The 60,000-character one-call read stayed at 50,482 bytes. All eight selected Vue patches, nine Vue comments, the Axios PR 10644 README patch and four Axios comments survived. This is a small byte saving. There was no measured live round-trip saving.
- **Release identity.** The Changesets 2.29.7 registry commit `8c065c4313e06e13ce48d6681aa9a253d69f655f` lacks a registry directory. The suggested listing found 24 manifests in one response, including `packages/cli/package.json`. The manifest maps `changeset` to `bin.js`. No directory was invented. The [separate package pilot](pilot/README.md) measured actual adoption and the cost of follow-up reads.
- **Discovery.** The six GitHub readers grew from 16,035 to 16,036 bytes. Together with artifactSearch, the JSON tools array grew from 18,396 to 18,397 bytes and from 4,576 to 4,579 estimated o200k tokens. [Measurements](discovery.csv) use compact UTF-8 serialization of the actual default tools list. Provider counters include host prompts and caching. Do not subtract these estimates from them.
- **Scope.** The inventory covers 16 tools and 390 field entries. Inventory coverage measures classification of fields, not all possible combinations. Schema tests, focused tool tests and the end-to-end walks provide separate evidence.

## Engineering verification

The full native suite passed 12,090 tests in 24 binaries with 25 ignored. The first full run exposed a stale assertion about an ambiguous 404. The test now distinguishes a missing revision from an unverified parent. Core passed 2,194 tests, config passed 277 tests and its 17 script checks. Contract verification, static checks, documentation checks and skill checks passed. The paired reviews also covered a regex API migration, a shared static table, lifetime cleanup and the HTML parser’s stack of open nodes. A regression test checks that implicit closing tags preserve all text once in order. Static cleanup and test-reader corrections continued after the researcher binary was pinned. They were not used to change research behavior mid-run.

The [final end-to-end ledger](checks.csv) records 52 cases, 475 calls and 926 checks, with zero failed and zero unverified. Its 324 provider answers came from the replay cache. The new package case first caught missing reconstruction of a pinned SHA and tree totals. After the reader fix the full suite passed. A subsequent repeat during concurrent Rust builds hit a cold Rust hover timeout. The final repeat after those checks finished passed the Rust case in 9.2 seconds without changing its timeout. One transient failure remains relevant when running several builds together.

## Reproduction

Use the [headless comparison](../../HARNESS.md#run-two-persistent-agents) with local main revision `684c17db9cf8479e36c4b26095fb8b74ac34ac1e`. Use a new round and the same question order. Preserve the binary digest and isolated homes. The previous [comparison](../research-value-30/README.md) ran earlier and has different judge guidance. Its scores are not paired observations for this round. The current source tree also contained concurrent changes. A version number alone cannot recreate the tested binary.

For the engineering checks, build and pin the host binary with the development runner. Run `dev test:dev`, `dev check` and `dev e2e --tier all --bin <pin>`. Run the core tests in the sibling checkout and the config contract check in this checkout. End-to-end provider cases can use recorded answers. Live probes and headless research are separate.

## Narrowing a source probe

A separate MCP replay used the revisions Astra obtained on question 4. In the first batch only the Axios adapter query changed. Replacing the bare library name with its import syntax stopped the read from returning every comment that mentioned the library. The dependency and upstream reads were byte-equivalent after parsing. The first batch fell from 11,605 to 3,045 UTF-8 bytes in compact JSON. Its adapter excerpt fell from 179 lines to 27. It still showed the import, aliases, selected transport and request call. The second read was still needed to verify the custom-transport and zero-redirect branches. This comparison uses hindsight. It does not count as a saving in the benchmark.

| Evidence | Revision and source |
|---|---|
| Adapter import and aliases | [Axios adapter lines 16–66](https://github.com/axios/axios/blob/ff6f62894640782779f6aeefdc752f02acbed3b4/lib/adapters/http.js#L16-L66) |
| Branch and delegation | [Transport selection and call](https://github.com/axios/axios/blob/ff6f62894640782779f6aeefdc752f02acbed3b4/lib/adapters/http.js#L1262-L1409) |
| Upstream implementation | [follow-redirects protocol request and response handling](https://github.com/follow-redirects/follow-redirects/blob/0130c9ab9296132408319cf53b5e6bd47c055510/index.js) |

Reproduce the first batch through ghGetFileContent at those two commits. In the first row, match the quoted dependency section and package name in package.json with zero context. In the second, match `follow-redirects`, `httpFollow`, `config.maxRedirects ===` and `transport.request(` in lib/adapters/http.js with three lines on both sides. Repeat with the first term replaced by `from 'follow-redirects'`. In both batches the third row reads index.js with one line before and two after each of `function RedirectableRequest`, `_performRequest(`, `_processResponse(`, `prototype._performRequest`, `prototype._processResponse`, `nativeProtocol.request`, `new RedirectableRequest`, `exports = wrap` and `statusCode < 400`. Preserve the follow-up around `const configTransport =`.
