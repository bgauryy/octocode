# Octocode benchmark records

[Return to the comparison](v19-v20-tool-efficiency.md)

Selected data from the Octocode benchmark archive, December 10 and 12, 2026. The source paths below are relative to `packages/octocode-benchmark/results/` in the Octocode repository unless stated otherwise. The tables preserve the source measurements. The comparison calculates percentage changes from totals. The archive also reports geometric means of paired ratios, which can differ from ratios of totals.

## Quality

From `rounds/20.4.0-2026-12-10/SCORECARD.md`, Benchmark summary. The benchmark used Claude Code 2.1.341, runner `claude-sonnet-5-5` and judge `claude-opus-5-5`. The judge received anonymized answers in both orders. A win required a lead of at least two points both times on the same question.

| Comparison | Quality (0–10), head-to-head |
| --- | --- |
| 30 GitHub: v20 `github` preset vs `gh` CLI | 9.67 vs 9.77, 30 / 30 tied |
| All 68: v20 vs v19 | **9.85** vs 9.79, 68 / 68 tied |
| 30 GitHub, second run: v20 `github` preset vs the same `gh` answers | 9.67 vs 9.73, 30 / 30 tied |

The six-tool comparison uses the first head-to-head row. The repeat used new Octocode answers and the original CLI answers. The three-way evaluation in the per-question ledger below scored the CLI separately.

## GitHub research

From `rounds/20.4.0-2026-12-10/COMPARISON.md`, sections 2 and 6. GitHub CLI 2.96.0 ran through the host's shell tool. The six-tool preset used fewer calls on 26 of 30 questions. The harness refused nine shell commands. The other two failed calls returned errors.

| Metric | v20 (`github` preset) | v19 (8 tools) | `gh` CLI | v20 (12 tools) |
|---|---:|---:|---:|---:|
| Tool calls (failed) | **167 (0)** | 239 (2 path, 1 host, 1 unnamed) | 327 (9 refusals, 2 errors) | 195 (3 timeouts) |
| Model calls | **142** | 188 | 173 | 161 |
| Session time: median / total | **29.6 s / 973 s** | 40.1 s / 1,421 s | 34.3 s / 1,267 s | 35.3 s / 1,451 s |
| Reply characters | **902,204** | 1,673,452 | 987,778 | 945,002 |
| New input (of it, tool replies) | **519,455 (430,232)** | 905,207 (808,291) | 530,574 (446,428) | 545,416 (445,721) |
| Output | **116,880** | 167,361 | 137,603 | 129,020 |
| Cache re-reads | 2,855,256 | 8,209,611 | **2,282,893** | 4,866,929 |
| Fixed prefix re-read per model call | 11,969 | 30,516 | **4,364** | 21,253 |
| Cost / per answer with every fact right | **$3.53 / $0.177** | $6.11 / $0.359 | $3.73 / $0.196 | $3.96 / $0.198 |

The estimated model prices per million tokens were $4.00 for cache writes, $0.10 for reads and $10.00 for output. Total tokens equal new input plus output plus cache reads. The paired per-question cost ratio for the preset vs CLI was 0.96 with a 95% interval of 0.87 to 1.07. The observed total cost difference can vary across runs.

## December 12

From `rounds/20.4.0-2026-12-12/GITHUB-30.md`, high effort. The comparison uses the morning's three columns. The evening judge compared the two v20 builds only.

| 30 GitHub questions, one pass | `gh` | v19 | v20 morning |
| --- | ---: | ---: | ---: |
| Quality, morning judge, three answers side by side | **9.73** | 9.60 | 9.60 |
| Questions with a false statement | 2 | **0** | 2 |
| Cost | **$1.91** | $3.30 | $2.22 |
| Tool calls (failed) | 204 | 169 | 152 (2) |
| Model calls | 155 | 149 | **131** |
| Seconds per question | 28 | 33 | 27 |

From `rounds/20.4.0-2026-12-12/COMPARISON.md`, ten questions at the host's default effort. The host was short of memory, so timing is approximate.

| 10 GitHub questions | **v20** (`github` preset, 6 tools) | v19 (4 GitHub tools) | `gh` CLI |
|---|---:|---:|---:|
| Answer quality (0–10) | 9.0 | 9.1 | 9.1 |
| Facts right / missing / wrong / unsupported (74, on 8 questions) | 63 / 9 / 1 / 1 | **66 / 7 / 1 / 0** | 64 / 9 / 1 / 0 |
| Cost | $0.46 | $0.56 | **$0.38** |
| Tool calls (failed) | 40 (2) | **39 (0)** | 46 (9) |
| Model calls | 40 | **36** | 49 |
| Session time, total | **182 s** | 186 s | 216 s |
| Reply characters | 66,165 | 125,427 | **48,747** |
| New input + output tokens | 75,300 | 96,507 | **60,245** |
| Total tokens, with cache re-reads | 651,636 | 783,652 | **372,959** |
| Thinking tokens | 739 | 1,169 | 785 |

## All 68 tasks

From `rounds/20.4.0-2026-12-10/COMPARISON.md`, section 5. Each session ran on the same host. GitHub response times can vary across sessions.

| Metric | v19 (8 tools) | v20 (12 tools) | Ratio v20 / v19 (95% interval) |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.79 / 54 | **9.85 / 59** | 68 / 68 tied |
| Facts on 43 keyed questions: right / missing / wrong / unsupported | 308 / 15 / 0 / 2 | 307 / 17 / 0 / 1 | — |
| Tool calls (failed) | 632 (68) | **339 (3)** | 0.49 (0.41–0.57) |
| Model calls | 511 | **301** | 0.59 (0.52–0.66) |
| Session time: median / total | 39.8 s / 3,224 s | **23.2 s / 2,262 s** | — |
| Reply characters | 4,040,816 | **1,460,447** | 0.27 (0.22–0.33) |
| New input + output | 2,613,665 | **1,119,232** | 0.39 (0.34–0.45) |
| Cache re-reads | 25,025,988 | **8,443,903** | 0.35 (0.30–0.41) |
| Cost | $15.23 | **$6.62** | 0.41 (0.36–0.47), lower on 67 / 68 |

## Local code

From the same comparison, section 3. Of 53 failed calls in v19, 51 failed path validation.

| Metric | v19 (8 tools) | v20 (12 tools) | Change |
|---|---:|---:|---|
| Quality (0–10) / scored 10 | 9.87 / 26 | **10.00 / 30** | 30 / 30 tied |
| Facts on 13 keyed questions: right / missing / wrong | 42 / 1 / 0 | 42 / 1 / 0 | same |
| Tool calls (failed) | 271 (53: 51 `pathValidationFailed`) | **89 (0)** | 0.32× calls, no failure |
| Model calls | 226 | **98** | 0.44× |
| Session time: median / total | 35.2 s / 1,199 s | **13.5 s / 481 s** | 2.5× faster |
| Reply characters | 1,582,221 | **302,711** | 0.19× |
| New input + output | 1,029,840 | **279,546** | 0.28× (0.21–0.35) |
| Total tokens | 11,397,684 | **2,640,805** | 0.23× |
| Cost | $5.99 | **$1.69** | 0.29× (0.23–0.36), lower on 30 / 30 |

## Server measurements

From `rounds/20.4.0-2026-12-10/EXECUTION.md`. The test alternated Octocode 19.1.0 with 20.4.0+49f2e3c1 on an Apple M2 Pro running macOS 26.5.2 and Node 26.4.0. The comparison uses the installed server including its launcher. Values are medians of ten starts and three runs per call. Each first call followed a warm-up read. Memory includes all processes in the server tree.

| | v19 | **v20, as installed** | v20, engine alone |
|---|---:|---:|---:|
| Startup: spawn to tool list | 599 ms | **106 ms** | 35 ms |
| CPU time to start, helpers included | 502 ms | **136 ms** | 80 ms |
| Memory at rest | 80.1 MB | **26.5 MB** | 11.0 MB |
| Processes at rest | 1 | 2 | 1 |
| Threads at rest | 20 | 14 | 7 |
| Short-lived helper processes at startup | 6 | 3 | 3 |
| CPU while idle | 0.02 ms/s | 0.22 ms/s | 0.22 ms/s |

### First calls

| Call | Time, v19 → v20 | CPU time, v19 → v20 | Memory, v19 → v20 | Processes, v19 → v20 |
|---|---:|---:|---:|---:|
| `structureSearch` tree | 174 → **9 ms** | 171 → **19 ms** | 97 → **43 MB** | 1 → 2 |
| `localSearch` text in one crate | 739 → **21 ms** | 790 → **83 ms** | 104 → **56 MB** | 1 → 2 |
| `astSearch` pattern | 353 → **57 ms** | 1,563 → **244 ms** | 105 → **89 MB** | 1 → 2 |
| `localFetch` 120 lines | 34 → **2 ms** | 39 → **2 ms** | 83 → **39 MB** | 1 → 2 |
| `lspSearch` references, TypeScript | 1,620 → **624 ms** | 3,588 → **1,164 ms** | 737 → **206 MB** | **5 → 3** |
| `ghGetFileContent` 120 lines | 937 → **477 ms** | 245 → **21 ms** | 100 → **43 MB** | 1 → 2 |
| `ghSearchCode` in one repository | **799** → 1,646 ms | 223 → **45 ms** | 100 → **48 MB** | 1 → 2 |
| `artifactSearch` resolve on npm | 440 → **417 ms** | 229 → **26 ms** | 101 → **43 MB** | 1 → 2 |

### Repeated calls

| Call | Time, v19 → v20 | CPU time, v19 → v20 |
|---|---:|---:|
| `structureSearch` tree | 15 → **3 ms** | 16 → **3 ms** |
| `localSearch` text in one crate | 573 → **12 ms** | 631 → **21 ms** |
| `astSearch` pattern | 202 → **17 ms** | 1,350 → **55 ms** |
| `localFetch` 120 lines | 47 → **3 ms** | 48 → **2 ms** |
| `lspSearch` references, TypeScript | 161 → **17 ms** | 372 → **29 ms** |
| `ghGetFileContent` 120 lines | 16 → **2 ms** | 17 → **2 ms** |
| `ghSearchCode` in one repository | 11 → **4 ms** | 14 → **3 ms** |
| `artifactSearch` resolve on npm | 12 → **2 ms** | 16 → **2 ms** |

## CPU instructions

From the repository's `docs/V20.md`, Cost per tool call. Each entry is the lowest retired instruction count across three alternating runs. This separate test measures peak server memory differently from the whole-process measurements above.

| Flow (v20 tool · *v19 tool*) | First call, v19 → v20 | Repeat call, v19 → v20 |
|---|---|---|
| structureSearch tree, depth 2 · *localSearch tree* | 1,839M → 77M (**24× less**) | 53M → 6.5M (**8.1× less**) |
| structureSearch files · *localSearch files* | 1,834M → 72M (**25× less**) | 142M → 13M (**11× less**) |
| localSearch `fn ` in one crate · *localSearch text* | 6,811M → 351M (**19× less**) | 4,808M → 49M (**98× less**) |
| localSearch over a whole source tree, files view · *localSearch text, files view* | 6,055M → 6,492M (**+7%**) | 3,802M → 236M (**16× less**) |
| structureSearch match `Arc::new($X)` · *localSearch structural* | 10,122M → 1,531M (**6.6× less**) | 8,206M → 146M (**56× less**) |
| localFetch lines 1–120 · *localGetFileContent startLine/endLine* | 369M → 7.9M (**47× less**) | 369M → 2.7M (**134× less**) |
| localFetch matchString ±5 lines · *localGetFileContent matchString* | 43M → 19M (**2.3× less**) | 37M → 2.4M (**15× less**) |
| localFetch symbols outline · *localGetFileContent minify: symbols* | 169M → 18M (**9.2× less**) | 84M → 2.7M (**30× less**) |
| lspSearch documentSymbols, TypeScript · *lspGetSemantics documentSymbols* | 1,744M → 2,042M (**+17%**) | 76M → 32M (**2.4× less**) |
| lspSearch references, TypeScript · *lspGetSemantics references* | 29,950M → 5,109M (**5.9× less**) | 1,621M → 79M (**20× less**) |
| lspSearch callers, TypeScript · *lspGetSemantics callers* | 29,480M → 5,366M (**5.5× less**) | 852M → 78M (**11× less**) |
| ghSearchCode in one repository · *ghSearch code* | 1,973M → 67M (**29× less**) | 33M → 4.8M (**6.8× less**) |
| ghGetFileContent lines 1–120 · *ghGetFileContent* | 2,088M → 40M (**52× less**) | 61M → 2.1M (**29× less**) |
| ghStructure tree · *ghSearch tree* | 2,096M → 35M (**60× less**) | 26M → 1.8M (**14× less**) |
| ghSearchRepo, 10 by stars · *ghSearch repositories* | 2,162M → 68M (**32× less**) | 119M → 8.1M (**15× less**) |
| ghSearchHistory merged pull requests · *ghSearchHistory pullRequests* | 2,536M → 67M (**38× less**) | 164M → 15M (**11× less**) |
| ghGetHistoryItem one pull request · *ghGetHistoryItem pullRequest* | 2,074M → 59M (**35× less**) | 51M → 3.3M (**15× less**) |
| artifactSearch resolve an npm package · *npmSearch packageName* | 2,085M → 55M (**38× less**) | 42M → 2.2M (**19× less**) |
| artifactSearch search npm, 10 · *npmSearch keywords* | 2,245M → 128M (**17× less**) | 151M → 17M (**9.0× less**) |

The whole-tree test recorded a peak of 97 MB on v19 and 143 MB on v20. The first TypeScript document-symbol lookup included v20 starting its language server.

## GitHub question ledger

From `baselines/github30.md`. Each cell shows the score, model calls, new input plus output tokens and model cost. The CLI scores in this ledger come from a three-way evaluation. Use the [head-to-head scores](#quality) for the direct comparison.

| Question | v20 `github` preset: score · calls · tokens · cost | v20 12 tools: score · calls · tokens · cost | `gh` CLI: score · calls · tokens · cost | v19: score · calls · tokens · cost |
|---|---|---|---|---|
| Next.js route-regex result | 10 · 4 · 6,774 · $0.0396 | 10 · 3 · 4,798 · $0.0313 | 10 · 3 · 8,195 · $0.0398 | 10 · 4 · 12,817 · $0.0737 |
| Repository discovery and bounded absence | 10 · 7 · 23,983 · $0.1284 | 9 · 9 · 22,217 · $0.1409 | 10 · 7 · 25,995 · $0.1384 | 9 · 7 · 25,179 · $0.1541 |
| Flask route history | 9 · 3 · 11,128 · $0.0622 | 9 · 3 · 10,422 · $0.0645 | 9 · 5 · 11,088 · $0.0685 | 9 · 4 · 21,058 · $0.1256 |
| Axios redirect implementation across repositories | 10 · 4 · 18,389 · $0.1025 | 10 · 4 · 20,442 · $0.1130 | 10 · 5 · 19,742 · $0.1079 | 10 · 6 · 40,734 · $0.2200 |
| Vue hydration diff review | 10 · 7 · 60,692 · $0.3200 | 9 · 7 · 67,005 · $0.3484 | 9 · 9 · 48,146 · $0.2741 | 10 · 8 · 58,444 · $0.3250 |
| Express router cross-repository trace | 10 · 5 · 17,362 · $0.0978 | 10 · 7 · 17,018 · $0.1125 | 10 · 10 · 22,522 · $0.1352 | 10 · 9 · 30,894 · $0.1914 |
| Zustand's Next.js integration contract | 10 · 5 · 12,473 · $0.0768 | 10 · 5 · 14,769 · $0.0928 | 10 · 7 · 10,784 · $0.0726 | 10 · 5 · 23,966 · $0.1408 |
| VS Code keybinding dispatch | 9 · 4 · 8,823 · $0.0512 | 9 · 4 · 9,459 · $0.0578 | 9 · 3 · 3,630 · $0.0247 | 8 · 5 · 15,521 · $0.0951 |
| Fastify lifecycle contract | 9 · 4 · 8,889 · $0.0539 | 9 · 4 · 10,753 · $0.0646 | 9 · 7 · 20,071 · $0.1072 | 9 · 5 · 19,192 · $0.1127 |
| Axios repository and Node entry chain | 10 · 5 · 12,218 · $0.0755 | 10 · 7 · 13,829 · $0.0960 | 8.5 · 4 · 10,573 · $0.0591 | 8.5 · 7 · 25,227 · $0.1534 |
| Esbuild JavaScript-to-Go service boundary | 10 · 4 · 19,760 · $0.1083 | 10 · 9 · 35,571 · $0.2113 | 10 · 7 · 34,843 · $0.1873 | 10 · 6 · 48,536 · $0.2565 |
| Stream and EventEmitter wiring | 10 · 3 · 9,364 · $0.0555 | 10 · 3 · 8,566 · $0.0569 | 10 · 4 · 9,350 · $0.0637 | 10 · 7 · 19,096 · $0.1267 |
| Redis security issue and fix PR | 10 · 4 · 14,134 · $0.0768 | 10 · 4 · 16,028 · $0.0889 | 10 · 7 · 15,612 · $0.0844 | 10 · 7 · 29,226 · $0.1664 |
| Vitest's dependency on Vite | 9 · 2 · 5,402 · $0.0297 | 10 · 2 · 5,336 · $0.0306 | 9 · 4 · 5,275 · $0.0310 | 9 · 3 · 9,623 · $0.0565 |
| Hono JSX array component PR | 9 · 4 · 15,930 · $0.0853 | 9 · 4 · 16,186 · $0.0905 | 9 · 5 · 18,771 · $0.1020 | 9 · 7 · 28,705 · $0.1673 |
| ESLint parser dependency chain | 10 · 4 · 9,924 · $0.0558 | 10 · 4 · 8,824 · $0.0579 | 10 · 4 · 6,762 · $0.0426 | 10 · 4 · 17,681 · $0.0981 |
| Next.js fetch request memoization | 10 · 5 · 20,952 · $0.1204 | 10 · 5 · 16,878 · $0.1089 | 10 · 5 · 17,015 · $0.0997 | 10 · 7 · 30,834 · $0.1899 |
| Vite dependency-section membership | 10 · 3 · 10,485 · $0.0616 | 10 · 3 · 17,064 · $0.0955 | 9 · 4 · 6,326 · $0.0420 | 9 · 5 · 29,568 · $0.1685 |
| Node child-process async and sync paths | 9 · 6 · 32,036 · $0.1719 | 9 · 5 · 30,405 · $0.1706 | 9 · 6 · 28,450 · $0.1499 | 9 · 8 · 46,792 · $0.2695 |
| Actions toolkit exec output path | 10 · 4 · 18,601 · $0.1055 | 10 · 5 · 18,694 · $0.1146 | 10 · 4 · 17,657 · $0.0925 | 10 · 7 · 44,518 · $0.2555 |
| LangChain createAgent flow and graph | 10 · 6 · 41,453 · $0.2202 | 10 · 8 · 29,952 · $0.1944 | 10 · 7 · 38,520 · $0.2085 | 10 · 9 · 63,489 · $0.3571 |
| Axios release-range compare | 9 · 4 · 14,251 · $0.0827 | 10 · 4 · 18,597 · $0.1069 | 10 · 4 · 17,605 · $0.0932 | 9 · 4 · 22,797 · $0.1248 |
| Linux write() syscall to VFS dispatch flow | 10 · 3 · 12,190 · $0.0791 | 10 · 4 · 16,604 · $0.1055 | 10 · 5 · 21,615 · $0.1328 | 10 · 5 · 40,247 · $0.2274 |
| Axios code affected by buildFullPath | 10 · 3 · 14,655 · $0.0860 | 9 · 5 · 20,109 · $0.1276 | 10 · 10 · 27,093 · $0.1722 | 10 · 5 · 24,502 · $0.1468 |
| Axios PR selected-patch and review thread | 9 · 7 · 21,908 · $0.1293 | 10 · 7 · 21,301 · $0.1342 | 10 · 5 · 23,193 · $0.1299 | 10 · 5 · 27,563 · $0.1588 |
| Zustand documentation surface | 10 · 7 · 21,921 · $0.1254 | 9 · 7 · 19,807 · $0.1243 | 10 · 6 · 27,916 · $0.1411 | 10 · 7 · 38,970 · $0.2165 |
| React Query public API surface | 10 · 5 · 26,736 · $0.1637 | 10 · 7 · 25,518 · $0.1651 | 10 · 5 · 23,521 · $0.1554 | 10 · 5 · 46,852 · $0.2596 |
| Hermes agent memory management | 9 · 8 · 64,594 · $0.3426 | 9 · 10 · 76,401 · $0.4122 | 10 · 10 · 77,198 · $0.4074 | 9 · 11 · 104,491 · $0.5754 |
| MCP HTTP transport authorization flow | 10 · 5 · 38,819 · $0.1951 | 10 · 5 · 30,000 · $0.1609 | 10 · 4 · 30,149 · $0.1532 | 10 · 8 · 57,517 · $0.3244 |
| Chromium inter-process communication | 9 · 7 · 42,489 · $0.2286 | 10 · 7 · 51,883 · $0.2794 | 10 · 7 · 40,560 · $0.2137 | 9 · 8 · 68,529 · $0.3773 |
| **All 30** | **9.67 · 142 · 636,335 · $3.53** | 9.67 · 161 · 674,436 · $3.96 | 9.68 · 173 · 668,177 · $3.73 | 9.55 · 188 · 1,072,568 · $6.11 |

## Local question ledger

From `baselines/local-core30.md`. Each cell shows the score, model calls, failed tool calls, new input plus output tokens and model cost.

| Question | v20: score · calls · failed tool calls · tokens · cost | v19: score · calls · failed tool calls · tokens · cost |
|---|---|---|
| Tokio's free spawn_blocking function | 10 · 4 · 0 · 9,181 · $0.0559 | 10 · 5 · 1 · 17,996 · $0.1061 |
| Lodash chunk body | 10 · 4 · 0 · 5,694 · $0.0406 | 10 · 5 · 1 · 13,154 · $0.0838 |
| Prometheus chunk encoding directory | 10 · 3 · 0 · 5,128 · $0.0363 | 10 · 4 · 2 · 7,813 · $0.0571 |
| Redis listpack encoding constant | 10 · 3 · 0 · 7,126 · $0.0404 | 10 · 6 · 1 · 27,812 · $0.1507 |
| Cats Functor type class | 10 · 4 · 0 · 7,125 · $0.0456 | 9 · 5 · 1 · 11,679 · $0.0761 |
| Django get_random_string | 10 · 3 · 0 · 5,183 · $0.0328 | 10 · 5 · 1 · 14,621 · $0.0867 |
| Excalidraw isTextBindableContainer call sites | 10 · 3 · 0 · 7,545 · $0.0489 | 10 · 11 · 3 · 90,432 · $0.4825 |
| Prometheus NewRangeQuery callers | 10 · 3 · 0 · 9,660 · $0.0577 | 10 · 13 · 1 · 58,950 · $0.3555 |
| Tokio fs functions that skip asyncify | 10 · 5 · 0 · 22,943 · $0.1303 | 10 · 7 · 2 · 60,208 · $0.3210 |
| Django SuspiciousOperation subclasses | 10 · 2 · 0 · 6,821 · $0.0418 | 10 · 13 · 3 · 66,438 · $0.3939 |
| Django query.py outline | 10 · 2 · 0 · 6,043 · $0.0405 | 10 · 5 · 1 · 20,627 · $0.1218 |
| Excalidraw package dependency sections | 10 · 2 · 0 · 3,591 · $0.0238 | 10 · 6 · 2 · 25,802 · $0.1437 |
| Tokio backtrace dependency | 10 · 2 · 0 · 6,077 · $0.0340 | 10 · 7 · 1 · 40,788 · $0.2157 |
| Guava ForwardingCollection subclasses | 10 · 3 · 0 · 8,539 · $0.0549 | 10 · 6 · 1 · 24,165 · $0.1481 |
| Redis setGenericCommand callers | 10 · 3 · 0 · 18,427 · $0.0947 | 9 · 9 · 2 · 35,829 · $0.2161 |
| Newtonsoft license headers behind a BOM | 10 · 3 · 0 · 4,231 · $0.0336 | 10 · 7 · 2 · 19,099 · $0.1253 |
| Checker declarations in an 8 MB fixture | 10 · 4 · 0 · 6,102 · $0.0480 | 10 · 5 · 2 · 18,197 · $0.1154 |
| LangChain v1 langgraph pin and lock | 10 · 2 · 0 · 1,238 · $0.0131 | 10 · 7 · 1 · 29,229 · $0.1657 |
| TypeScript assignability diagnostic codes | 10 · 2 · 0 · 4,493 · $0.0285 | 10 · 9 · 2 · 27,735 · $0.1755 |
| Histogram in Rust versus Go | 10 · 3 · 0 · 7,721 · $0.0451 | 10 · 6 · 2 · 14,491 · $0.0952 |
| Django non-ASCII static file | 10 · 3 · 0 · 8,905 · $0.0523 | 10 · 5 · 1 · 15,116 · $0.0952 |
| pkg/errors in Prometheus | 10 · 4 · 0 · 19,664 · $0.1149 | 10 · 11 · 4 · 80,960 · $0.4462 |
| Prometheus target relabeling function | 10 · 3 · 0 · 10,641 · $0.0604 | 10 · 4 · 1 · 13,806 · $0.0837 |
| TypeScript compiler pins across three repos | 10 · 3 · 0 · 7,804 · $0.0496 | 9 · 8 · 2 · 62,289 · $0.3272 |
| Kubelet eviction decisions | 10 · 4 · 0 · 20,646 · $0.1089 | 10 · 9 · 2 · 45,545 · $0.2660 |
| Sorted-set add option conflicts | 10 · 3 · 0 · 7,007 · $0.0420 | 10 · 8 · 2 · 40,660 · $0.2253 |
| Tokio work-stealing search | 10 · 5 · 0 · 16,756 · $0.0976 | 9 · 9 · 2 · 43,419 · $0.2590 |
| Django CSRF checks on HTTPS | 10 · 4 · 0 · 8,537 · $0.0573 | 10 · 7 · 2 · 23,110 · $0.1440 |
| Guava cache weight eviction | 10 · 6 · 0 · 19,754 · $0.1145 | 10 · 9 · 3 · 41,496 · $0.2473 |
| JSON lexer surrogate pairs | 10 · 3 · 0 · 6,964 · $0.0414 | 10 · 15 · 2 · 38,374 · $0.2627 |
| **All 30** | **10 · 98 · 0 · 279,546 · $1.69** | 9.87 · 226 · 53 · 1,029,840 · $5.99 |
