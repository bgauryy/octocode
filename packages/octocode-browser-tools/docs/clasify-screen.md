# Scout unread browser evidence

Load when many saved passages, HAR bodies, scripts, or screenshots remain after exact structural filtering. Narrow structurally first (`query`, `localSearch`), use `octocode-mcp clasify` to rank or screen unread references, then verify the deciding span directly before citing or acting.

## Narrow structurally before classifying

| Evidence | Structural filter first | Classify remaining ambiguity | Verify before citing/acting |
| --- | --- | --- | --- |
| DOM / AX controls | `role`, `name`, state, `frame`, `ref` | Which region/control matches the user goal | Live DOM/ref + action `after` postcondition |
| HAR / network | URL, method, status, MIME, duration | Which response bodies state a semantic condition | Exact `network-bodies.json` entry + request ID |
| Docs / logs / text | `page-text.txt`, headings, literal `localSearch` | Which hit supplies a prerequisite or cause | `localFetch` on `next.read` lines |
| JavaScript | Script URL, `source-map`, symbol | Which excerpt implements a handler/check | Local source, callers, and runtime trace |
| Screenshots / images | Asset dimensions, DOM location | Visible state or layout anomaly | Pixels + live DOM target |

## Workflow

1. **Capture once**: Prefer `page-text.txt` over raw HTML when classifying prose (`~2.7k` vs `~75.8k` tokens on the same docs page). Response-content questions require `network-body-har-fetch-check` (`live-har-monitor` and `observe.network` save `4xx`/`5xx` previews or metadata, not all `200` bodies). Strip or redact credentials before external classification.
2. **Filter saved hits (`localSearch` → `clasify` `predicates`)**: Pass a `localSearch` query (`includeHidden: true`, `includeIgnored: true`, `defaultExcludes: false`) as `source`; `clasify` judges each match window and emits `next.read` for positive hits:

```json native=clasify
{"queries":[{
  "operation":"evaluate",
  "source":{"tool":"localSearch","query":{
    "path":"/absolute/captures/response-bodies.txt",
    "matchString":["session"],
    "contextLines":{"before":4,"after":4}
  }},
  "predicates":["This response explicitly says the current upload session has expired and cannot accept more data."]
}]}
```

3. **Screen whole unread files or images (`questions`)**: Pass file/image paths through `localFetch` `source` (never paste already-read bodies into `content`):

```json native=clasify
{"queries":[{
  "operation":"evaluate",
  "source":{"tool":"localFetch","query":{"path":"/absolute/captures/guide.txt"}},
  "questions":{
    "replacement":{"type":"noul","instructions":"Does this guide explicitly require replacing an expired upload session before resuming?"},
    "integrity":{"type":"noul","instructions":"Does this guide explicitly require checking file integrity before resuming an upload?"}
  }
}]}
```

## Question types and boundaries

- **`noul`**: Single stated or visible fact.
- **`choice`**: Mutually exclusive labels plus an insufficient-evidence option.
- **`score`**: Ordered rubric levels (not calibrated probability).
- **`box`**: Always pair bounding-box localization with a `noul` presence check in the same row; coordinates never identify a clickable DOM node on their own.

Inspect `coverage` (`next.quiet`, `next.retry`, `next.nextPage`): classifier scores route attention and never prove absence, WCAG conformance, or live DOM state. Read `next.read` before citing, and confirm targets in the live DOM before acting ([browser-execution.md](browser-execution.md), [recovery.md](recovery.md)).
