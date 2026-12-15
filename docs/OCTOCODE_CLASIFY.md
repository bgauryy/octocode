# Classify files and search results

Use `clasify` to answer a question about a file, image or web page, or to filter results by meaning. For example, search for "test", then keep only passages that give a runnable test command.

MCP lists `clasify` only when [trusted configuration](CONFIGURATION.md) supplies a nonblank `OCTOCODE_TYPESAFE_KEY` or global `classification.api` and the session allows the tool. A workspace key cannot enable it. An explicitly blank process key disables it even with a saved key. The tool list, descriptions, instructions and research guide follow the same decision at startup.

## Quick start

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

To inspect screened local captures, keep `preview: true` and add `view: "details"`. The normal preview still shows caller-supplied content, questions, selectors, `mainGoal` and `background`. Remote inputs remain selectors. A live call reads its sources afresh. Check the selected data again if it changes.

### Choose a source

| Evidence you have | What to pass |
|---|---|
| A known file or image | Use a `localFetch` or `ghGetFileContent` query as `source`. Pin GitHub reads with `ref`. Use ranges for text and the whole file for PNG or JPEG. |
| A public web page | Set `source` to `{"url":"https://example.org/guide"}`. A fragment selects one HTML section. |
| Search or listing results | Pass one supported tool's query row as `source.query`. Run `octocode-mcp schema clasify --view query` for the source types. |
| Text that refers to an image | Put the image in `assets` and name its key in the text. |

A fresh evaluation sends your questions and selected evidence to the configured provider. A `noul` answer estimates the probability of yes. Use `next.read` when offered to open the source lines behind the answer. For an image, the provider receives its pixels. [Privacy and provider settings](SECURITY.md#classification-egress)

### When scouting pays

`clasify` is a scout: it judges text you have not read yet so that you open only the parts that matter. It pays when there is a lot to read and the question is narrow:

- a long file and one specific question (where is the retry policy? which function parses the header?);
- many search hits or listing rows;
- a patch, a discussion thread, a log, a web page, an image.

Read a few short hits directly. If a known marker already identifies the deciding block, fetch that block. Exact tools own spelling, counts, symbols and identity.

Measured on 10 public files that agents had already chosen to read (2026-12-05 review): the parts judged 0.7 or more held 70% of the lines the agents went on to cite, in 56% of the characters, for one extra provider request per file. The scout saves the most on long files with a narrow question and the least on files the agent would have read whole anyway.

### How a file is judged

A text source (a local or GitHub file, a range selection or a web page) is cut into parts at its own edges: declarations with their doc comments, Markdown sections, diff hunks, paragraphs. Every part is asked every question, and the parts share requests: a file that fits the provider's windows (64k tokens a request, 32k a question, unless `longContext: true`) is one request. A part the window still refuses is split in two and judged again; the reply names every part split so.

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

Search hits scoring yes lead to `next.read`. If only unsettled and low hits remain, `next.read` opens the unsettled hits with surrounding lines. When both yes and unsettled hits exist, the latter open through `next.readUnsettled`. Follow numbered reads for additional files or ranges. All-low search results offer no hit read. These reads do not rerun Jev.

Search-hit scores appear under `files[path][line]`. Key `p1` answers your first predicate, `p2` the second. A low score can help you prioritize reading. Other row-based sources, such as a list of paths, return answers under `units`. Hits from several files share provider requests, each question naming its path and line, so a page of hits costs about one request per window of evidence, not one per file.

## Patterns

These follow the provider's documented patterns ([TypeSafe patterns](https://docs.typesafe.ai/patterns.md)). Each maps to one `clasify` row.

| Goal | Row | Why |
|---|---|---|
| Scout before reading: many hits, files, a long thread or patch | `evaluate` with the search or read as `source`, then read only `next.read` | Judging is cheaper than reading only when there is a lot to read. For a few short hits, read them directly. |
| Ask several things about the same evidence | All questions in one row | The provider reads the evidence once per request and answers each question on its own. |
| Pick one of many candidates | One `choice` with a label per candidate, plus a `noul` asking whether any candidate fits | A choice always picks a label, even when none fits; a "none" label competes with the real ones for probability. |
| Several statements can be true at once | One `noul` (or predicate) per statement | A choice splits probability between labels that are both true. |
| Check a claim before you state it | The claim and its cited lines as `content`, a `noul`: the lines state it | Catches a citation that does not support the claim. |
| Re-rank search results | The search as `source`, a `score` or `noul` about relevance to your goal | Ranks by meaning instead of by match. |

A summary `choice` keeps the chosen label's probability; `view: "details"` shows every label's. Counting, dates and arithmetic belong to exact tools and code, not to `clasify`. Image questions and `box` are a provider beta.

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

The provider bills input tokens (`usage.inputTokens`); output tokens are free. Each request bills its evidence once and every question it asks, so questions that share evidence belong in one row. [Provider pricing](https://docs.typesafe.ai/models.md)

Every fresh evaluation can bill, including a repeat of an earlier question. Reading saved answers with `next.details` or `next.quiet` sends no provider request. A continuation that reaches unread source material can bill. A replay marked `replayed: true` shows the usage of the original call; nothing is billed again.

### Models

A row without `model` is judged by the configured `classification.model`, else the provider's `jev-latest` alias. To keep answers comparable while you tune thresholds, pin a version: `"model": "jev-1.14.0"` on the row, or `classification.model` in the configuration. `view: "details"` shows the `model` that answered. `clasify '{"queries":[{"operation":"models"}]}'` lists the provider's models.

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

A row runs when its first round fits `maxRequests`: `maxRequests: 1` judges a file that fits one request. When a page's first round needs more requests than remain, the row returns a `classificationOverBudget` error and sends nothing. When the first round ran but a refusal needs more requests than the cap holds (a long-window retry or a split), the row stops there and offers `next.confirm` at the whole price. Narrow the source, or run `next.confirm` to pay for the larger request. [Read paged results](TOOL_DATA_CONTRACT.md#executable-continuations)

Without `maxRequests`, a row sends one request per source, resource or item it names, or more while their input tokens fit what those requests can cost (one provider window each). Before this process has sent its first request to a model, the size of the provider's own prompt is unknown. In that case such a row first spends one of its requests, with no evidence, to measure the prompt; `usage` counts that request and a warning says so.

[All user guides](README.md) · [Tool reference](OCTOCODE_TOOLS.md) · [Read tool results](TOOL_DATA_CONTRACT.md) · [Configuration](CONFIGURATION.md) · [Autonomous research](OCTOCODE_ORCHESTRATION.md)
