Load when mapping a `search.mjs` flag to what a vendor receives, or calling a vendor API directly for a parameter `search.mjs` does not expose. Key precedence and proxy base URLs: [search APIs](search-apis.md).

# Search API requests

## Flag mapping

What each `search.mjs` flag becomes in each vendor's request:

| Flag | Tavily `POST /search` | Exa `POST /search` | Serper `POST /search`, `/news`, `/scholar` | DeepSeek `POST /v1/tools/search` |
|---|---|---|---|---|
| `--query` | `query` | `query` | `q`, with domain operators appended | `query`, with operators appended; at most 128 characters in total |
| `--kind web` | `topic: "general"` | no category | `/search` | the only kind served |
| `--kind news` | `topic: "news"` | `category: "news"` | `/news` | skipped |
| `--kind papers` | `topic: "general"` + `include_domains` set to the skill's scholarly list, unless `--include-domain` is given | `category: "publication"` | `/scholar` | skipped |
| `--limit N` (1–20, default 8) | `max_results: N` | `numResults: N` | `num: 10`, reading more pages (`page: 2`, …) until N results | `count: N` |
| `--since YYYY-MM-DD` | `start_date` | `startPublishedDate` (`…T00:00:00.000Z`) | `tbs: "cdr:1,cd_min:MM/DD/YYYY"`; Scholar has no date filter, so results are dropped by year | `after:YYYY-MM-DD` in the query |
| `--include-domain` | `include_domains` | `includeDomains` | `(site:a OR site:b)` in `q` | `site:a OR site:b` in the query |
| `--exclude-domain` | `exclude_domains` | `excludeDomains` | `-site:a` in `q` | `-site:a` in the query |
| always sent | `search_depth: "basic"`, `include_answer: false`, `include_published_date: true`, `include_usage: true` | `type: "auto"`, `contents.highlights.maxCharacters: 640` | none | none |

## Call a vendor directly

Use a direct call for a parameter `search.mjs` does not expose. Export the key in the shell for the call only, never echo it, and copy quotes only from opened pages, as with any lead.

```bash
curl -s https://api.deepseek.com/v1/tools/search -H "Authorization: Bearer $DEEPSEEK_API_KEY" -H 'Content-Type: application/json' \
  -d '{"query":"variance risk premium lang:en after:2024","count":10}'
curl -s https://api.tavily.com/search -H "Authorization: Bearer $TAVILY_API_KEY" -H 'Content-Type: application/json' \
  -d '{"query":"…","search_depth":"advanced","topic":"finance","max_results":10}'
curl -s https://api.exa.ai/search -H "x-api-key: $EXA_API_KEY" -H 'Content-Type: application/json' \
  -d '{"query":"…","type":"auto","category":"financial report","numResults":10}'
curl -s https://google.serper.dev/scholar -H "X-API-KEY: $SERPER_API_KEY" -H 'Content-Type: application/json' \
  -d '{"q":"…","num":10}'
```
