# Should Octocode change page sizes, minify by default or drop batching?

**Keep batching and the current discovery page. Keep minification opt-in.** First protect evidence in automatic source views. Then test sharing repeated repository arguments. Larger pages pay off most when a reader needs the full patch.

This is a follow-up to the [30-question comparison](../README.md). Three reviewers examined pagination, minification and batching independently. We replayed reads on the same frozen MCP build, `20.4.0+3626dbb1` (SHA-256 `e69ae3ff06b71fa6fe191e2970bbc2d05934069e1b8d1adbc39dc321f41483bc`). No production defaults changed.

**Measurement boundary.** Tokens here are estimates using js-tiktoken o200k_base on the exact MCP text payload or compact JSON arguments. They exclude model messages, tool names, outer framing and caching. Fresh and warm refer to the tool process and its home. Provider prompt cache, answer quality and agent latency require a separate headless comparison.

## 1. Keep queries together when the reads are independent and share a revision

The [action log](../actions.csv) records 148 initial requests with 301 rows, plus two cursor calls. Of 89 batches, 71 read source files. Splitting every row mechanically takes 150 calls to 303. Several calls can fit in one model turn. A modeled flat input with required fields and an exclusive cursor branch saved only 23 out of 4,579 tokens in the seven-tool catalog. A looser schema saved 135.

| Pinned files | How sent | Fresh median ms | Warm median ms | Arguments | Replies |
| ---: | --- | ---: | ---: | ---: | ---: |
| 2 | Separate in sequence | 770.4 | 3.6 | 124 | 370 |
| 2 | Separate sent together | 848.4 | 2.0 | 124 | 370 |
| 2 | One batch | 461.9 | 2.3 | 119 | 382 |
| 5 | Separate in sequence | 1,836.0 | 8.5 | 310 | 812 |
| 5 | Separate sent together | 1,746.9 | 2.6 | 310 | 812 |
| 5 | One batch | 515.7 | 4.0 | 290 | 836 |

[All timings](batches.csv) cover authenticated `ghGetFileContent` over one stdio connection per trial. Parallel means all requests were flushed before waiting for replies. Server scheduling may serialize them. Three fresh processes and homes per combination, then a separate warm comparison with a priming round excluded and three measured rounds. Order rotated. Time ran from sending requests to reading the final reply, excluding initialization. Upstream caches were uncontrolled. The sample is small.

At [sindresorhus/is](https://github.com/sindresorhus/is/tree/e9c026c611c1160eaad50da00be4e676b626018f) we read from line 1 through lines 20, 20, 3, 20 and 10 of `source/index.ts`, `source/types.ts`, `source/utilities.ts`, `package.json` and `tsconfig.json` respectively. The two-file case used the first pair. Ordered content and minification flags matched across delivery modes.

The five-file batch cut fresh latency by 70% versus sending together. Arguments plus replies cost **four more tokens** before tool framing. On warm reads it lost 1.4 ms. Native [GitHub warm-up](../../../../octocode-native/crates/runtime/src/runtime/github/warm.rs) can share upstream work. Use one selector for several ranges of the same file. Keep separate calls for dependent steps or independent pagination.

**Experiment to prioritize.** Model a single owner, repo and immutable ref for a file batch, with path and ranges per row. Sharing those fields reduced estimated arguments from 119 to 82 tokens for two files and from 290 to 142 for five. This syntax is hypothetical. A flat singleton per file used 116 and 290. Measure the extra discovery cost and validate mixed revisions, ambiguity, authorization, partial row errors and cursor replay before adopting any shared scope.

## 2. Choose page size by how much evidence the answer needs

The [contract](../../../../../docs/TOOL_DATA_CONTRACT.md#executable-continuations) gives each query 8,000 characters automatically. Some bounded requests can fit in twice that. Explicit `responseChars` applies to the entire reply. Set it on the initial request and replay the returned `next.input` unchanged. Supplying 8,000 for a five-row batch can shrink its normal 40,000-character budget.

| Full [Vue #15035](https://github.com/vuejs/core/pull/15035/files) files and patches | Calls | Total reply bytes | Fresh / warm median ms |
| --- | ---: | ---: | ---: |
| Automatic | 8 | 54,476 | 534 / 114 |
| 8,000 | 8 | 54,476 | 547 / 115 |
| 24,000 | 3 | 52,007 | 459 / 37 |
| 32,000 | 2 | 51,200 | 456 / 21 |
| 60,000 | 1 | 50,482 | 421 / 11 |

All 45 walks reconstructed the eight files and 42,254 patch characters exactly once against GitHub at head `2c2b92d`. Three isolated homes and processes per size, two warm repeats per home. Times sum tool calls in each walk. First reply size rose from 5,900 to 50,482 bytes at 60,000. A single hydration patch took one call and 3,173 bytes at every size. Selecting two paths together instead of two patch queries reduced replies from 4,049 to 3,774 bytes for identical evidence.

**Where the two-page rule falls short.** The history tool can split a patch before the runtime checks whether the complete reply would fit. An isolated vdomInterop patch took two automatic calls (11,615 bytes total) and one 16k call (11,045 bytes). The contract's description of counted history sections is too broad. Trial the fit check on already-loaded patch data before issuing a cursor. Require one call for a fitting bounded selection, no extra upstream requests, no change to an explicit budget and identical patches across the full walk.

Prefer targeted paths for discovery. Try 24–32k for a known multi-page patch walk and larger only when all remaining evidence is wanted and fits. Two cursor calls in the agent log give little support for raising every default. They tell us nothing about whether agents should have continued.

## 3. Preserve exact evidence and make auto earn its cost

| Twelve code files | Page budget | Calls | First replies summed | All reply tokens |
| --- | --- | ---: | ---: | ---: |
| Content | 4,000 | 54 | 13,296 | 60,758 |
| Content | Automatic | 30 | 23,074 | 56,944 |
| Content | 16,000 | 21 | 37,969 | 55,488 |
| Auto | 4,000 | 43 | 13,682 | 49,999 |
| Auto | Automatic | 23 | 22,758 | 46,733 |
| Auto | 16,000 | 15 | 36,030 | 45,405 |

Explicit content at 16k saved 2.6% over full walks while increasing first replies 64.6%. At the default budget, auto saved 17.9% over full code walks and seven calls. Markdown and JSON stayed at 28,087 tokens and 20 calls in either view. Omitting the view can add outlines, so explicit content isolates the transformation.

[Local measurements](local.csv) cover 240 bare MCP `localFetch` walks with local tools enabled. Four files per extension closest to 1, 6, 14 and 30 decimal KB from tracked packages, developer skills and docs. Paths and SHA-256 digests identify the sample. Whole reads tested four views and two additional budgets for content and auto. Short reads used lines 1–20. We followed every continuation. All 60 whole content walks rebuilt the file hashes after restoring [omitted empty lines](../../../../octocode-native/crates/runtime-base/src/response/numbered.rs). Auto produced the same nonempty numbered evidence across budgets within that view. The CSV marks omitted settings as default. First and tokens count reply tokens, input counts argument tokens, bytes count UTF-8 reply bytes and minified counts pages.

**Small selections.** Auto reduced the 12 short code replies from 4,238 to 3,068 tokens, saving 4–183 per file and zero calls. Headers often contain documentation. Blanket disabling by file size loses savings on dense commentary and blanket enabling risks losing the answer. Keep short exact reads for quotations, contracts, safety notes and configuration. Consider auto for tracing implementation across larger source selections. Leave `output.minifyDefault` false. Turning it on selects [compact](../../../../octocode-native/crates/tools-shared/src/source_view/default_view.rs) even on omitted views.

### Failures to address first

* **Meaning.** A reader using auto could lose Python `# noqa` and Rust `/// # Safety` comments. Explicit compact also changed trailing spaces inside SQL dollar strings and shell heredocs. Preserve directives, documentation and literal contents. Fall back to exact when grammar support or parse boundaries are uncertain. Test these cases before broadening auto.
* **Small inputs.** The [selection gate](../../../../octocode-native/crates/tools-shared/src/source_view/view/select.rs) accepts five physical lines. Three blanks, a comment and a statement passed. Test a nonblank-line check and skip transformation when savings cannot cover the encoded overhead.
* **Already-minified CSS.** In complete `ghGetFileContent` walks, [Bootstrap](https://github.com/twbs/bootstrap/blob/6e1f75f420f68e1d52733b8e407fc7c3766c9dba/dist/css/bootstrap.min.css) grew from 247,008 to 248,195 bytes in 41 calls and [Font Awesome](https://github.com/FortAwesome/Font-Awesome/blob/c0f460dca7f7688761120415ff3c9cf7f73119be/css/all.min.css) from 115,785 to 116,260 in 21. The dense-source check misses some compact-only grammars. The savings check charges a single minification marker while each page pays it. Cover these grammars and estimate escaped text, numbering, repeated markers and continuations across pages. Avoid rendering the whole file twice just to decide.

## How to decide what ships

First replay edge cases and compare complete evidence by revision, path, line, match and patch. Then isolate one change at a time on the same 30 questions. Use separate headless sessions for each model and arm, default discovery and identical task prompts. Compare quality and depth blind, failures, median and p95 latency, input, cached input, input minus cache and output. Separate agents that stop after one page from exhaustive walks. Reject lost evidence, invalid continuations and quality regressions even when responses shrink.
