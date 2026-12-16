# GitHub research: per-question ledger (same host, 2026-12-10)

Per-question results for the [30 GitHub research questions](../../questions/github/README.md) on Claude Code
`2.1.341`, runner `claude-sonnet-5-5`, one pass. Scores are the blind `claude-opus-5-5` judge's mean of both
orders: v19, v20 (12 tools) and `gh` from the three-way campaign; v20 (`github` preset) from its two-way campaign
with `gh`. Calls are model calls; tokens are new input + output. Every pair tied on every question (a win needs
both orders to agree by 2 points). Summary: [COMPARISON.md](../rounds/20.4.0-2026-12-10/COMPARISON.md).

| Question | v20 `github` preset: score · calls · tokens · cost | v20 12 tools: score · calls · tokens · cost | `gh` CLI: score · calls · tokens · cost | v19: score · calls · tokens · cost |
|---|---|---|---|---|
| [Next.js route-regex result](../../questions/github/Q1.md) | 10 · 4 · 6,774 · $0.0396 | 10 · 3 · 4,798 · $0.0313 | 10 · 3 · 8,195 · $0.0398 | 10 · 4 · 12,817 · $0.0737 |
| [Repository discovery and bounded absence](../../questions/github/Q2.md) | 10 · 7 · 23,983 · $0.1284 | 9 · 9 · 22,217 · $0.1409 | 10 · 7 · 25,995 · $0.1384 | 9 · 7 · 25,179 · $0.1541 |
| [Flask route history](../../questions/github/Q3.md) | 9 · 3 · 11,128 · $0.0622 | 9 · 3 · 10,422 · $0.0645 | 9 · 5 · 11,088 · $0.0685 | 9 · 4 · 21,058 · $0.1256 |
| [Axios redirect implementation across repositories](../../questions/github/Q4.md) | 10 · 4 · 18,389 · $0.1025 | 10 · 4 · 20,442 · $0.1130 | 10 · 5 · 19,742 · $0.1079 | 10 · 6 · 40,734 · $0.2200 |
| [Vue hydration diff review](../../questions/github/Q5.md) | 10 · 7 · 60,692 · $0.3200 | 9 · 7 · 67,005 · $0.3484 | 9 · 9 · 48,146 · $0.2741 | 10 · 8 · 58,444 · $0.3250 |
| [Express router cross-repository trace](../../questions/github/Q6.md) | 10 · 5 · 17,362 · $0.0978 | 10 · 7 · 17,018 · $0.1125 | 10 · 10 · 22,522 · $0.1352 | 10 · 9 · 30,894 · $0.1914 |
| [Zustand's Next.js integration contract](../../questions/github/Q7.md) | 10 · 5 · 12,473 · $0.0768 | 10 · 5 · 14,769 · $0.0928 | 10 · 7 · 10,784 · $0.0726 | 10 · 5 · 23,966 · $0.1408 |
| [VS Code keybinding dispatch](../../questions/github/Q8.md) | 9 · 4 · 8,823 · $0.0512 | 9 · 4 · 9,459 · $0.0578 | 9 · 3 · 3,630 · $0.0247 | 8 · 5 · 15,521 · $0.0951 |
| [Fastify lifecycle contract](../../questions/github/Q9.md) | 9 · 4 · 8,889 · $0.0539 | 9 · 4 · 10,753 · $0.0646 | 9 · 7 · 20,071 · $0.1072 | 9 · 5 · 19,192 · $0.1127 |
| [Axios repository and Node entry chain](../../questions/github/Q10.md) | 10 · 5 · 12,218 · $0.0755 | 10 · 7 · 13,829 · $0.0960 | 8.5 · 4 · 10,573 · $0.0591 | 8.5 · 7 · 25,227 · $0.1534 |
| [Esbuild JavaScript-to-Go service boundary](../../questions/github/Q11.md) | 10 · 4 · 19,760 · $0.1083 | 10 · 9 · 35,571 · $0.2113 | 10 · 7 · 34,843 · $0.1873 | 10 · 6 · 48,536 · $0.2565 |
| [Stream and EventEmitter wiring](../../questions/github/Q12.md) | 10 · 3 · 9,364 · $0.0555 | 10 · 3 · 8,566 · $0.0569 | 10 · 4 · 9,350 · $0.0637 | 10 · 7 · 19,096 · $0.1267 |
| [Redis security issue and fix PR](../../questions/github/Q13.md) | 10 · 4 · 14,134 · $0.0768 | 10 · 4 · 16,028 · $0.0889 | 10 · 7 · 15,612 · $0.0844 | 10 · 7 · 29,226 · $0.1664 |
| [Vitest’s dependency on Vite](../../questions/github/Q14.md) | 9 · 2 · 5,402 · $0.0297 | 10 · 2 · 5,336 · $0.0306 | 9 · 4 · 5,275 · $0.0310 | 9 · 3 · 9,623 · $0.0565 |
| [Hono JSX array component PR](../../questions/github/Q15.md) | 9 · 4 · 15,930 · $0.0853 | 9 · 4 · 16,186 · $0.0905 | 9 · 5 · 18,771 · $0.1020 | 9 · 7 · 28,705 · $0.1673 |
| [ESLint parser dependency chain](../../questions/github/Q16.md) | 10 · 4 · 9,924 · $0.0558 | 10 · 4 · 8,824 · $0.0579 | 10 · 4 · 6,762 · $0.0426 | 10 · 4 · 17,681 · $0.0981 |
| [Next.js fetch request memoization](../../questions/github/Q17.md) | 10 · 5 · 20,952 · $0.1204 | 10 · 5 · 16,878 · $0.1089 | 10 · 5 · 17,015 · $0.0997 | 10 · 7 · 30,834 · $0.1899 |
| [Vite dependency-section membership](../../questions/github/Q18.md) | 10 · 3 · 10,485 · $0.0616 | 10 · 3 · 17,064 · $0.0955 | 9 · 4 · 6,326 · $0.0420 | 9 · 5 · 29,568 · $0.1685 |
| [Node child-process async and sync paths](../../questions/github/Q19.md) | 9 · 6 · 32,036 · $0.1719 | 9 · 5 · 30,405 · $0.1706 | 9 · 6 · 28,450 · $0.1499 | 9 · 8 · 46,792 · $0.2695 |
| [Actions toolkit exec output path](../../questions/github/Q20.md) | 10 · 4 · 18,601 · $0.1055 | 10 · 5 · 18,694 · $0.1146 | 10 · 4 · 17,657 · $0.0925 | 10 · 7 · 44,518 · $0.2555 |
| [LangChain createAgent flow and graph](../../questions/github/Q21.md) | 10 · 6 · 41,453 · $0.2202 | 10 · 8 · 29,952 · $0.1944 | 10 · 7 · 38,520 · $0.2085 | 10 · 9 · 63,489 · $0.3571 |
| [Axios release-range compare](../../questions/github/Q22.md) | 9 · 4 · 14,251 · $0.0827 | 10 · 4 · 18,597 · $0.1069 | 10 · 4 · 17,605 · $0.0932 | 9 · 4 · 22,797 · $0.1248 |
| [Linux write() syscall to VFS dispatch flow](../../questions/github/Q23.md) | 10 · 3 · 12,190 · $0.0791 | 10 · 4 · 16,604 · $0.1055 | 10 · 5 · 21,615 · $0.1328 | 10 · 5 · 40,247 · $0.2274 |
| [Axios buildFullPath blast radius](../../questions/github/Q24.md) | 10 · 3 · 14,655 · $0.0860 | 9 · 5 · 20,109 · $0.1276 | 10 · 10 · 27,093 · $0.1722 | 10 · 5 · 24,502 · $0.1468 |
| [Axios PR selected-patch and review thread](../../questions/github/Q25.md) | 9 · 7 · 21,908 · $0.1293 | 10 · 7 · 21,301 · $0.1342 | 10 · 5 · 23,193 · $0.1299 | 10 · 5 · 27,563 · $0.1588 |
| [Zustand documentation surface](../../questions/github/Q26.md) | 10 · 7 · 21,921 · $0.1254 | 9 · 7 · 19,807 · $0.1243 | 10 · 6 · 27,916 · $0.1411 | 10 · 7 · 38,970 · $0.2165 |
| [React Query public API surface](../../questions/github/Q27.md) | 10 · 5 · 26,736 · $0.1637 | 10 · 7 · 25,518 · $0.1651 | 10 · 5 · 23,521 · $0.1554 | 10 · 5 · 46,852 · $0.2596 |
| [Hermes agent memory management](../../questions/github/Q28.md) | 9 · 8 · 64,594 · $0.3426 | 9 · 10 · 76,401 · $0.4122 | 10 · 10 · 77,198 · $0.4074 | 9 · 11 · 104,491 · $0.5754 |
| [MCP HTTP transport authorization flow](../../questions/github/Q29.md) | 10 · 5 · 38,819 · $0.1951 | 10 · 5 · 30,000 · $0.1609 | 10 · 4 · 30,149 · $0.1532 | 10 · 8 · 57,517 · $0.3244 |
| [Chromium inter-process communication](../../questions/github/Q30.md) | 9 · 7 · 42,489 · $0.2286 | 10 · 7 · 51,883 · $0.2794 | 10 · 7 · 40,560 · $0.2137 | 9 · 8 · 68,529 · $0.3773 |
| **All 30** | **9.67 · 142 · 636,335 · $3.53** | 9.67 · 161 · 674,436 · $3.96 | 9.68 · 173 · 668,177 · $3.73 | 9.55 · 188 · 1,072,568 · $6.11 |

Wall time, tool calls, failures, cache re-reads and the paired ratios: [COMPARISON.md, section 2](../rounds/20.4.0-2026-12-10/COMPARISON.md#2-github-research-30-questions).
