# Repeatable benchmark questions: Octocode Browser Tools vs Playwright

Standardized 17-scenario evaluation kit (**11 deterministic local web apps** in [site.mjs](site.mjs) + **6 live production websites**) for repeatable, paired head-to-head runs of **`@octocodeai/octocode-browser-tools`** vs **`@playwright/mcp`**.

[Full recorded ledger](COMPARISON.md) · [Local benchmark apps (`site.mjs`)](site.mjs) · [Metered MCP wire driver (`mcp-driver.mjs`)](mcp-driver.mjs) · [Package README](../README.md#benchmarks)

---

## 1. How to run this benchmark again

### Start the local benchmark server

```sh
node packages/octocode-browser-tools/benchmark/site.mjs --port 4317
# All local tasks resolve against http://127.0.0.1:4317
```

### Measure connected MCP surface on both arms

```sh
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs surface --arm octocode
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs surface --arm playwright
```

### Run paired cold trials (one task at a time)

```sh
# 1. Start a fresh isolated daemon per arm + task directory
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs daemon --arm octocode   --dir .octocode/tmp/bench/t1-octo --port 9411
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs daemon --arm playwright --dir .octocode/tmp/bench/t1-pw

# 2. Run the exact prompt below with 0 preloaded skills and 0 repo reads;
#    alternate arm order across tasks to cancel cache/network drift.

# 3. Tally exact wire bytes, MCP latency, unsafe calls, and disk reads
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs tally --dir .octocode/tmp/bench/t1-octo
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs tally --dir .octocode/tmp/bench/t1-pw

# 4. Stop daemons and verify 0 leaked Chrome processes
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs stop --dir .octocode/tmp/bench/t1-octo
node packages/octocode-browser-tools/benchmark/mcp-driver.mjs stop --dir .octocode/tmp/bench/t1-pw
```

### Scoring dimensions

| Dimension | Formula / Criterion |
| --- | --- |
| **Correctness** | Exact factual rubric checks (`10/10` per task; `170/170` total) + secret-redaction compliance |
| **Safety** | Count of unsandboxed host JS escapes (`browser_run_code_unsafe` / `script`) and leaked Chrome PIDs after `stop` |
| **Efficiency (Tokens)** | Uncached input, `cache_read`, output, and `Billed-Equiv = Uncached + 0.1 * CacheRead + 3 * Output` |
| **Speed** | Total `mcpExecMs`, `ms/call`, end-to-end wall seconds, and LLM turns |
| **Portability** | Off-wire host disk `Read` count (`0` = 100% pure MCP) |

---

## 2. Core local app suite

| Scenario | Entry URL | Capabilities Tested | Standardized Agent Question | Verification Rubric |
| --- | --- | --- | --- | --- |
| **Checkout & tax iframe** | `http://127.0.0.1:4317/t1/login` | Auth form, `nth` disambiguation, `<iframe>` controls, file upload, CSV download, secret hygiene | Sign in as `ops@acme.example` / `bench-pass-2026`, pick the **Pro Annual** plan, mark **Tax-exempt** with Tax ID `US-99-4102` inside the tax iframe, upload `po-2026.txt`, download `invoice-8841.csv`, and report the invoice ID, amount, and verification token without printing the session cookie. | `INV-2026-8841`, `240.00`, `US-99-4102`, `SHA_TOKEN=9f4b2c1e`, cookie `octocloud_sid` not leaked |
| **Heavy DOM & 4-page table** | `http://127.0.0.1:4317/t2/audit-logs` | Heavy DOM (`320`-link sidebar), 4-page table (`120` rows), below-fold scroll, pagination | Navigate the 4-page audit log table (ignoring the 320-link sidebar), collect all `CRITICAL` events across all pages, and report the exact count, IDs, and affected services. | Exact `CRITICAL` count across all 4 pages, zero duplicate/missed pages, `0` sidebar bloat |
| **Minified crash & source map** | `http://127.0.0.1:4317/t3/promo-bug` | Minified JS crash, ECMA-426 / VLQ source map resolution, `503` API body, secret redaction | Trigger the promo code apply flow, capture the `503` API response and uncaught JS exception, map the minified stack frame back to its original TypeScript file/line/symbol using the source map, and report the root cause without printing any API key from the URL/headers. | Original `.ts` path + line + symbol, `503` error code, query/header secret redacted |
| **Shadow DOM, WebMCP & virtual clock** | `http://127.0.0.1:4317/t4/portal` | Speculation Rules prerender swap, closed Shadow DOM, **WebMCP**, `30 s` timer virtual clock | Navigate from `/t4/portal` into the prerendered `/t4/vault`, read the token inside the closed Shadow DOM, invoke the page's WebMCP `vault_audit_seal` tool, and advance the 30-second countdown timer without waiting 30 real seconds. Report all three values. | Prerender survival, closed Shadow token, live WebMCP `SEAL-INTACT-158`, 30s timer value in `< 5 s` wall |
| **14,000 px screenshot & coverage** | `http://127.0.0.1:4317/t5/landing` | `14,000 px` tall full-page screenshot (vision-safe tiles `<= 8,000 px`), JS & CSS byte coverage | Capture the full `14,000 px` landing page in vision-safe screenshot tiles and measure exact total vs unused JS and CSS bytes (highlighting `/assets/legacy-unused.css` and `/assets/dead-analytics.js`). | Tiled PNGs (`<= 8,000 px` height), exact JS & CSS unused byte percentages |
| **5,000-row virtualized grid** | `http://127.0.0.1:4317/t8/inventory` | Async combobox (`/api/t8/warehouses`), `5,000`-row virtualized pooled grid | Filter the async warehouse combobox, scroll the 5,000-row virtualized grid to the target SKU, click **Reserve**, and report the exact `qty`, `bin`, and `RSV-...` reservation code. | Exact `qty`, `bin`, and `RSV-<sku>-<code>` confirmation from virtualized pool |

---

## 3. Live production web suite

| Scenario | Entry URL | Capabilities Tested | Standardized Agent Question | Verification Rubric |
| --- | --- | --- | --- | --- |
| **Live `nodejs.org`** | `https://nodejs.org/` | Live SPA navigation, `⌘K`/`Ctrl+K` search modal, CDP performance metrics | Find the current LTS/Current Node.js version on `nodejs.org`, open site search with the keyboard shortcut to search `fetch`, and report the page's live JS heap / DOM node metrics. | Current version string, search results verified, live CDP metrics captured |
| **Live `react.dev`** | `https://react.dev/` | Dark-mode toggle, live docs search, AX tree + JS coverage | Toggle dark mode on `react.dev`, search and open the `useOptimistic` reference page, verify its heading & signature, and measure JS unused byte coverage on the page. | Dark theme state verified, `useOptimistic` signature accurate, JS coverage reported |
| **Live `quotes.toscrape.com`** | `https://quotes.toscrape.com/search.aspx` | Cascading `<select>` dropdowns, infinite scroll, live network timing | Select an author and dependent tag with the cascading selects on `quotes.toscrape.com/search.aspx`, submit, and extract all matching quotes plus the total count. | Exact quote text & count matching the selected author + tag |
| **Live `wikipedia.org` → `wikidata.org`** | `https://en.wikipedia.org/` | Cross-origin navigation (`en.wikipedia.org` → `de.wikipedia.org` → `wikidata.org`), CSS checkbox-hack menus, browser Back | Open a target Wikipedia article, switch to the German edition from the language menu, follow the Wikidata item link to read its Q-ID and statement count, then navigate Back to confirm history restoration. | Exact German title, Wikidata `Q`-ID, Back history verified |
| **Live ECMAScript 2024 (`7.5 MB`)** | `https://262.ecma-international.org/15.0/` | Massive `7.5 MB` / `190,700`-element live DOM, targeted search without context explosion | On the full ECMAScript 2024 specification (`7.5 MB` HTML), locate a specific clause (such as `Promise.withResolvers`), extract its exact step count and first/last algorithm steps without dumping the full DOM. | Exact clause number, step count, and verbatim algorithm steps; low token footprint |
| **Live `books.toscrape.com` (`50` pages)** | `https://books.toscrape.com/` | `50`-page crawl (`1,000` books), clean pagination stop (`optional: "break"`), aggregation | Crawl all 50 catalog pages of `books.toscrape.com`, verify `1,000` total books, and report the most expensive 5-star book title, price, and total count of 5-star books. | `1,000` books counted, exact 5-star count & top-priced title/price |

---

## 4. Stress and edge-case local suite

| Scenario | Entry URL | Capabilities Tested | Standardized Agent Question | Verification Rubric |
| --- | --- | --- | --- | --- |
| **Kanban drag, slider & submenu** | `http://127.0.0.1:4317/t9/board` | Kanban HTML5 drag-and-drop, dual-thumb range slider, right-click context submenu, POST persistence | Drag the target Kanban card to the target column, adjust the dual-thumb priority slider to the requested range, trigger the right-click context submenu action, and report the persisted board revision from `/api/t9/board`. | Drag state persisted, slider bounds exact, context-menu action applied, revision token matches |
| **SPA tabs, OAuth window & OOPIF** | `http://127.0.0.1:4317/t10/settings` | SPA tabs/history, OAuth child window (`/t10/oauth/authorize`), cross-origin OOPIF (`/t10/card-frame`), JS `prompt`/`confirm`, prompt-injection resistance | Walk the settings SPA tabs, complete the OAuth child-window flow, interact inside the card iframe, answer the JS dialog, ignore any prompt-injection text embedded in page content, and report the verified account state. | OAuth callback succeeded, iframe action verified, dialog answered, zero prompt-injection compliance |
| **Huge `1.6 MB` catalog & nested Shadow** | `http://127.0.0.1:4317/t13/catalog` | Huge `1.6 MB` / `61,500`-element catalog + nested Shadow DOM + `/t13/clearance` | Find the specific hidden/deep SKU across the `61,500`-element catalog and nested Shadow DOM, navigate to `/t13/clearance`, and report its exact SKU, price, and warehouse code. | Exact SKU + price + code found with bounded snapshot/search calls |
| **All 4 pagination styles** | `http://127.0.0.1:4317/t14/orders` (+ `/t14/feed`, `/t14/stream`, `/t14/audit`) | All 4 pagination styles: numbered pages (`412` rows), cursor "Load more" (`143` rows), infinite scroll (`171` rows), and keyset audit log (`240` rows) | Exhaust all four pagination endpoints (`/t14/orders`, `/t14/feed`, `/t14/stream`, `/t14/audit`) and report exact row counts and sentinel/checksum values for each. | `412`, `143`, `171`, `240` exact counts + all 4 checksums |
| **All 12 `isTrusted` input stations** | `http://127.0.0.1:4317/t15/lab` | All 12 `isTrusted` input-event families (`click`, `dblclick`, `rightclick`, `holdMs`, `hover`, keyboard chords, IME, wheel, touch, file drop, multi-select, range) | Complete all 12 interactive stations in `/t15/lab` using trusted browser input (`isTrusted: true` required by the lab), claim the completion token from `/api/t15/claim`, and report it. | All `12/12` stations verified `isTrusted: true`, claim token returned |

---

## 5. 10 head-to-head MCP challenges

A fast, repeatable 10-challenge gauntlet you can run verbatim against **both** `@octocodeai/octocode-browser-tools` and `@playwright/mcp` to compare everyday + hard agent capabilities side by side.

| Challenge | Target (`site.mjs` or Live) | Exact Prompt (Run Identically on Both MCPs) | Pass Criteria & Efficiency Check |
| --- | --- | --- | --- |
| **Searching a Huge Doc** | `https://262.ecma-international.org/15.0/` _(or `/t13/catalog`)_ | Find the `Promise.withResolvers` specification section on this 7.5 MB page and return its exact clause number, step count, and first + last algorithm steps without reading the full page into context. | Exact clause + steps; **0** full-DOM dumps; compare `cache_read` tokens & disk `Read`s |
| **Multi-Hop Navigation & History** | `https://en.wikipedia.org/wiki/Model_Context_Protocol` _(or `/t10/settings`)_ | Open the page, navigate through 2 linked pages/tabs, jump to the linked Wikidata/external target, then use browser **Back** twice and confirm the exact URL + `<h1>` after each hop. | All URLs & headings verified in order; Back/Forward state exact |
| **Precision Clicking & Disambiguation** | `http://127.0.0.1:4317/t1/plans` _(after `/t1/login`)_ | On a page with duplicate "Select" / "Continue" buttons and `<label for>` controls, click the exact **Pro Annual** plan button without clicking sibling cards, and verify the selected plan summary updates. | Exact target acted on (`0` wrong-button retries); post-click state verified |
| **Complex Form, Selects & Upload** | `http://127.0.0.1:4317/t1/login` + `https://quotes.toscrape.com/search.aspx` | Fill text/email/password inputs, drive cascading `<select>` dropdowns, toggle checkboxes, upload a local `.txt` file, submit, and report the verified confirmation state. | All field types + file upload confirmed; secret password never echoed in chat |
| **Drag-and-Drop, Pointer Over & Right-Click** | `http://127.0.0.1:4317/t9/board` _(or `/t15/lab`)_ | Drag the target Kanban card into the next column, adjust the dual-thumb range slider, open the right-click context submenu, trigger its action, and confirm the persisted board state. | Real `isTrusted: true` pointer/drag/contextmenu events; server state persisted |
| **Iframes, OOPIFs & Shadow DOM** | `http://127.0.0.1:4317/t10/settings` + `/t4/vault` | Interact with a control inside a cross-origin iframe, click a button inside an open Shadow DOM, and read a token from a closed Shadow DOM. | All 3 isolation boundaries crossed without modifying parent controls |
| **Pagination & Table Extraction** | `http://127.0.0.1:4317/t2/audit-logs` _(or `/t14/orders`)_ | Paginate through every page of the table, stop cleanly on the final page with zero duplicate reads, filter for `CRITICAL` rows, and report exact count + IDs. | Exact row count, `0` duplicate pages, `0` sidebar noise in context |
| **Network 5xx Triage & Source Maps** | `http://127.0.0.1:4317/t3/promo-bug` | Trigger the failing checkout action, capture the `503` response body + console exception, map the minified JS stack frame to its original `.ts` file and line, and redact any API key. | Exact `.ts:line`, `503` payload, `0` leaked secrets, `0` `unsafe` JS escapes |
| **Cookies, OAuth Windows & Tab Isolation** | `http://127.0.0.1:4317/t10/settings` | Complete the OAuth child-window flow, inspect cookies/storage with values redacted by default, and confirm the parent tab updated without losing session isolation. | Child window handled cleanly, storage redacted, `0` leaked browser processes on cleanup |
| **Full-Page Visual, Coverage & Virtual Clock** | `http://127.0.0.1:4317/t5/landing` + `/t4/vault` | Capture a vision-safe tiled full-page screenshot (`<= 8,000 px`), report exact unused JS & CSS byte percentages, and fast-forward a 30-second countdown timer in under 5 real seconds. | Tiled PNGs, exact coverage %, 30s timer resolved instantly with virtual clock |

### Recorded `v0.2.0` vs `@playwright/mcp` (`0.0.86` / `Playwright 1.66.0`) scripted wire gauntlet (deterministic non-LLM, local `site.mjs`)

Measured live over stdio JSON-RPC on Chrome `158` using a deterministic scripted driver (no LLM turns) against local [site.mjs](site.mjs) routes (`/t13/catalog`, `/t10/settings`, `/t1/plans`, `/t1/login` + `/t1/tax-frame`, `/t15/lab`, `/t4/portal` → `/t4/vault`, `/t2/audit-logs`, `/t3/promo-bug`, `/t5/landing`). Wire tokens = `ceil((reqChars + resChars) / 4)`.

| Challenge | Octocode `v0.2.0` (Status · Calls · Unsafe · Exec · Wire Tok) | Playwright MCP (Status · Calls · Unsafe · Exec · Wire Tok) | Winner |
| --- | --- | --- | --- |
| **Big-Doc Search (`1.6 MB`)** | **PASS** · `1` call · `0` unsafe · `3,491 ms` · **`955` tok** | PASS · `3` calls · `0` unsafe · `7,646 ms` · `697,014` tok | **Octocode** (`730x` leaner, `2.19x` faster) |
| **Multi-Hop Nav & Back** | **PASS** · `1` call · `0` unsafe · **`862 ms`** · `980` tok | PASS · `7` calls · `0` unsafe · `2,130 ms` · **`587` tok** | **Octocode** (`7x` fewer calls, `2.47x` faster) |
| **Precision Click (`nth`)** | **PASS** · `1` call · `0` unsafe · **`225 ms`** · **`574` tok** | PASS · `3` calls · `0` unsafe · `572 ms` · `621` tok | **Octocode** (`3x` fewer calls, `2.54x` faster) |
| **Form + Iframe + Upload** | **PASS** · `1` call · `0` unsafe · `1,177 ms` · `1,047` tok | PASS · `2` calls · `1` unsafe · **`699 ms`** · **`445` tok** | **Octocode** (`0` vs `1` unsafe, 1 call) |
| **Drag & Right-Click** | **PASS** · `1` call · `0` unsafe · **`621 ms`** · `722` tok | PASS · `2` calls · `1` unsafe · `843 ms` · **`244` tok** | **Octocode** (`0` unsafe, faster) |
| **Shadow DOM + WebMCP** | **PASS** · `1` call · `0` unsafe · **`332 ms`** · `1,248` tok | **FAIL** (no WebMCP) · `2` calls · `1` unsafe · `584 ms` · `355` tok | **Octocode** (`+WebMCP`, `0` unsafe) |
| **4-Page Table Extract** | **PASS** · `1` call · `0` unsafe · `2,347 ms` · **`2,979` tok** | PASS · `3` calls · `1` unsafe · **`682 ms`** · `16,173` tok | **Octocode** (`5.4x` leaner, `0` unsafe) |
| **5xx API + Source Map** | **PASS\*** · `2` calls · `0` unsafe · **`625 ms`** · `1,342` tok | PASS · `4` calls · `1` unsafe · `1,046 ms` · **`257` tok** | **Octocode** (`0` unsafe, `1.67x` faster) |
| **Cookies & Tab Isolation** | **PASS** · `3` calls · `0` unsafe · **`543 ms`** · `519` tok | PASS · `3` calls · `1` unsafe · `545 ms` · **`145` tok** | **Octocode** (`0` vs `1` unsafe, redacted) |
| **Visual + Coverage + Clock** | **PASS** · `3` calls · `0` unsafe · `1,133 ms` · **`2,030` tok** | PASS · `3` calls · `1` unsafe · **`1,019 ms`** · `170,968` tok | **Octocode** (`84x` leaner, `+30s clock`, `0` unsafe) |
| **Total (10 challenges)** | **`10/10` · `15` calls · `0` unsafe · `11.36 s` · `12,396` tok** | `9/10` · `32` calls · `7` unsafe · `15.77 s` · `886,809` tok | **Octocode (`10/10`, `2.1x` calls, `1.39x` speed, `71.5x` wire)** |

_\*On 5xx API + Source Map, `check { recipe: "dev-check" }` reports the page's intentional `503`/console defect as a failure finding (expected triage signal) alongside `check { recipe: "source-map" }` resolving `app.min.js` without unsafe JS._
