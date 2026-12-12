# 30 GitHub questions: v20 before and after its fixes, v19 and the `gh` CLI

On 2026-12-12 each arm answered the same [30 GitHub questions](../../../questions/github/README.md) once, at
`--effort high`. The evening round repeated v20 alone, on the build with that day's fixes.

- **The fixes did not cost anything.** v20 scored 9.70 after them against 9.63 before, at the same cost. The gap is inside the noise.
- **No false statements after them.** Before, v20 made two (Q15, Q28).
- **`gh` is still cheaper:** $1.91 against $2.18. v19 cost $3.30.
- **87% of v20's tokens are read back from the prompt cache, and they are 11% of its bill.** Compare cost, not total tokens.

## Result

| 30 GitHub questions, one pass | `gh` | v19 | v20 before | **v20 after** |
|---|---:|---:|---:|---:|
| Quality, morning judge, three answers side by side | **9.73** | 9.60 | 9.60 | |
| Quality, evening judge, v20 before and after side by side | | | 9.63 | **9.70** |
| Depth (0–5), evening judge | | | 4.63 | **4.83** |
| Questions with a false statement | 2 | **0** | 2 | **0** |
| Cost | **$1.91** | $3.30 | $2.22 | $2.18 |
| Tool calls (failed) | 204 | 169 | 152 (2) | **138 (2)** |
| Model calls | 155 | 149 | **131** | 132 |
| Seconds per question | 28 | 33 | 27 | **25** |

After against before: +0.07 points, 95% interval −0.20 to +0.30; better on 7 questions, worse on 4, equal on 19. Scores of
the two judges do not mix: each compared a different set of answers.

## Tokens and what they cost

Claude Code billed `claude-sonnet-5-5` per million tokens: $2 new input, $4 written to the cache (kept one hour), $0.10
read from it, $10 output. These rates reproduce the host's own totals exactly.

| | `gh` | v19 | v20 before | **v20 after** |
|---|---:|---:|---:|---:|
| Total tokens | 1,511,890 | 4,134,299 | 2,604,427 | 2,731,425 |
| Read from the cache | 1,195,521 · $0.12 | 3,570,051 · $0.36 | 2,234,159 · $0.22 | 2,366,058 · $0.24 |
| Written to the cache | 228,897 · $0.92 | 449,919 · $1.80 | 284,203 · $1.14 | 284,355 · $1.14 |
| Output | 87,162 · $0.87 | 114,031 · $1.14 | 85,803 · $0.86 | **80,748 · $0.81** |
| Not read from the cache, per question | **10,545** | 18,808 | 12,342 | 12,178 |

**Instructions and schemas are cached once.** v20's fixed part, with the host's own text, is 13,025 tokens. Writing it
cost $0.05 for the whole round; reading it back on 131 later calls cost $0.17. Together that is 10% of the bill (`gh`:
4,411 tokens, 4%). Asked one at a time, more than an hour apart, the same questions would cost about $3.71, because each
one writes the fixed part again.

**Tool replies are the largest cost:** 41% of v20's bill, and `ghGetFileContent` alone is 29% (73 calls, about 2,070 tokens
each). Only 6% of the file lines were read twice in one session, so the next saving is in smaller reads, not in fewer
repeats.

## Per question

Score, cost and tool calls of v20. Questions whose score changed are in bold.

| Question | Before | After |
|---|---:|---:|
| Q1 Next.js route-regex result | 10 · $0.089 · 3 | 10 · $0.034 · 2 |
| **Q2 Repository discovery and bounded absence** | 10 · $0.050 · 6 | 9 · $0.042 · 5 |
| Q3 Flask route history | 9 · $0.039 · 3 | 9 · $0.048 · 4 |
| **Q4 Axios redirects across repositories** | 10 · $0.083 · 6 | 8 · $0.077 · 7 |
| **Q5 Vue hydration diff review** | 8 · $0.148 · 8 | 9 · $0.141 · 7 |
| **Q6 Express router trace** | 9 · $0.054 · 8 | 10 · $0.058 · 5 |
| Q7 Zustand's Next.js contract | 9 · $0.042 · 3 | 9 · $0.035 · 1 |
| Q8 VS Code keybinding dispatch | 10 · $0.054 · 5 | 10 · $0.030 · 2 |
| Q9 Fastify lifecycle contract | 10 · $0.031 · 2 | 10 · $0.034 · 2 |
| Q10 Axios Node entry chain | 10 · $0.046 · 5 | 10 · $0.055 · 6 |
| Q11 Esbuild service boundary | 10 · $0.075 · 4 | 10 · $0.094 · 11 |
| **Q12 Stream and EventEmitter wiring** | 9 · $0.044 · 3 | 10 · $0.044 · 2 |
| Q13 Redis security issue and fix | 10 · $0.073 · 4 | 10 · $0.066 · 4 |
| Q14 Vitest's dependency on Vite | 10 · $0.027 · 2 | 10 · $0.025 · 1 |
| **Q15 Hono JSX array component PR** | 9 · $0.053 · 3 | 10 · $0.048 · 3 |
| Q16 ESLint parser dependency chain | 10 · $0.036 · 5 | 10 · $0.032 · 3 |
| Q17 Next.js fetch memoization | 10 · $0.070 · 3 | 10 · $0.066 · 3 |
| Q18 Vite dependency sections | 10 · $0.044 · 3 | 10 · $0.039 · 2 |
| Q19 Node child-process paths | 10 · $0.089 · 6 | 10 · $0.108 · 4 |
| Q20 Actions toolkit exec output | 10 · $0.064 · 4 | 10 · $0.078 · 6 |
| Q21 LangChain createAgent flow | 10 · $0.215 · 14 | 10 · $0.179 · 10 |
| Q22 Axios release-range compare | 10 · $0.043 · 2 | 10 · $0.063 · 2 |
| Q23 Linux `write()` to VFS | 10 · $0.081 · 8 | 10 · $0.094 · 8 |
| **Q24 Axios `buildFullPath` callers** | 10 · $0.059 · 3 | 9 · $0.057 · 3 |
| Q25 Axios PR patch and review thread | 10 · $0.077 · 5 | 10 · $0.063 · 3 |
| **Q26 Zustand documentation surface** | 9 · $0.072 · 8 | 10 · $0.089 · 10 |
| **Q27 React Query public API** | 9 · $0.067 · 4 | 10 · $0.063 · 4 |
| **Q28 Hermes agent memory** | 8 · $0.159 · 8 | 9 · $0.221 · 10 |
| Q29 MCP HTTP authorization flow | 10 · $0.105 · 8 | 10 · $0.099 · 4 |
| **Q30 Chromium inter-process communication** | 10 · $0.129 · 6 | 9 · $0.100 · 4 |

- **Q4 is the one loss of two points,** and a second judge with the order reversed agreed. The agent read lines 409–430 of
  a function whose span the reply gave as 409–519, so its answer missed the end.
- **Two failed calls:** Q5 sent a `cursor` together with another query; Q10 asked for a build folder that is not in the
  repository.

## Setup and limits

| | |
|---|---|
| v20 after | `20.4.0+3e9f0c01` with uncommitted changes, release build, `github` preset |
| v19, `gh` | `octocode-mcp@19.1.0`; `gh` 2.96.0. Not run again in the evening |
| Runner | Claude Code `2.1.341`, `claude-sonnet-5-5`, `--effort high`; a fresh agent per question, live GitHub |
| Judge | `claude-opus-5-5`, `--effort medium`, blind, tool names removed |
| Order | Morning: `gh`, v19, v20, at least 30 minutes apart. Evening: v20 alone |

- Tool descriptions and schemas changed again later that day; this round measured the build named above.
- One pass: a difference of a few cents or a tenth of a point is noise.
- `gh` and v19 were judged with the old v20 answers, never with the new ones.
- In the morning round, gaps of two points or more on Q15, Q26 and Q30 were not judged a second time.
- Runner and judge come from one model family.
