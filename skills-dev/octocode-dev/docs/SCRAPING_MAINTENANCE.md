# Maintaining octocode-scraping

Usage: `SKILL.md`/`references/`/`--help`. Paths under `skills/octocode-scraping/scripts/`.

## Layout
- Top-level entries; shared in `lib/`.
- `schemas/graph.schema.json` copies/session (`lib/corpus.mjs`); tests enforce schemas & vendor contract (no runtime validator).
- Errors: `lib/fail.mjs` (`skills/octocode-scraping/references/script-output.md#stdout-contract`); `corpus-inspect`/`dom-find`/`graph-navigate`/`resource-list` print usage to stderr.

## Vendor contract
Vendors return `FetchResponse`; `lib/{corpus,analyzers,extractors}.mjs` stay provider-independent.
```js
// FetchResponse: {pageId,url,status,contentType,body,fetchError,creditCost,fetchedAt}
// ProviderDescriptor (PROVIDERS, lib/providers.mjs): {name,fetch,supportsModes,requiresApiKey,apiKeyEnv,cleanup?}
```
- `fetch`: `async ({url,pageId,config,apiKey})=>FetchResponse` (echo `pageId`/`url`; int `status`; raw `body`; `fetchError` str/`null`; `creditCost` or `null` direct; ISO-8601 `fetchedAt`).
- `supportsModes`: subset of `html`/`markdown`/`extended`/`extract` (`direct`: HTML only); `lib/args.mjs` rejects undeclared pairs.
- `apiKeyEnv`: env var or `null`. `cleanup(config)`: once post-fetch/crawl for held resources (`cdp`).

## Adding a vendor
1. `fetchX` in `lib/client.mjs` honoring `config.{mockStatus,mockBodyFile,mockContentType}` (`--mock-status`,`--mock-body-file`,`--mock-content-type`).
2. Register in `PROVIDERS` (`firecrawl:{name:'firecrawl',fetch:fetchFirecrawl,supportsModes:['html','markdown'],requiresApiKey:true,apiKeyEnv:'FIRECRAWL_API_KEY'}`).
3. Test descriptor, unknown provider, mode reject; mock matches `AGENT_INDEX.json`, graph, workflow, extraction shapes.

## Tests
- 1: `node --test skills/octocode-scraping/scripts/tests/<file>.test.mjs`; all: `node --test 'skills/octocode-scraping/scripts/tests/*.test.mjs'` (glob req; CI:`dev skills:check`). Browser edits need live check.
- Cover: compact stdout (no raw payload), agent index, graph v2 w/ evidence, target-error warnings, secret reject w/o stack, cost capture, failure reports, resources w/o `workflowType`, bridge `thinHints`, redaction, rerun replace, local-regex API-field proof (no Chrome).
- Finish: `node skills/octocode-skills/scripts/skill-review.mjs skills/octocode-scraping`.
