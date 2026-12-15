Load when writing DeepSeek queries or operators, or reading a DeepSeek response, cost or error. Authentication and `DEEPSEEK_BASE_URL`: [search APIs](search-apis.md).

# DeepSeek search

- **Endpoint and auth:** `POST {DEEPSEEK_BASE_URL}/v1/tools/search`, headers `Authorization: Bearer <key>` and `Content-Type: application/json` ([API reference](https://api-docs.deepseek.com/api/search/), [guide](https://api-docs.deepseek.com/guides/search/)). It uses the same key as the DeepSeek chat API.
- **Request fields:**
  - `query`: 1–128 Unicode characters, operators included. A longer query gets HTTP 400, so keep DeepSeek queries and domain lists short.
  - `count`: 1–50, default 10. `search.mjs` sends `--limit`.
  - Unknown fields are ignored. `search.mjs` does not send the optional `ori_question`, `localization` or `need_content`.
- **Query operators:** these are written into the query string.

  | Operator | Example | Effect |
  |---|---|---|
  | `site:` | `site:github.com OR site:huggingface.co` | Only these sites |
  | `-site:` | `-site:example.com` | Exclude a site |
  | `-word`, `-"phrase"` | `-"release notes"` | Exclude a term or phrase |
  | `"phrase"` | `"exact phrase"` | Exact phrase |
  | `lang:` | `lang:zh,en` | Only these languages |
  | `after:`, `before:` | `after:2025-01-01`, `before:2026` | Publish date window |

  `search.mjs` writes `site:`, `-site:` and `after:` from its flags. Type `lang:`, `before:` and phrases into `--query` yourself. Other vendors read those as plain words, so limit such a run with `--providers deepseek`.
- **Fields read:** `results[].url`, `title`, `summary` (600–800 characters for model reading; `snippet`, 100–200 characters, is the fallback), and `date`.
  - `date` is in RFC 3339 format and written as midnight Beijing time in UTC, so it reads one day early. Confirm the date on the page.
  - Not read: `rerank_score` (0–3; 1.5 or more counts as high quality) and `authority` (−1 to 4; 3 or more counts as highly authoritative).
- **Cost and limits:**
  - Cost: billed per 1,000 successful requests (see the guide for the current price). A request costs only when it returns a non-empty `results`. `count` does not change the price. The output carries no cost field.
  - Rate limit: 100 queries per second per account, shared by all keys.
- **Errors:** 400 means an invalid body or an overlong query. 401 means a bad key. 402 means insufficient balance. 429 means over the QPS limit. 408 and 5xx mean retry later.
- **Fetch:** DeepSeek also has `POST /v1/tools/fetch`, which takes `{"url"}` and returns Markdown. The skill's scripts do not call it.
