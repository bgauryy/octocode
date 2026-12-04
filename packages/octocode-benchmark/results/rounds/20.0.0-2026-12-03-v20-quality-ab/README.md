# Instruction A/B: list the question's parts, think after each reply

Two v20 builds that differ only in two instruction steps answered the 34 GitHub questions three times each. The
candidate did not help: it missed more key facts and thought no more often, so the instructions keep the base steps.

## What was tested

| | Base (build `beb91289`) | Candidate (build `e380b483`) |
|---|---|---|
| Step 1 | Frame: what you know, what evidence decides the question, a likely answer and its strongest rival, which route fits. | Frame: **list the parts the question asks (each hop, side, absence)**, what evidence decides **each**, a likely answer and its strongest rival, which route fits. |
| Step 6 | After each reply: confirm or kill the leading answer; test the rival; stop when more evidence would not change it. | After each reply, **think**: confirm or kill the leading answer; test the rival; **read what a part still lacks**; stop when more evidence would not change it. |

**Why.** In the [second v20 vs `gh` run](../20.0.0-2026-12-02-v20-gh-2/README.md) and the
[second v19 vs v20 run](../20.0.0-2026-12-02-v19-v20-shared-tools-2/README.md), v20 missed 40 key facts that the other
agent got. By whether the fact's code tokens appear in v20's tool replies: 24 were never read (a hop in a call chain,
one side of a contrast, the span that proves an absence), 10 were stated but graded partial or unsupported, 3 were
read and left out, and 3 had no token to check. v19's agent also thought after 36% of its successful replies, v20's
after 20%. Published practice pointed at both changes:

- Plan-and-Solve ([arXiv 2305.04091](https://arxiv.org/abs/2305.04091)): "To address the missing-step errors, we propose
  Plan-and-Solve (PS) Prompting. It consists of two components: first, devising a plan to divide the entire task into
  smaller subtasks, and then carrying out the subtasks according to the plan."
- Anthropic's research system ([2025](https://www.anthropic.com/research/multi-agent-research-system)): "Subagents also
  plan, then use interleaved thinking after tool results to evaluate quality, identify gaps, and refine their next
  query."
- Anthropic's [prompting guide](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices):
  "The triggering behavior for adaptive thinking is promptable".

## Result

| All 34 questions, 3 passes | Base | Candidate |
|---|---:|---:|
| Answer quality, mean (0–10) | **8.73** | 8.53 |
| Against the other: won / tied / lost / unresolved | **5** / 91 / 2 / 4 | 2 / 91 / 5 / 4 |
| Facts on the 30 GitHub questions: right / missing / wrong / unsupported | **716 / 117 / 3 / 10** | 687 / 130 / 12 / 17 |
| Replies followed by thinking | 80 of 425 (19%) | 72 of 388 (19%) |
| Thinking tokens | 5,628 | 5,290 |
| Failed tool calls | **7 of 425 (2%)** | 13 of 388 (3%) |
| Time per question, median | 17.0 s | **15.6 s** |
| Model cost, 102 answers | $4.72 | **$4.37** (per question 0.96×, 0.91–1.02) |

- **Thinking did not rise.** The word "think" in step 6 changed nothing the session recorded.
- **More facts were missed, not fewer:** 29 more facts not graded right over the 30 GitHub questions and 3 passes
  (bootstrap 95% interval −1 to +66), most on three questions (Q22 +10, Q26 +10, Q30 +9); the candidate had more on
  12 questions and fewer on 8. The gap is not significant, but nothing moved the other way.
- **Cost:** 4% lower per question, within the interval.

## Setup

| | |
|---|---|
| Builds | packed release builds of `20.0.0+3de4132e`: base native SHA-256 `beb91289…c998`, candidate `e380b483…1dc4`; both installed outside the repository |
| Runner / judge | `claude-sonnet-5-5` / `claude-opus-5-5`, blind, both answers in one prompt, answer keys, reverse-order regrade when scores differ by 2 or more |
| Sessions | 204 runs plus 2 warm-ups, 6 at a time, the two builds interleaved question by question |
| Manifest | [`harness/rounds/20.0.0-2026-12-03-v20-quality-ab.json`](../../../harness/rounds/20.0.0-2026-12-03-v20-quality-ab.json) |

## Limits

- Facts come from each question's first grading, as in the harness's tables.
- The token check that sorted the 40 missed facts is a heuristic: a code token in a reply does not prove the agent
  read the span that proves the fact.
- Thinking text is redacted in the transcripts; only its presence and token count are measured.
- One runner model. Hosts that think by default may respond to the wording differently.
