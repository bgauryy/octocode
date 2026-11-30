Load when continuing rule checks, link lists or wiki reads and lint results.

# Continue a retained tool answer

| Surface | Budget and continuation | Paged result |
|---|---|---|
| CLI `check`, MCP `check_graph` | CLI `--tokens N`, `--cursor`; MCP `tokens`, `cursor` | Whole violations and chains; full `failed` state and counts repeat. SARIF retains its run, tool and rule metadata, with whole results and code flows |
| CLI `link <result-dir> list` | `--tokens N`, `--cursor <returned-cursor>` | Object with `links`, `pagination` and optional `next`; a small default reply remains an array |
| MCP `link_graph` with `action: "list"` | `tokens`, `cursor` | Same list envelope; these fields are refused for add, remove and review |
| CLI `wiki read` / `wiki lint`, channel MCP `wiki_read` / `wiki_lint` | CLI `--tokens N`, `--cursor`; MCP `tokens`, `cursor`, with `result` to select a saved directory without a viewer | JSON containing the page and continuation; a small default reply keeps its readable form |

The default budget is an estimated 4096 tokens, measured as serialized JSON characters divided by four. Each `next` provides a `tool` and its complete `arguments`; call them unchanged until no `next` remains. In the CLI, copy those arguments into the matching flags. Explicit budgets request a paged envelope even when the complete answer fits.

Concatenate each evidence collection across pages. Wiki text is split on complete lines with newlines preserved: concatenate the text fragments without adding separators. Whole collection items keep their nested evidence. A value too large to fit is delivered whole and marked oversized; page counts describe evidence units, not necessarily rows. Stable metadata repeats.

The first request computes and retains the answer; continuations replay it without rerunning the operation. They represent that retained answer even if current links or wiki files change. Start without a cursor for new evidence. Changed arguments or budgets, or a missing or corrupt retained answer, refuse continuation; restart the original request.

Rule-check continuations do not refresh sources or write baselines again. `--write-baseline` / `write_baseline` supports paging: the first request writes once, and continuations retain `write_baseline: true` while replaying the original report, even if the baseline file later changes. A successful baseline write keeps `failed: false` and CLI exit 0 on every page. Large or explicitly budgeted text checks use JSON report pages; small default text checks keep the readable report. SARIF pages each remain valid SARIF; concatenate results within each corresponding run to reconstruct all findings.

Wiki tools remain channel-only in MCP discovery. `wiki_lint` also accepts `root` and `top`: `top` adds missing-note checks for the highest-ranked pages; it does not limit which pages receive the other checks.

Saved graph [queries](query.md#delivery-pages) and [diffs](diff.md#delivery-pages) have their own continuations and snapshot checks.
