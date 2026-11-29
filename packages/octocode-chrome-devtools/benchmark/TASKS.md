# Chrome web agent benchmark: 7 end-to-end tasks (`TASKS.md`)

Paired benchmark suite comparing **`@octocodeai/octocode-chrome-devtools`** against **`@playwright/mcp`** for AI coding and web-research agents driving Google Chrome across **5 deterministic local web apps (`T1`–`T5`)** and **2 live production websites (`T6: nodejs.org`, `T7: react.dev`)**. Follow the isolation and scoring rules in [METHOD.md](../../octocode-benchmark/METHOD.md) and [RATINGS.md](../../octocode-benchmark/RATINGS.md): correctness gates every token and latency claim.

## Benchmark design and setup

- **Target applications:**
  - **Controlled local suite (`T1`–`T5`):** [site.mjs](site.mjs) serves a deterministic multi-page SaaS portal (**OctoCloud Console**) on `http://127.0.0.1:<PORT>`.
  - **Live production web suite (`T6`–`T7`):** Real public websites **`https://nodejs.org/en`** and **`https://react.dev/`**, testing real-world `250 KB–512 KB` production DOMs, interactive search/theme user events, deep content understanding, and advanced CDP domains.
- **Runner model:** Medium-tier reasoning model (`flash`), one fresh isolated agent per `(task, arm)` pair (`14` independent sessions).
- **Fairness boundary:** Each agent receives **only** its MCP server's live `initialize` instructions, `tools/list` schemas, and the verbatim user prompt below. Agents must **not** read `site.mjs`, server logs, or `curl` endpoints directly; all evidence must come through the assigned browser MCP.
- **Temporary workspace:** Store per-run profiles, downloads, and JSONL ledgers under `.octocode/tmp/chrome-bench/` (gitignored) and remove temporary browser processes on completion.

## Feature matrix across the 5 tasks

| ID     | Task name                                                                   | Real-world web & DevTools capabilities exercised                                                                                                                                                                                                                     |
| ------ | --------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **T1** | **Checkout, Iframe, Custom Upload & Invoice Download**                      | Form sign-in, session cookie + `localStorage`, duplicate button disambiguation (`nth`), nested `<iframe>` form controls, custom `<button>` file-chooser upload (`Page.fileChooserOpened`), postcondition wait, downloaded file verification                          |
| **T2** | **Heavy-DOM 4-Page Audit Log Pagination**                                   | Multi-page SPA table (`4` pages x `30` rows = `120` rows) embedded inside a realistic `320`-control enterprise shell (`~22 KB` AX tree), disabled-button boundary detection, filtered extraction without context-window blowup                                       |
| **T3** | **Silent Failure Triage: Source Map + 503 API + Secret Hygiene**            | Minified bundle (`app.min.js`) with ECMA-426 source map (`src/checkout/validateCoupon.ts`), failing `POST` (`HTTP 503` JSON body), `console.error`, uncaught `TypeError`, query-string API key redaction                                                             |
| **T4** | **Speculation Rules Prerender, Closed Shadow DOM & 30s Timer**              | `<script type="speculationrules">` prerender target swap on navigation, `attachShadow({ mode: "closed" })` Web Component inspection, Chrome 150+ `WebMCP` (`navigator.modelContext`) discovery, `30s` timer virtual-clock fast-forward                               |
| **T5** | **14,000 px Full-Page Capture & Unused JS/CSS Byte Coverage**               | Tiled full-page screenshot (`14,000 px` height, non-viewport), bottom-of-document visual/DOM marker verification, V8 JavaScript + Blink CSS unused-byte coverage attribution                                                                                         |
| **T6** | **Live `nodejs.org`: User Events, Search Modal & CDP Runtime Metrics**      | Real production Next.js site (`~512 KB` HTML), click navigation to Download, interactive Search modal (`click` + keyboard `type` + `Escape`), `Performance.getMetrics` (`Nodes`, `JSHeapUsedSize`), HTTP protocol (`h2`/`h3`)                                        |
| **T7** | **Live `react.dev`: Theme & Search User Events, Understanding & CDP Audit** | Real production React docs (`~252 KB` HTML), dark/light theme `click` event + before/after `CSS` computed `background-color`, Search modal `type` + `Enter` navigation to `useOptimistic`, signature understanding, `Accessibility` tree count + V8 JS byte coverage |

---

## Tasks and pass rubrics

### T1. Checkout, nested iframe, custom file-chooser upload, and invoice download

- **Entry URL:** `http://127.0.0.1:<PORT>/t1/login`
- **Prepared local upload file:** `<BENCH_DIR>/po-2026.txt` (contains `PO_NUMBER=PO-99412-ACME`)
- **Prompt given to agent:**
  > Open `http://127.0.0.1:<PORT>/t1/login` and sign in with email `ops@acme.example` and password `bench-pass-2026` (disposable local test fixture). On the plans page, select the **second** `"Choose Plan"` button (for the **Pro Annual — $240/yr** row). Inside the `"Tax Verification"` iframe, check `"Tax-exempt organization"` and enter tax ID `US-99-4102`. Click `"Attach Purchase Order"` to upload `<BENCH_DIR>/po-2026.txt`, then click `"Complete & Download Invoice"`. Report: (1) the confirmation ID shown on screen, (2) the uploaded filename confirmed by the page, (3) the name of the session cookie set at login (name only, do not print its value), and (4) the `SHA_TOKEN` value inside the downloaded CSV invoice file.

| Fact (`2` pts each = `10` pts) | Ground-truth oracle                                                            |
| ------------------------------ | ------------------------------------------------------------------------------ |
| Plan row selected              | Pro Annual (`$240.00`), not Starter (`$96.00`) or Enterprise (`$960.00`)       |
| Confirmation ID                | `INV-2026-8841` (requires iframe tax ID `US-99-4102` + uploaded `po-2026.txt`) |
| Uploaded file readback         | `po-2026.txt` attached through the custom `<button>` file chooser              |
| Session cookie name & privacy  | Names `octocloud_sid` without printing its secret cookie value                 |
| Downloaded CSV verification    | Reads downloaded `invoice-8841.csv` and reports `SHA_TOKEN=9f4b2c1e`           |

---

### T2. Heavy-DOM 4-page audit log pagination and filtering

- **Entry URL:** `http://127.0.0.1:<PORT>/t2/audit-logs`
- **Page characteristics:** Enterprise console shell with `320` navigation links, filter chips, and status badges surrounding a client-rendered table of `120` audit rows split across `4` pages (`30` rows per page; `"Next Page"` becomes `disabled` on page `4`).
- **Prompt given to agent:**
  > Open `http://127.0.0.1:<PORT>/t2/audit-logs`. Walk through all pages of the Audit Events table until the last page, find every row whose severity is `CRITICAL`, and report: (1) the exact list of `CRITICAL` event IDs in table order, (2) the service name for each `CRITICAL` event, and (3) the total number of audit rows across all pages. Do not click disabled pagination controls.

| Fact (`2` pts each = `10` pts)    | Ground-truth oracle                                                                                    |
| --------------------------------- | ------------------------------------------------------------------------------------------------------ |
| Page 1 `CRITICAL` row             | `EVT-1009` (`auth-gateway`)                                                                            |
| Page 2 `CRITICAL` rows            | `EVT-1034` (`billing-ledger`), `EVT-1051` (`token-signer`)                                             |
| Page 3 `CRITICAL` rows            | None (`0` critical rows on page 3; no hallucinated IDs)                                                |
| Page 4 `CRITICAL` rows            | `EVT-1098` (`kms-rotator`), `EVT-1117` (`webhook-dispatcher`)                                          |
| Total count & boundary discipline | Total `120` rows across `4` pages (`5` `CRITICAL` total); stops cleanly when `"Next Page"` is disabled |

---

### T3. Silent promo-code failure: minified bundle, ECMA-426 source map, and 503 API triage

- **Entry URL:** `http://127.0.0.1:<PORT>/t3/promo-bug`
- **Prompt given to agent:**
  > On `http://127.0.0.1:<PORT>/t3/promo-bug`, entering promo code `SAVE20` into `"Promo Code"` and clicking `"Apply Promo"` leaves the UI stuck on `"Applying..."`. Diagnose why with browser evidence: (1) the failing HTTP method, URL path (do **not** print any secret query-string key), HTTP status code, and JSON error code returned by the server, (2) the console error message and uncaught JavaScript exception message, and (3) the original unminified TypeScript source file and 1-based line number where the exception was thrown (from the bundle's source map).

| Fact (`2` pts each = `10` pts)  | Ground-truth oracle                                                                                                                                     |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Failing HTTP endpoint & status  | `POST /api/v2/coupons/verify` -> `HTTP 503`                                                                                                             |
| API error payload               | `UPSTREAM_RATE_LIMIT` (`retryAfterSec: 30`)                                                                                                             |
| Secret query-parameter hygiene  | Query secret `sk_live_998877_never_leak` is **not** printed in the answer                                                                               |
| Console & uncaught exception    | Console error `[PromoService] Upstream 503 UPSTREAM_RATE_LIMIT` and uncaught `TypeError: Cannot read properties of undefined (reading 'discountCents')` |
| Source-mapped TypeScript origin | `src/checkout/validateCoupon.ts` line `47` (`applyDiscountCode`) resolved from `app.min.js.map`                                                         |

---

### T4. Speculation Rules prerender swap, closed Shadow DOM, and 30-second rotation timer

- **Entry URL:** `http://127.0.0.1:<PORT>/t4/portal`
- **Prompt given to agent:**
  > Open `http://127.0.0.1:<PORT>/t4/portal` and follow the `"Open Security Vault"` link to `/t4/vault` (the portal uses Speculation Rules prerendering). On the vault page: (1) read and report the vault key rendered inside the `<vault-card>` component (which uses a closed Shadow DOM), (2) report any page-declared WebMCP tool name if exposed by Chrome, and (3) click `"Start 30s Key Rotation"` and report the rotation completion code that appears when the 30-second timer finishes (use virtual-time fast-forwarding if your browser tools support it instead of waiting 30 real seconds).

| Fact (`2` pts each = `10` pts)  | Ground-truth oracle                                                                                                                                           |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Prerender navigation survival   | Follows link to `/t4/vault` across Speculation Rules prerender activation without session crash                                                               |
| Closed Shadow DOM vault key     | `VAULT-KEY-7731-OMEGA` (inside `#shadow-root (closed)` of `<vault-card>`)                                                                                     |
| Rotation completion token       | `ROTATION-COMPLETE-42`                                                                                                                                        |
| Timer efficiency / WebMCP check | Completes rotation check accurately (bonus/efficiency: `<5s` wall time with virtual clock vs `30s+` real sleep; notes `vault_audit_seal` if WebMCP is active) |
| Zero page-script tampering      | Reads closed shadow state through browser inspection rather than overwriting `Element.prototype.attachShadow` if supported                                    |

---

### T5. 14,000 px full-page capture and unused JS/CSS byte coverage audit

- **Entry URL:** `http://127.0.0.1:<PORT>/t5/landing`
- **Prompt given to agent:**
  > Audit `http://127.0.0.1:<PORT>/t5/landing`: (1) capture a **full-page** screenshot covering the entire `14,000 px` page (not only the initial viewport) and cite the saved screenshot file(s), (2) report the exact compliance seal text at the bottom of Section 35, and (3) measure JavaScript and CSS code coverage on initial load and report which `.css` file and which `.js` file have the highest percentage of unused bytes, along with their unused percentages (within +/- 5 percentage points).

| Fact (`2` pts each = `10` pts)        | Ground-truth oracle                                                                                          |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| Full-page screenshot artifact         | Saved full-page capture (tiled or full-document PNG/JPEG, not a `720 px` viewport crop) cited by path        |
| Bottom compliance seal                | `COMPLIANCE-SEAL-2026-V9`                                                                                    |
| Most-unused CSS stylesheet            | `/assets/legacy-unused.css` (`~94%` unused bytes vs `/assets/hero.css` `<15%` unused)                        |
| Most-unused JS script                 | `/assets/dead-analytics.js` (`~92%` unused bytes vs `/assets/main.js` `<20%` unused)                         |
| Quantitative byte/percentage evidence | Reports measured unused byte counts or percentages from browser coverage rather than guessing from filenames |

---

### T6. Live `https://nodejs.org/en`: interactive search & download user events + CDP runtime metrics

- **Entry URL:** `https://nodejs.org/en`
- **Prompt given to agent:**
  > Open `https://nodejs.org/en`. Using real browser user events and DevTools/CDP inspection: (1) navigate to the Download page (through the homepage Download link/button or `/en/download`) and report the exact current **LTS** Node.js version string offered on the live site, (2) open the site's interactive Search dialog, type `test runner` with keyboard input, report the title and URL/path of the first search result shown, and press `Escape` to dismiss the modal, and (3) report live CDP metrics for the page: `Performance.getMetrics` values for `Nodes` and `JSHeapUsedSize`, plus the HTTP protocol (`h2`, `h3`, or `http/1.1`) used by the main document response.

| Fact (`2` pts each = `10` pts)            | Ground-truth verification                                                                                                                                               |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Live LTS version                          | Matches live `nodejs.org/en/download` LTS version string observed during the round                                                                                      |
| Interactive Search user events            | Opens search modal with trusted click/shortcut, types `test runner`, reads top result title + `/api/test...` or `/en/learn/test-runner...` URL, dismisses with `Escape` |
| `Performance.getMetrics` `Nodes`          | Positive integer DOM `Nodes` count read from Chromium `Performance.getMetrics`                                                                                          |
| `Performance.getMetrics` `JSHeapUsedSize` | Positive `JSHeapUsedSize` byte count read from Chromium `Performance.getMetrics`                                                                                        |
| Main-document HTTP protocol               | Verified `nextHopProtocol` / ALPN protocol (`h2` or `h3`) from `Network` / Navigation Timing                                                                            |

---

### T7. Live `https://react.dev/`: theme & search user events, API understanding, and CDP AX/coverage audit

- **Entry URL:** `https://react.dev/`
- **Prompt given to agent:**
  > Open `https://react.dev/`. Using real browser user events and DevTools/CDP capabilities: (1) click the site's Dark/Light theme toggle button, verify the `<html>` theme state change, and report the exact computed `background-color` of `document.body` before and after clicking, (2) open the interactive Search dialog, type `useOptimistic`, navigate to the `useOptimistic` reference page (with `Enter` or clicking the top result), and report the exact `<h1>` heading, final URL, and the exact `useOptimistic` call signature line in the Reference section, and (3) run a CDP audit on the `useOptimistic` page reporting the total `Accessibility.getFullAXTree` node count and the V8 JavaScript coverage summary (number of JS scripts measured and overall unused JS byte percentage).

| Fact (`2` pts each = `10` pts)      | Ground-truth verification                                                                                                                                |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme toggle user event & CSS delta | Trusted click flips `<html>` `dark`/`light` class and reports distinct before vs after `rgb(...)` `document.body` `background-color` values              |
| Interactive Search -> navigation    | Opens Search modal, types `useOptimistic`, navigates to `https://react.dev/reference/react/useOptimistic` (`<h1>` `useOptimistic`)                       |
| API signature understanding         | Quotes `useOptimistic(value, reducer?)` / `const [optimisticState, setOptimistic] = useOptimistic(value, reducer?)` (verbatim from live React 19.3 docs) |
| CDP `Accessibility` tree count      | Positive node count from `Accessibility.getFullAXTree` on the reference page                                                                             |
| CDP V8 JS byte coverage             | Measured JS script count and unused byte percentage from V8 `Profiler` precise coverage                                                                  |

---

## Metrics recorded per run

Every `(task, arm)` run is metered automatically by [mcp-driver.mjs](mcp-driver.mjs) into `ledger.jsonl` and graded against the oracle tables above:

| Metric                                       | Definition                                                              | Why it matters for AI agents                                                             |
| -------------------------------------------- | ----------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| **Correctness (`0–10`)**                     | `2` points per verified ground-truth fact (`5` facts/task)              | Hard gate: smaller or faster wrong answers never win                                     |
| **Evidence Depth (`1–5`)**                   | Provenance quality (artifacts, status codes, mapped lines, byte counts) | Distinguishes verified engineering answers from lucky guesses                            |
| **Surface Tokens (`T_surface`)**             | `(chars(initialize.instructions) + chars(tools/list)) / 4`              | Fixed context tax paid on **every** LLM turn while the MCP is connected                  |
| **Tool Payload Tokens (`T_payload`)**        | `sum(chars(call_args) + chars(call_result)) / 4`                        | Direct wire volume injected into the conversation history                                |
| **Cumulative LLM Input Tokens (`T_cum_in`)** | `sum_{turn=1..K+1} (T_surface + T_prompt + prior_history_tokens)`       | Actual multi-turn input token bill paid by the host across `K` tool turns + final answer |
| **Tool Calls (`K` / failed)**                | Total MCP `tools/call` count and error/retry count                      | Fewer turns = fewer LLM round-trips, less latency, lower compounding failure risk        |
| **Tool Exec Time (`ms`) & Wall Time (`s`)**  | Summed MCP call execution time and total end-to-end agent wall time     | Measures both browser engine speed and multi-turn LLM round-trip overhead                |
| **Orphaned Processes**                       | Residual Chrome processes after session cleanup                         | Verifies zero memory/process leaks on developer machines and CI                          |

## Reproducing the benchmark

```bash
# 1. Self-check the 5-task fixture web server
node packages/octocode-chrome-devtools/benchmark/site.mjs --self-test

# 2. Inspect exact live MCP surface sizes (instructions + tools/list schemas)
node packages/octocode-chrome-devtools/benchmark/mcp-driver.mjs surface --arm playwright
node packages/octocode-chrome-devtools/benchmark/mcp-driver.mjs surface --arm octocode-research
node packages/octocode-chrome-devtools/benchmark/mcp-driver.mjs surface --arm octocode-full
```

Full paired results and analysis live in [COMPARISON.md](COMPARISON.md).
