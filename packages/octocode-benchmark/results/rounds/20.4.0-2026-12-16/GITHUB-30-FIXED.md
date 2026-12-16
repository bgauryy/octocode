# 30 GitHub questions: the fixed v20 build against the pinned one, `gh` and v19

Later on 2026-12-16, a v20 build of the fixed tree answered the same [30 GitHub questions](../../../questions/github/README.md).
Only v20 changed, so this round reuses the `gh`, v19 and pinned v20 (`02fdadc6`) answers from the
[morning round](GITHUB-30.md). A new judging method then graded all four sets of answers side by side.

- **No arm is ahead on quality.** The fixed v20 scored 9.63 against 9.43 for the pinned v20: +0.20, with a 95% interval of
  −0.17 to +0.60 (better on 9 questions, worse on 4). Against `gh` the gap is −0.08 (−0.38 to +0.18), and against v19 +0.17
  (−0.18 to +0.48).
- **The two widest gains trace to the fixes.**
  - Q28 rose from 5.5 to 9.5. The pinned build stopped after a "coverage complete" reply and missed `MemoryStore`. The fixed
    build's empty code search says that absence is unproven (O3).
  - Q20 rose from 8 to 10. The pinned build's line numbers did not match the commit it cited. MCP file reads now carry line
    numbers (O1).
- **One loss is the agent's own.** On Q24 (from 9.5 to 7), the answer's first line says "four call sites", and further down
  the same answer it counts three. The tool replies were right.
- **The fixed build cites more, and more of it checks out.** It made 315 explicit `path:line` citations, against 196 for the
  pinned build. 95% of them name a file that exists at the stated commit, against 89%, and 79% of the quoted code appears at
  the cited lines, against 68% (see [Citations](#citations)).
- **Cost is unchanged:** $2.36 against $2.26, with 143 model calls against 146 and the same fixed prompt part (10,888 tokens).

## Setup

| | |
|---|---|
| Host | Claude Code `2.1.341`, `claude-sonnet-5-5`, `--effort high`, one isolated session per question |
| Fixed v20 | release build of the working tree on 2026-12-16 (version string `20.4.0+02fdadc6`, SHA-256 `ab61f447…f5652fe`); its source is commit `8ec05ef83` plus the uncommitted fixes O1–O4, recorded with the round |
| Reused | `gh`, v19 and pinned v20 (`20.4.0+02fdadc6`, SHA-256 `ff736856…c8d90`) answers from the [morning round](GITHUB-30.md) |
| Order | the fixed build answered Q1–Q30 alone, one at a time, with a 60 s pause after each question |
| Judge | `claude-opus-5-5`, `--effort medium`, read-only `gh`; four answers labeled W/X/Y/Z by a per-question seed; **two judges on every question**, the second with the order reversed; the score is their mean |
| Graded answer | the first answer over 200 characters in each run, not the last |
| Blinding | tool and command names are replaced by the same marker in every arm, and narration lines that name a tool are dropped |
| Exclusion | one rule for every run: a run without an answer is asked again once, and every attempt is kept (no run needed it in this round) |

## Result

| 30 GitHub questions | `gh` | v19 | v20 pinned | **v20 fixed** |
|---|---:|---:|---:|---:|
| Quality (0–10), mean of two judges | **9.72** | 9.47 | 9.43 | 9.63 |
| Depth (0–5) | 4.68 | 4.22 | 4.55 | **4.70** |
| Questions where a judge found a false statement | 1 (Q28) | 3 (Q5, Q10, Q26) | 0 | 2 (Q5, Q24) |
| Cost | **$1.90** | $3.27 | $2.26 | $2.36 |
| Model calls | 164 | 146 | 146 | **143** |
| Tool calls | 192 | **167** | 168 | 170 |
| Seconds to the first answer, mean (median) | 32.0 (27.9) | 33.5 (31.0) | 27.7 (23.9) | **26.3** (25.0) |
| Thinking tokens | 5,666 | 25,381 | 6,094 | **5,252** |
| Fixed prompt part, most common first-call cache read (tokens) | **4,361** | 17,583 | 10,887 | 10,888 |

- Depth: the fixed v20 is +0.15 ahead of the pinned v20 (−0.08 to +0.38), +0.02 ahead of `gh` (−0.22 to +0.25) and +0.48
  ahead of v19 (**+0.22 to +0.75**).
- The two judges gave the same score in 89 of 120 cases. Two scores were 2 or more points apart, and the mean gap was 0.28.

### Gaps of 2 points or more

| Q | Fixed v20 | Other arm | Cause |
|---|---:|---:|---|
| Q28 | 9.5 | pinned v20 5.5 | The pinned build stopped after an empty code search reported coverage complete. The fixed build says absence is unproven and points to a tree listing (O3) |
| Q20 | 10 | pinned v20 8 | The pinned build's MCP reads had no line numbers, and its citations missed by a few lines. The fixed build's reads are numbered (O1) |
| Q24 | 7 | pinned v20 9.5, `gh` 10, v19 10 | The answer opens with "four call sites", and further down it counts three. This is an agent error: the search reply listed four files, one with only a comment |
| Q10 | 10 | v19 8 | v19 stated a false fact (as in the morning round) |

## Citations

A script read every citation in the graded answers. For each one, it fetched the file at the commit the answer states, then
checked that the cited lines exist and that the quoted code appears within two lines of them. It used GitHub GET requests
only. The table counts explicit citations (`path:line`, "lines N of path"). Bare "line N" citations are counted too, but
their file is inferred, so they are less reliable.

| Explicit citations | `gh` | v19 | v20 pinned | **v20 fixed** |
|---|---:|---:|---:|---:|
| Citations | 196 | 111 | 196 | **315** |
| File exists at the stated ref | 176 (90%) | 106 (95%) | 174 (89%) | 299 (95%) |
| Cited lines inside the file | 176 of 176 | 106 of 106 | 174 of 174 | 298 of 299 |
| Quoted code found at the cited lines, exact | 88 of 116 (76%) | 51 of 73 (70%) | 89 of 130 (68%) | **172 of 217 (79%)** |

The parser treats a bare `package.json` in a repository with several of them as unresolved. That lowers the "file exists" row
for every arm, `gh` most of all on Q10. A paraphrased quote counts as "not found".

**Blinding check.** A fresh model was given the four answers to each question and asked which one came from the `gh` CLI. It
picked correctly in 8 of 30 questions, against 7.5 by chance (one-sided binomial p = 0.49), so the blinding holds for the
`gh` arm.

## Limits

- **Running conditions differ.** The fixed build ran alone, with a 60 s pause after each question. The pinned build ran right
  after `gh` and v19 on each question, within the same code-search minute. The pinned build got 2 real rate-limit replies,
  and the fixed build got none.
- **This round is one pass at n = 30.** A move of 0.1–0.2 in an arm mean is within judge and run noise.
- **The reused answers were judged again with the new method**, so their scores differ slightly from the morning round
  (`gh` 9.63 → 9.72, v19 9.57 → 9.47, v20 9.47 → 9.43).
