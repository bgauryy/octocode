Load when reading a Tavily, Exa or Serper response, cost or error, or using a parameter `search.mjs` does not send. Keys and endpoints: [search APIs](search-apis.md); DeepSeek: [DeepSeek search](search-api-deepseek.md).

# Tavily, Exa and Serper

## Tavily

- **Endpoint and auth:** `POST {TAVILY_BASE_URL}/search`, header `Authorization: Bearer <key>` ([API reference](https://docs.tavily.com/documentation/api-reference/endpoint/search)).
- **Fields read:** `results[].url`, `title`, `content` (the snippet), `published_date`, and `usage.credits`.
- **Cost:** `search_depth: "basic"` costs 1 credit per query (`advanced` costs 2). `credits` in the output totals the run.
- **Not exposed by `search.mjs`:**
  - `search_depth: "advanced"`, `chunks_per_source`, `time_range`, `end_date`, `filter_by_published_date`, `include_raw_content`, `country`, `include_domains_mode: "prefer"`.
  - `topic: "finance"`.
  - To use these, call the API directly.
- **Errors:** 401 means a bad key. 429 means rate limited. 432 means a plan or key credit limit. 433 means the pay-as-you-go limit. 434 means the flex tier is over capacity.
- **Page copy:** `verify-claims.mjs` and `read-page.mjs` call `POST /extract` with `{"urls": [url], "format": "text", "include_usage": true}` (`--via tavily`).

## Exa

- **Endpoint and auth:** `POST {EXA_BASE_URL}/search`, header `x-api-key: <key>`. Exa also accepts `Authorization: Bearer <key>` ([API reference](https://exa.ai/docs/reference/search)).
- **Fields read:** `results[].url`, `title`, `highlights` (joined into the snippet) or `text`, `publishedDate`, and `costDollars.total`.
- **Limits:** `numResults` allows up to 100, but `search.mjs` caps it at 20. `includeDomains` and `excludeDomains` accept hostnames, path prefixes (`example.com/docs`) and `*.` wildcards.
- **Not exposed by `search.mjs`:**
  - `type` values other than `auto` (`lite`, `deep-lite`, `deep`), `endPublishedDate`.
  - Categories `company`, `people`, `personal site`, `financial report`.
  - `userLocation`, `outputSchema`, `contents.text`, `contents.summary`.
- **Errors:** 401 or 403 means a bad key. 402 means out of credits. 429 means rate limited.
- **Page copy:** `POST /contents` with `{"urls": [url], "text": true}` (`--via exa`).

## Serper

- **Endpoint and auth:** `POST {SERPER_BASE_URL}/search`, `/news` or `/scholar`, header `X-API-KEY: <key>` ([serper.dev](https://serper.dev/)).
- **Fields read:**
  - Results: `organic[]` (or `news[]`), with `link`, `title`, `snippet`, `date` or `year`, and `publicationInfo`, `pdfUrl` and `citedBy` on Scholar.
  - `relatedSearches` and `peopleAlsoAsk` become `related`. Google omits them when `--since` is set.
  - `credits`.
- **Paging:** Serper answers at most 10 results per request. A `--limit` above 10 reads another page, which costs one more credit.
- **Query operators:** Google operators in `--query` (`"exact phrase"`, `-word`, `site:`) pass through unchanged.
