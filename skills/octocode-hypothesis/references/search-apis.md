Load when setting up or changing a search vendor's key or endpoint. What each `search.mjs` flag sends and direct calls: [search API requests](search-api-requests.md). Per-vendor endpoints, fields, costs and errors: [Tavily, Exa and Serper](search-api-vendors.md), [DeepSeek](search-api-deepseek.md). Choosing a vendor or `--kind`: [research surfaces](research-surfaces.md#vendors). Search errors: [search keys](research-keys.md).

# Search APIs and their configuration

[search.mjs](../scripts/search.mjs) sends one request per query to every vendor that has a key, in parallel. [verify-claims.mjs](../scripts/verify-claims.mjs) and [read-page.mjs](../scripts/read-page.mjs) also call Exa `/contents` and Tavily `/extract` to read a page the direct fetch cannot reach. All four keys are optional. Without them, use the host's web tools.

## Configuration parameters

| Parameter | Vendor | Kind | Default | Where it can be set | Get one |
|---|---|---|---|---|---|
| `TAVILY_API_KEY` | Tavily | key | none | process env, home `.env`, workspace `.env` | [app.tavily.com](https://app.tavily.com/) |
| `EXA_API_KEY` | Exa | key | none | process env, home `.env`, workspace `.env` | [dashboard.exa.ai](https://dashboard.exa.ai/) |
| `SERPER_API_KEY` | Serper | key | none | process env, home `.env`, workspace `.env` | [serper.dev](https://serper.dev/) |
| `DEEPSEEK_API_KEY` | DeepSeek | key | none | process env, home `.env`, workspace `.env` | [platform.deepseek.com/api_keys](https://platform.deepseek.com/api_keys) |
| `TAVILY_BASE_URL` | Tavily | endpoint | `https://api.tavily.com` | process env or home `.env` only | a proxy or gateway you run |
| `EXA_BASE_URL` | Exa | endpoint | `https://api.exa.ai` | process env or home `.env` only | same |
| `SERPER_BASE_URL` | Serper | endpoint | `https://google.serper.dev` | process env or home `.env` only | same |
| `DEEPSEEK_BASE_URL` | DeepSeek | endpoint | `https://api.deepseek.com` | process env or home `.env` only | same |

- For a key, the first place that sets it wins: the process environment, then the home `.env` (`OCTOCODE_HOME`, default `~/.octocode`), then the workspace `.octocode/.env` ([order](configuration.md#where-a-value-can-live)). A workspace `.env` only fills a key you have not set globally.
- A `*_BASE_URL` is read only from the process environment or the home `.env`. A repository's `.octocode/.env` cannot redirect your key to its own host.
- A base URL replaces only the host part. Each script appends the vendor's path (`/search`, `/v1/tools/search`, …), so a proxy must serve the same paths and the same request and response shapes.
- The scripts have no other per-vendor setting. Search depth, result count and filters come from `search.mjs` flags ([mapping](search-api-requests.md#flag-mapping)).

### Set, check and remove

Execute key commands from the project root so `.octocode/.env` is discovered; no command prints a secret.

```bash
node <skill-folder>/scripts/keys.mjs list TAVILY_API_KEY EXA_API_KEY SERPER_API_KEY DEEPSEEK_API_KEY   # set or missing, and the source of each
node <skill-folder>/scripts/keys.mjs set DEEPSEEK_API_KEY --stdin              # paste or pipe the key; writes the home .env
node <skill-folder>/scripts/keys.mjs set EXA_API_KEY --stdin --workspace       # writes <workspace>/.octocode/.env instead
node <skill-folder>/scripts/keys.mjs get SERPER_API_KEY                        # exit 1 when missing, with the fix
```

- With the Octocode CLI: `octocode-mcp config set DEEPSEEK_API_KEY --stdin`, `config check DEEPSEEK_API_KEY` and `config unset DEEPSEEK_API_KEY` ([shared configuration](configuration.md#change-a-value)).
- For one run only, set the variable on the command: `TAVILY_API_KEY=… node <skill-folder>/scripts/search.mjs --query "…"`. This puts the value in shell history, so prefer `--stdin` for a key you keep.
- Use `SERPER_BASE_URL=https://serper-proxy.internal node …` for an endpoint on one run. To keep it, add a `SERPER_BASE_URL=…` line to the home `.env`.
- `--providers tavily,exa` limits a run to some vendors without removing keys.
