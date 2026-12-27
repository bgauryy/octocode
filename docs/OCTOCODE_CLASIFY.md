# Classify files and search results

Use `clasify` to decide which sources to verify first. For example, search for "test", then prioritize passages that give a runnable test command. Read short lists, simple charts and known spans directly.

MCP lists `clasify` only when [trusted configuration](CONFIGURATION.md) supplies a nonblank `OCTOCODE_TYPESAFE_KEY` or global `classification.api` and the session allows the tool. A workspace key cannot enable it. An explicitly blank process key disables it even with a saved key. The tool list, descriptions, instructions and research guide follow the same decision at startup.

## Quick start

**Try it without credentials.** From the Get Started, Research, Brainstorming or Workflows skill directory, run the [offline exercise](../skills/common/references/rank-sources.md#try-it-offline). It generates a preview request using synthetic data. For a live workflow, use the steps below when setup is authorized.

1. Save your provider key with `octocode-mcp config set OCTOCODE_TYPESAFE_KEY --stdin`, then restart your MCP client. [Key setup](AUTHENTICATION.md#classification-key-clasify) · [Change the provider](CONFIGURATION.md#change-the-classification-host)
2. Check the key without billing: `octocode-mcp clasify '{"queries":[{"operation":"models"}]}'` lists the provider's models. Run `octocode-mcp schema clasify --view variants` for every operation; discovery is free.
3. From a project containing a README, preview a question locally. Check the destination and request ceiling. With approval, remove `preview` to receive the probability and provider usage.

```bash
octocode-mcp clasify '{
  "queries": [{
    "operation": "evaluate", "preview": true, "maxRequests": 1,
    "source": {"tool": "localFetch", "query": {"path": "README.md"}},
    "questions": {
      "tests": {"type": "noul", "instructions": "Does the README give a shell command for running the test suite?"}
    }
  }]
}'
```

### Preview the scope before reading

A local file preview reports `selection.scope.lines` and the section count when applicable. Named local resources report scope by key. A local search preview reports the unit count and flags `hitsWithoutContext` when the search returned only matching lines. If the action is outside the match, add context to the search and preview again. A path or enclosing symbol alone does not include the implementation.

A `localSearch` or `structureSearch` preview prices the tool's first page only. When more rows remain, a warning says so: each later page is judged and billed again when the live reply's `next` walks it, and `maxRequests` bounds the whole walk. A preview of a search with several questions warns that each hit's window bills once per question (see [Billing](#billing)). Previews of GitHub and `lspSearch` sources state no price: the source is fetched only when the call runs.

To inspect screened local captures, keep `preview: true` and add `view: "details"`. The normal preview still shows caller-supplied content, questions, selectors, `mainGoal` and `background`. Remote inputs remain selectors. A live call reads its sources afresh. Check the selected data again if it changes.

### Choose a source

| Evidence you have | What to pass |
|---|---|
| A known file or image | Use a `localFetch` or `ghGetFileContent` query as `source`. Pin GitHub reads with `ref`. Use ranges for text and the whole file for PNG or JPEG. The source takes the file and its `ranges` only, in the same forms the reader takes (a text holding the ranges array too). `matchString`, `contextLines` and `regexEngine` are refused, and the refusal says why: without them the source is the whole file, judged and billed whole. Its example is your own row (questions, owner, repo, path, `ref`) with only those fields removed. To judge only what a match read returns, read it first and send its lines as `ranges`. |
| A public web page | Set `source` to `{"url":"https://example.org/guide"}`. A fragment selects one HTML section. |
| Search or listing results | Pass one supported tool's query row as `source.query`. Run `octocode-mcp schema clasify --view query` for the source types. |
| Text that refers to an image | Put the image in `assets` and name its key once in `content` (for example `{"img":"chart_ref"}`), then refer to `` `img` `` in questions; repeating a key embeds another copy of the image. Put a key only in a question to keep it scoped to that question on split, and use distinctive keys so they do not match ordinary words. For a single image with no extra text, pass the file directly as `source`. |

A fresh evaluation sends your questions and selected evidence to the configured provider. A `noul` answer estimates the probability of yes. Use `next.read` when offered to open the source lines behind the answer. For an image, the provider receives its pixels. [Privacy and provider settings](SECURITY.md#classification-egress)

### When scouting pays

`clasify` is a scout: it judges text you have not read yet so that you open only the parts that matter. It pays when there is a lot to read and the question is narrow:

- a long file and one specific question (where is the retry policy? which function parses the header?);
- many search hits or listing rows;
- a patch, a discussion thread, a log, a web page, an image.

Read a few short hits directly. If a known marker already identifies the deciding block, fetch that block. Exact tools own spelling, counts, symbols and identity.

Measured on 10 public files that agents had already chosen to read (2026-12-05 review): the parts judged 0.7 or more held 70% of the lines the agents went on to cite, in 56% of the characters, for one extra provider request per file. The scout saves the most on long files with a narrow question and the least on files the agent would have read whole anyway.

### Rank a mixed research shortlist

For papers, GitHub excerpts and other text you already hold, use `evaluate` with a `content` array, `each:true` and `view:"details"`. Ask a separate `noul` for the finding and for a possible counterexample. Sort each question independently so a strong objection stays visible. If each item must go to one destination, use a `choice` and a same-item fit question.

The [offline helper](../skills/common/references/rank-sources.md#verify-and-resume) groups leads in `nextReads`. Verify every listed question at the original source before supplying checked references to advance the queue. Rankings and unresolved items remain available for handoff. See the [paired agent study](../packages/octocode-benchmark/results/clasify-research/agent-results.md) for the trade-off between fewer reads and extra latency.

Keep the generated question keys unchanged. They identify the ordered excerpts, local citation map, questions and settings used to prepare the batch. This catches accidental reply swaps, including equal-sized batches. It cannot detect a hand-edited request that retains an old key. Change the inventory and regenerate the preview instead. Older untagged replies cannot be joined safely by the helper.

### How a file is judged

A text source (a local or GitHub file, a range selection or a web page) is cut into parts at its own edges: declarations with their doc comments, Markdown sections, diff hunks, paragraphs. A Markdown file or a web page is cut at its headings: a section that fits stays whole, an oversize one opens into its subsections, and only an oversize section without subsections is cut, at paragraph edges. Each text part is named by its innermost heading. Every part is asked every question, and the parts share requests: a file that fits the provider's windows (64k tokens a request, 32k a question, unless `longContext: true`) is one request. Requests are packed by the tokens the provider reports: what its prompt costs at each question count, and how many tokens a byte of text costs, are learned apart from its replies. Before this home's store (`~/.octocode/cache/judgment-windows`, shared by every binary on the home, kept 7 days) holds a reply for the model and window, a plan uses a stated prior instead: 0.4 input tokens a body byte (2.5 bytes a token) and a provider prompt of 512 tokens a request; the first reply replaces it. The two bases can plan the same row differently, so a price refusal names the basis it used: the prior, or what N taken requests taught (in tokens a byte). Measured on 2026-12-16: a 5,098-line Python file is 5 requests on a cold store and 3 once warm, billing about 75,000 tokens either way, where the build before was 21 requests and 83,216 tokens; a 1,788-line JavaScript file is 1 request and 17,575 tokens (before: 4 requests, 19,367 tokens). A part the window still refuses is split in two and judged again; the reply names every part split so.

The row answers each question once (its highest part names `lines`), lists the parts ranked by their answers under `sections` (`342-428 login=0.9`: the part's lines, then its answer to each question), and counts them under `coverage`. A summary leaves out the parts whose every answer is below 0.3 and counts them in `coverage.quiet`; `view: "details"` lists them all.

### Write a question for `clasify`

- State the task in `mainGoal`. Explain domain terms and helper behavior in `background`. Both reach the provider. The caller’s private `reasoning` stays local.
- The suggested file read takes the union of high-scoring parts across questions. Keep only questions whose answers would change what you open.
- One condition per question, stated as what a matching part shows: "This code retries a failed request.", not "Is this about retries and timeouts?". Ask two conditions as two questions and combine the answers yourself.
- Phrase it so that high means yes. Avoid negations ("does not", "is free of") and exclusions ("not test code"): narrow the source instead.
- Put the boundary in `criteria.true` and `criteria.false`: what counts, and the nearest case that does not.
- To pick one of several candidates, ask a `choice` with one label per candidate and a `noul` asking whether any of them fits. A choice always picks a label. Check that the same part also scores high on the companion question. A high score elsewhere cannot validate that choice. Explicit `unknown` votes abstain in the section combiner.
- For graded relevance, ask a `score` whose levels describe situations ("cited for one detail", "defines the behavior asked about"), lowest first.

For example, this preview separates scheduling a retry from merely recording an error. Supply definitions only if you know them from the project.

```json
{
  "mainGoal": "Find where rate-limited jobs are retried.",
  "queries": [{
    "operation": "evaluate", "preview": true, "maxRequests": 1,
    "source": {"tool": "localSearch", "query": {"rgCommand": "rg -C 2 429 src"}},
    "background": "queue(job) schedules another attempt. drop(job) ends delivery.",
    "questions": {
      "retry": {
        "type": "noul",
        "instructions": "The 429 branch schedules another delivery attempt.",
        "criteria": {"true": "Requeues the job.", "false": "Only logs or counts the error."}
      }
    }
  }]
}
```

### Read the answers

A `noul` is a probability of yes. The provider documents 0.7 and 0.3 as the starting thresholds:

| Band | `noul` | What the row does |
|---|---|---|
| yes | 0.7 or more | `next.read` opens these parts, each its own range |
| unsettled | 0.3 to below 0.7 | `next.readUnsettled` opens them apart, pinned as `next.read`; with no yes, `next.read` opens them |
| no | below 0.3 | left out of a summary and counted in `coverage.quiet` |

A hint names the lines of each band. For a file with every part below 0.3, `next.read` opens each answer's highest part, the nearest miss, so a negative can be checked where it came closest. A 0.5 means the evidence does not settle the question, not "medium": for degree, ask a `score`. Raise the yes threshold when a false yes is costly, lower it when a missed one is.

Answers are calibrated across many predictions, not proof for one: read `next.read` before citing a part.

## Filter search hits

```bash
octocode-mcp clasify '{
  "queries": [{
    "operation": "evaluate", "maxRequests": 1,
    "source": {"tool": "localSearch", "query": {
      "rgCommand": "rg -C 2 test README.md"
    }},
    "predicates": ["This passage gives a command to run the test suite."]
  }]
}'
```

Search hits scoring yes lead to `next.read`. If only unsettled and low hits remain, `next.read` opens the unsettled hits. When both yes and unsettled hits exist, the latter open through `next.readUnsettled`. Follow numbered reads for additional files or ranges. All-low search results offer no hit read. These reads do not rerun Jev.

A hit's read opens the lines the hit was judged on: its context window as the search listed it (`-C 6` opens six lines each side), never less than two lines each side, plus the first line of its enclosing declaration as a separate range. Size `-C` to cover the lines that decide the question: the read follows it.

Search-hit scores appear under `files[path][line]`. Key `p1` answers your first predicate, `p2` the second. A low score can help you prioritize reading. Other row-based sources, such as a list of paths, return answers under `units`. Hits from several files share provider requests, each question naming its path and line. Each hit's window travels inside every question that asks of it, so a hit page bills its windows once per question ([Billing](#billing)).

## Scout by tool

1. **Retrieve.** Keep the original order, revision and source identifiers. Read a short list directly. Scout when a change in order could save reads. Check the active schema’s `source.tool` options first.
2. **Preview.** Check the evidence window, destination and allowance. Widen missing context before spending. Only send approved material. Preserve low scores with `view:"details"` when comparing candidates.
3. **Rank.** Ask a `noul` for the deciding fact. Ask separately about the strongest alternative. For a single route, require a fit check on the same unit as the `choice`. For a chart, verify the axes, units and any exclusions against the original.
4. **Verify.** Use the offered reads or reopen the original. If a read fails, try the strongest unopened recommendation that fits the task, then return to the exact list. Reconcile quiet, omitted and failed units before claiming coverage. Use exact tools for identity, counts, spelling and absence.

The sizes below are historical starting points from a 2026-12-16 break-even model. Compare verified answers at equal read budgets on your own workload. Include preview time and provider costs.

| Tool as `source` | As built | Scout when | Ask | Verify a yes | Check a no |
|---|---|---|---|---|---|
| `localSearch` | Works. A hit's read opens its judged window. | ≥ 20 hits at `-C 2`, ≥ 8 at `-C 6` | One `noul` with criteria. Set `-C` to cover the deciding lines (catch handlers: 42/1/1 TP/FP/FN at `-C 6`, 10/5/33 at `-C 0`). | `next.read`; `localFetch` `block: true` at the hit | `next.readUnsettled` (34% of unsettled answers were true); an exact search for the deciding token |
| `localFetch`, `ghGetFileContent` | Works. More questions cut the file into fewer, coarser parts. | A file over about 8k characters whose deciding block `matchString` and `view: symbols` cannot locate | One narrow `noul` per call. Logs: `collapse`. Images: `assets`, presence before `box`. | `matchString` + `block: true`; on GitHub at `commitSha` | `matchString`: `matchNotFound` shows absence at that ref |
| `structureSearch` `symbols`, `match` | Works. Each declaration is judged on its own text, keyed by its start line, with a read at its span. Retest: `symbols` 77 of 77 declarations judged, recall 0.98, precision 1.0; `match` recall 0.87, precision 0.89. | ≥ 10 spans of ≥ 25 lines | A `noul` whose `criteria.false` names the helpers | `next.read` at the span | A `structureSearch` rule |
| `lspSearch` `callers`, `callees` | Works. Each caller's span is judged on its text, with a read at the span. Retest, 37 callers and 5 questions: 57/2/10 in 4 requests (83,212 input tokens). `sections` over the same spans measured 59/0/8 in 2 requests. | ≥ 10 callers of ≥ 25 lines | A `noul`; `criteria.false` names the near misses (`.ok()?`, `is_ok`, a fallback) | `next.read` at the span | `localSearch` for `?` or `map_err` at the call line |
| `ghSearchCode` | Works. Every hit a row lists is judged with its text (retest: 99 of 99 listed hits judged; before the fix, a measured page had 2 of 9 judged). Hits a cut row states by number only are not judged; see below. | ≥ 20 hits kept by meaning | One `noul` with criteria; `contextLines` covering the deciding lines | `ghGetFileContent` at `commitSha` | The related reads of the unjudged hits; or `ghStructure` `materialize: true` or `ghCloneRepo`, then `localSearch` |
| `ghSearchRepo` | Works; rows have no read. | ≥ 10 candidates judged on description or topics | One `score`, or a `noul` with criteria | The README through `ghGetFileContent` | The README of the unsettled rows |
| `ghSearchHistory` | Works. Rows packed into one request can bleed into each other's answers. | ≥ 25 pull request or commit rows judged on title and body | One `noul` with criteria | `ghGetHistoryItem` for the yes rows; judge a lone confident outlier again alone | Filters, keywords, the files list |
| `ghGetHistoryItem` | Works. It walks the item's pages as far as the row's request budget covers and judges one unit per hunk, keyed `<number>:<path>:<hunk start>`; a file cut across pages is joined first, and a stop never splits a hunk. Retest, every reply walked: 21 of 21 hunks on pallets/click#3877, 42 of 42 on geneweb/geneweb#3141 (5 replies), 15 of 15 and 43 of 43 on nodejs/node#67070 with `include`, each judged once. | An item over one page with ≥ 15 hunks; set `maxRequests` for the whole walk | One `noul` per kind of hunk | `next.read`: a `ghGetFileContent` read of each file's yes hunks at the item's head commit, its ranges the lines each hunk adds (a hunk that only removes lines: its old lines at the base); `next.readUnsettled` the same for unsettled hunks | The files list |
| `artifactSearch` | Works. | ≥ 25 candidates | 1–3 nouls whose `criteria.false` names the near miss; combine their bands | `resolve`, `ghStructure`, `securityCheck` | The row fields, `resolve` |
| `url` | Works; the page is cut at its headings. | A page over about 8k characters | 1–2 questions; `sections` over `#fragment` urls | `next.read` | `next.readUnsettled` |
| `ghStructure` | Indirect | Named paths | Pin a file or materialize selected paths for local search | Read at the resolved revision | Check tree and ref |
| `ghCloneRepo` | Indirect | Broad repository exploration | Search the checked-out paths locally | Verify the checkout and spans | Check clone scope |
| `graphBuild`, `graphQuery` | Indirect | Many candidate callers or dependencies | Use snapshot paths to locate source spans | Check edges against source and resolve symbols with `lspSearch` | Check freshness and unresolved edges |
| `securityCheck` | Indirect | Keep advisory decisions in this tool | Only scout separate public documentation if useful | Match package, version and advisory | Check provider coverage and errors |
| `clasify` | Indirect | Never nest judgments | Read the original source behind a lead | Check the deciding fact and its rival | Review gaps in the original inventory |

For screenshots or browser captures use an approved PNG or JPEG through a file reader. For text and an image together use `assets` and reference the image key once in `content`. Read any exclusion rule before comparing regions. Ask about presence first. Even a confident yes can yield a box that includes adjacent objects. Check its edges against the original pixels.

A `structureSearch` or `lspSearch` source reads each listed file once, whole, through the same reader and redaction as `localFetch`. A file that cannot be read, or no longer holds the listed lines, keeps its rows: a warning names it and says those rows are judged on name and span only.

A `ghGetHistoryItem` source joins the parts of each changed file before judging its hunks. With `maxRequests`, the walk reads as far as the remaining allowance covers. Without it, the walk starts with the one request the source names. If the budget or capture limit stops the walk, the warning identifies where it stopped and which windows remain unjudged.

While budget remains, the top-level `next` resumes at the first unjudged hunk and bills again. When the walk has spent its full allowance, it stops and offers a separately priced `next.confirm`. Run that call only to approve the stated increase. If the next page needs more than the remaining allowance, it can return `classificationOverBudget` without sending a request. Its confirmation prices the page under the raised ceiling.

The next page starts at a hunk header even if `include` narrowed the item to one file. A single hunk larger than the page budget stays whole and is priced or refused with its price. Only a hunk that exceeds the capture limit needs judging in parts. A warning identifies it. If GitHub lists fewer changed files than the item contains (`providerFileLimit`), a warning counts those beyond the list. No continuation reaches those files.

### Hits a `ghSearchCode` row states without text

A cut `ghSearchCode` row lists some hits with their text and states others only by line number (`matchedLines`). Only listed hits are units. For the others, a warning gives the count per file and says they were not judged, and `related` holds `ghGetFileContent` reads at the row's `commitSha` that open each such hit with `contextLines` around it (at least two lines each side). These reads are plain `related` calls, not `next` continuations, and nothing else marks them required: before you treat such a search as complete, run them and judge those lines.

### Reading a split evaluation

Follow the top-level `next.input` unchanged until the display pages finish. Join each query's `rowPart` pieces in order. Once a question's answer has been delivered, a later part can contain `answers: {}` alongside more sections. Keep the earlier answers and collect the remaining sections, including those inside named resources. A complete evaluation still requires answers.

## Patterns

These follow the provider's documented patterns ([TypeSafe patterns](https://docs.typesafe.ai/patterns.md)). Each maps to one `clasify` row.

| Goal | Row | Why |
|---|---|---|
| Scout before reading: many hits, files, a long thread or patch | `evaluate` with the search or read as `source`, then read only `next.read` | Judging is cheaper than reading only when there is a lot to read. For a few short hits, read them directly. |
| Ask several things about the same evidence | One decision question whose yes you will read; add a question only when its answer changes what you open | On search hits each question bills every window again (6 questions cost 5.0x one). On a file, 6 or 7 questions cost 1.08–1.98x one, but more questions cut the file into fewer, coarser parts (12 parts at 1 question, 6 at 7). The row's `next.read` opens the yes parts of every question together. Packing saves time: 6 questions in one row took 400 ms against 1,970 ms for six one-question rows. |
| Pick one of many candidates | One `choice` with a label per candidate, plus a `noul` asking whether any candidate fits | A choice always picks a label, even when none fits; a "none" label competes with the real ones for probability. |
| Several statements can be true at once | One `noul` (or predicate) per statement | A choice splits probability between labels that are both true. |
| Check a claim before you state it | The claim and its cited lines as `content`, a `noul`: the lines state it | Catches a citation that does not support the claim. |
| Re-rank search results | The search as `source`, a `score` or `noul` about relevance to your goal | Ranks by meaning instead of by match. |

A summary `choice` keeps the chosen label's probability; `view: "details"` shows every label's. When a file's parts disagree, the row's `choice` is the deciding part's own answer (the most confident part that does not abstain), so its probabilities and confidence agree; each part's label stays under `sections`. Counting, dates and arithmetic belong to exact tools and code, not to `clasify`. Image questions and `box` are a provider beta; long context does not take images, so an image row with `N` questions can split into up to `1 + N` requests if the default window refuses the grouped call (set `maxRequests` accordingly and avoid repeating shared asset keys in questions).

<a id="clasify-sections-map-questions-across-many-files"></a>

## Map questions across files

Use `sections` when you need to see where an answer occurs across a set of files. Each section has source lines. A page's sections share provider requests, as a file's parts do. Check `coverage` for sections still unread and use the returned continuation to reach them.

```bash
octocode-mcp clasify '{
  "queries": [{
    "operation": "sections",
    "resources": {"guides": {"tool": "localFetch", "query": {"path": "docs/*.md"}}},
    "maxRequests": 10,
    "questions": {
      "login": {"type": "noul", "instructions": "Does this passage give a command to sign in to GitHub?"}
    }
  }]
}'
```

## From a pipe (CLI)

```bash
git log -5 --oneline | octocode-mcp clasify --content - '{"queries":[{"operation":"evaluate","maxRequests":1,"questions":{"docs":{"type":"noul","instructions":"Does any commit mention documentation?"}}}]}'
```

Use one query and let stdin supply its content. Save longer output in a workspace file and use it as a source when you need to revisit the underlying lines.

## Billing

The provider bills input tokens (`usage.inputTokens`); output tokens are free. [Provider pricing](https://docs.typesafe.ai/models.md) What a request carries, and so what it bills, depends on the kind of source:

| Source kind | A request carries | Measured |
|---|---|---|
| Search hits and spans: `localSearch`, `ghSearchCode`, `lspSearch` callers and callees, `structureSearch` symbols and matches | each hit's window inside every question that asks of it, so k questions bill the windows k times; a preview with several questions says so | 35 catch hits at `-C 2`: one question 8,281 tokens, six questions 41,683 tokens (5.0x) |
| File parts: `localFetch`, `ghGetFileContent`, a url, `content` | the evidence once, plus every question | 6 or 7 questions cost 1.08–1.98x one question |
| Rows: `ghSearchRepo`, `ghSearchHistory`, `artifactSearch`, path listings, `ghGetHistoryItem` hunks | the rows once, plus each question asked of each row by its id | not measured per question count |
| `sections`, and an `evaluate` row over several resources | the parts of every resource, packed into shared requests | 37 range resources, 5 questions: 2 requests, 35,145 tokens |

A price (`inputTokensAtMost`) covers the first round of requests (`requestsPlanned`). Each request is priced at most its window (64k tokens, 262k in the long-context window). Until the store holds a reply for the model, the provider's own prompt is unknown, so each request is priced at its whole window. Once replies are stored, a request is priced at the nearest stored request scaled to its questions and to its bytes at 1.5 times their cost a byte, never past its prompt plus one token a byte. A text more than 1.5 times as dense bills more than the price; the refusal says so. The requests past the first round, up to `requestsCeiling` (refusal retries, splits, re-asks, transient retries), are outside `inputTokensAtMost`; the refusal bounds them at their window each (a refused request bills nothing). Measured on 2026-12-16 for the 5,098-line file above: cold, 5 requests planned, quoted 320,000 and billed 75,694; warm, 3 planned, quoted 109,896 and billed 74,950. Priced at one token a byte, the same warm plan was quoted 192,000. An `evaluate` row over several resources is priced and admitted at its packed plan: `maxRequests` refuses it only when the packed requests exceed it. The first resource states the shared usage and price, the others none, and a row warning says so.

Every fresh evaluation can bill. Reading saved answers with `next.details` or `next.quiet` sends no provider request. A continuation that reaches unread source material can bill. A replay marked `replayed: true` shows the usage of the original call; nothing is billed again.

With caching enabled, one MCP server or warm CLI server can reuse a successful answer while it is retained. The evidence, questions, prompt, assets, resolved model, context window, grouping mode and required question count must match. A reuse warning counts the evaluations saved. Reused answers make zero provider calls.

Clearing the cache, eviction or a new runtime can make the same evaluation bill again. With `storage.cache=false`, repeating an evaluation in another call can bill again even on the same server. Identical evaluations within one batch can still share work. Saved-page reads remain free. The CLI runs a fresh runtime with `--stats` or when it cannot reach the warm server. Its `classification` counter reports provider `requests` sent and evaluations `reused`.

Saved work from a local source, such as a `next.read` cursor, is bound to the working directory the runtime started in, because that directory's path policy and configuration read it. Run the cursor from that directory; a subdirectory counts as another one and the cursor answers `responseSnapshotExpired`.

### Models

A row without `model` is judged by the configured `classification.model`, else the provider's `jev-latest` alias. To keep answers comparable while you tune thresholds, pin a versioned model ID such as `jev-1.16.0` (LTSafe) or `jev-1.14.0` on the row or in `classification.model`. `view: "details"` shows the `model` that answered, and `clasify '{"queries":[{"operation":"models"}]}'` lists the provider's aliases. For US-only processing, point `OCTOCODE_TYPESAFE_HOST` at `https://api.us.typesafe.ai`.

### Errors

| Code | Cause | What to do |
|---|---|---|
| `invalidClassificationRequest` | The provider refused the request (HTTP 400, 422, 415). | Fix the request: questions, criteria, model name. Retrying it unchanged fails the same way. |
| `classificationStateTooLarge` | The evidence is past the provider's window. | Narrow the source or ranges; a part is split for you when it can be. |
| `classificationContextTooLarge` | The request body is past the provider's byte limit (HTTP 413). | Shrink the request: fewer parts or questions per row. |
| `invalidClassificationConfiguration` | The key was refused (HTTP 401, 403) or the host has no such endpoint. | Check `OCTOCODE_TYPESAFE_KEY` or `OCTOCODE_TYPESAFE_HOST`. |
| `classificationRateLimited`, `classificationProviderUnavailable` | HTTP 429, 529 or a server error. | Retried with backoff and the provider's `Retry-After`; retry later if it persists. |

Error messages name the provider's request id when it sends one. Request bodies of 14,600 bytes or more go gzip-compressed to a remote provider.

### Budget (`maxRequests`)

Set `maxRequests` on a query to cap its provider requests. A search or listing carries the remaining allowance across the cursors it issues; for a `sections` plan the cap applies per page. Separate fresh calls have separate allowances. `usage.calls` counts the requests of one page and `usage.walkCalls` the running total for the walk.

A row runs when its first round fits `maxRequests`: `maxRequests: 1` judges a file that fits one request. When a page's first round needs more requests than remain, the row returns a `classificationOverBudget` error and sends nothing. When the first round ran but a refusal needs more requests than the cap holds (a long-window retry or a split), the row stops there and offers `next.confirm` at the whole price. Narrow the source, or run `next.confirm` to pay for the larger request. [Read paged results](TOOL_DATA_CONTRACT.md#executable-continuations) If the cap stops a row after it already sent requests that returned no answer (for example, the window refused a grouped request and the cap holds none of the per-question requests it splits into), the error says how many were sent and returned no answer, and `usage` counts them.

A page of a search walk warns that the `next` walking on judges the tool's next page and bills again. For a split row, earlier parts advance for free. Only the last part can advance the search. If the walk has spent its allowance, it stops. Review the stated increase before running `next.confirm`. A walk's next page carries the search as you wrote it, so a spelling such as `-F` no longer makes an unchanged source answer `staleSnapshot` on page 2.

Without `maxRequests`, a row sends one request per source, resource or item it names, or more while their input tokens fit what those requests can cost (one provider window each). Before this process has sent its first request to a model, the size of the provider's own prompt is unknown. In that case such a row first spends one of its requests, with no evidence, to measure the prompt; `usage` counts that request and a warning says so.

[All user guides](README.md) · [Tool reference](OCTOCODE_TOOLS.md) · [Read tool results](TOOL_DATA_CONTRACT.md) · [Configuration](CONFIGURATION.md) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
