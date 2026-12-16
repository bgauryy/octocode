# 30 GitHub questions: v20 (`20.4.0+02fdadc6`), v19 and the `gh` CLI

On 2026-12-16 each arm answered the same [30 GitHub questions](../../../questions/github/README.md) once, at
`--effort high`. One blind judge compared the three answers to each question side by side; a second judge, with the order
reversed, graded the six questions where the scores were 2 or more points apart.

- **No arm is ahead on quality.** v20 9.47, `gh` 9.63, v19 9.57: every difference's 95% interval includes zero. Without
  Q28 alone, v20's gap to `gh` falls from −0.17 to −0.07.
- **v20 answered in more depth than v19:** 4.73 against 4.40 (+0.33, 95% interval +0.07 to +0.60). The judge's order of
  the answers was not randomized, so part of this may be position.
- **Of v20's three losses, one traces to an Octocode reply (Q20) and one likely does (Q28)**; both replies are fixed (see
  [What the round found](#what-the-round-found)). Q4 was the agent's own choice.
- **`gh` is still the cheapest:** $1.88 against $2.26 for v20 and $3.27 for v19.

## Setup

| | |
|---|---|
| Host | Claude Code `2.1.341`, `claude-sonnet-5-5`, `--effort high`, one isolated session per question and arm |
| v20 | local build `20.4.0+02fdadc6`, pinned for the round (SHA-256 `ff736856…c8d90`), default tool set |
| v19 | `octocode-mcp@19.1.0` |
| `gh` | `gh` CLI through Bash |
| Judge | `claude-opus-5-5`, `--effort medium`, answers labeled X/Y/Z by a per-question seed; second judge in reversed order where the first judge's gap was ≥ 2 |
| Order | one runner at a time, arms interleaved per question (`gh` → v19 → v20), to stay inside GitHub's code-search quota (10 a minute) |
| Reuse | `gh` and v19 answers to Q29 and Q30 come from [`2026-12-12`](../20.4.0-2026-12-12/GITHUB-30.md): only v20 changed between the two days |

## Result

| 30 GitHub questions, one pass | `gh` | v19 | **v20** |
|---|---:|---:|---:|
| Quality (0–10) | **9.63** | 9.57 | 9.47 |
| Depth (0–5) | **4.73** | 4.40 | **4.73** |
| Questions with a false statement | 1 (Q28) | 2 (Q10, Q26) | 1 (Q20) |
| Cost | **$1.88** | $3.27 | $2.26 |
| Model calls | 164 | **146** | **146** |
| Tool calls (errors) | 192 (17) | **167** (3) | 168 (5) |
| Seconds per question, to the first answer | 32 | 33 | **28** |
| Fixed prompt part, most common (tokens) | **4,361** | 17,583 | 10,887 |

v20 − `gh`: −0.17, 95% interval −0.53 to +0.23 (better on 3, worse on 7, equal on 20). v20 − v19: −0.10, −0.43 to +0.20
(6 better, 6 worse, 18 equal). Cost, model calls and thinking tokens match the host's own totals exactly; the host
billed `claude-sonnet-5-5` at $2 new input, $4 cache write (one hour), $0.10 cache read and $10 output per million
tokens.

`gh`'s 17 tool errors include 14 permission denials for commands outside its allowed set; none changed an answer.

## Gaps of 2 points or more

| Question | v20 | Other | Second judge | Cause |
|---|---:|---:|---|---|
| Q4 Axios redirects across repositories | 8 | `gh` 10 | v20 10 | Agent's choice: v20 cut the offered read of 421-519 to 421-445, then answered |
| Q20 | 8 | `gh` 10, v19 10 | same | MCP read replies carried no line numbers, so the answer cited a wrong line (O1) |
| Q26 zustand middleware | **10** | `gh` 7 | — | `gh` answered from the successor repository |
| Q28 hermes-agent context compressor | 6 | `gh` 9, v19 9 | same | v20 stopped after two empty code searches that replied "coverage complete" with no next step (O3); v19's empty search said absence was unproven and offered a tree listing. The per-call review rates the stop an agent choice; the reply likely contributed |
| Q30 | **10** | `gh` 8 | — | not analyzed |

## Against `2026-12-12`

| v20 | `2026-12-12` after fixes | **`2026-12-16`** | Change |
|---|---:|---:|---|
| Cost | $2.18 | $2.26 | +3.3%, inside the noise |
| Model calls | 132 | 146 | +10.6%, at the edge |
| Tool calls | 138 | 168 | **+22%** (95% interval +0.1 to +1.9 a question) |
| Thinking tokens | 4,592 | 6,094 | +33%, about $0.015 in all |
| Fixed prompt part (tokens) | 13,025 | 10,887 | −16%: the per-tool `Example:` lines were removed between the builds |

The served tool list shrank between the two builds: tool listing −21%, schema text −31%. The extra tool calls followed
that change, together with new refusals (`sections: ["stats"]` on a commit or compare, three times) that the agents then
had to recover from.

## What the round found

The replies seen in Q4, Q15, Q20 and Q28 were filed as defects and fixed on 2026-12-16, each with a test that failed first and
an independent retest:

- **O1**: over MCP, file reads returned `source{startLine,text}` without line numbers, while the CLI numbered every line. 5
  of v20's 30 answers read such spans; Q15 cites line 301 for line 300. Reads now return the CLI's numbered `content` on
  both surfaces.
- **O3**: an empty repository code search now says `coverage: partial` ("GitHub's code index returned no file; absence
  unproven") and offers a `ghStructure` listing built from the call.
- **O4** (seen in Q4, not decisive): a GitHub read that starts or sits inside a block now names the block's unread lines with one call that reads
  exactly those lines. Reads that reach a block's last line still say nothing (open).
- **O2**: `ghGetHistoryItem` offered `sections: ["stats"]` for every operation but refused it for commit and compare. The
  native side now serves it; the schema change is in core (open).

## Limits of this round

- **One pass, one judge on 24 questions.** The second judge saw only the six widest gaps, which biases its agreement.
- **Fixed arm order.** `gh` always ran first and v20 last, minutes apart, against live repositories.
- **`gh` Q8 was graded on its recap.** Its first command hung on a background search; the host started a second turn,
  and the judge graded the 971-character summary instead of the 1,746-character answer. Measured to the first answer,
  `gh` takes 32 s a question, not the 28 s the last result reports.
- **The exclusion rule was uneven.** v19 Q3 was dropped for a `429` inside a commit SHA; the dropped runs were complete.
  With them, v20 costs $2.38. Four interrupted attempts left no record.
- **The answer cleaner leaked the arm.** "a lookup" appears in 15 of 30 `gh` answers.
- **GitHub limits:** v20 waited for quota on Q11 (8 s) and Q28 (33 s).

These become method changes before the next round: grade the first answer, one exclusion rule, a seeded arm order,
citation accuracy checked by script at each cited commit, two judges on every question, and each binary's source commit
recorded.
