# Method

A benchmark gives an isolated agent one toolset and a question, and reads what it answers. An agent runs the
round and judges it by reading. There is no harness, manifest or scoring script: every step below is a plain
command or a judgement, and you adapt it when the question calls for it.

[TESTING_ENV.md](TESTING_ENV.md) owns isolation. [COMPARISONS.md](COMPARISONS.md) says what to compare with, and
[CHECKS.md](CHECKS.md) how to check one tool.

## The round

| Step | Do |
|---|---|
| 1. Question | Write what the round should settle in one sentence. Pick the [questions](questions/README.md) that can settle it: 30 GitHub questions for a headline, about 10 for a quick look |
| 2. Arms | Usually three: the `gh` CLI, the previous version, this version. Give each the same scope of tools and the settings a user would have |
| 3. Try it | Ask each arm one question that is not in the set. Read the whole transcript: only the arm's tools, real GitHub answers, a complete final answer. A session whose every tool call was denied still exits 0, so the exit code proves nothing |
| 4. Run | One arm at a time: a fresh agent per question, all questions, then a 30-minute gap, then the next arm |
| 5. Read | Judge the answers [blind](#judge), then read the transcripts for [why](#find-out-why) |
| 6. Report | [Record](#record) the result, a bad one too |

## Give an agent a question

One command per question, from an empty folder outside this repository. Any host that can limit an agent's tools
works; this is Claude Code:

```bash
claude -p "<the question>

Answer using only your Octocode tools. Cite the repository, file, line and commit SHA behind each claim.
Your last message is the graded answer: write it out in full." \
  --model claude-sonnet-5-5 --effort high \
  --mcp-config mcp.json --strict-mcp-config --tools "" --allowedTools mcp__octocode \
  --setting-sources "" --disable-slash-commands --no-session-persistence \
  --output-format stream-json --verbose > Q1.jsonl
```

`mcp.json` starts the version under test with a new, empty `HOME`, so every answer comes from the live GitHub API:

```json
{"mcpServers":{"octocode":{"command":"<pinned octocode-mcp>","args":["mcp"],"env":{"HOME":"<new folder>","GITHUB_TOKEN":"…"}}}}
```

For the `gh` arm, replace the MCP flags with `--tools Bash`, allow `gh` and the text filters (`jq`, `grep`, `sed`, …),
deny what writes, and say "read-only `gh` commands" in the instruction.

The last line of the transcript holds the answer, the cost, the tokens and the number of model calls.

**Keep the same for every arm:** the model, the **effort**, the questions and the instruction. Always set the effort.
Left out, the host picks one, and its choice changes: one v20 build answered one question with 3,776 thinking tokens on 10 December
2026 and with 54 two days later.

## Count tokens by class

A total token count misleads: most of it is text read back from the prompt cache, which costs 1/40 of text written to
it. Report four classes and their cost, never the total alone:

```bash
jq -s 'map(select(.type=="result").usage) | {
  new: (map(.input_tokens) | add), written: (map(.cache_creation_input_tokens) | add),
  read: (map(.cache_read_input_tokens) | add), output: (map(.output_tokens) | add)}
  | . + {usd: ((.new*2 + .written*4 + .read*0.10 + .output*10) / 1e6)}' Q*.jsonl
```

Those are the rates the host bills for `claude-sonnet-5-5` per million tokens, with its one-hour cache; `usd` must equal
the sum of `total_cost_usd`, or the rates are out of date.

| Class | What it holds | What lowers it |
|---|---|---|
| Written | Each tool reply once, and the fixed part once an hour | Smaller replies |
| Read | Everything sent before, again on each model call | Fewer calls |
| Output | Calls, thinking and the answer | Fewer calls, shorter input fields |

**The fixed part** (server instructions and tool schemas) is written once an hour and then only read. To size it, ask
"Reply with the word ok." with the server and without it, and subtract the input. Questions run back to back share one
write; an agent asked once an hour pays it every time, so state which of the two a cost describes.

## Judge

Give a fresh agent the [judge brief](briefs/judge.md), one question and the answers as X, Y and Z in random order, with
tool names removed. It establishes the facts from the source first, then grades each answer.

- Correctness decides. Cost matters only between answers of equal quality.
- One point is noise. Ask a second judge, with the order changed, when a gap of two or more would decide something.
- When a verdict looks wrong, open the source and settle it. Say when you did.

## Find out why

Numbers say where to look; the transcript says why. For every question one arm lost or paid much more for, read what
it called, what came back and what it did next. Sort each cause: a wrong or bulky reply, a refused call, a missing
lead, or the agent's own choice. The first three are defects to fix, with a test that failed first.

## Compare

Pair the arms question by question: who was right, then cost, model calls, failed calls and time. State the totals and
how many questions each side was ahead on. Add a ratio or an interval only when it helps the reader decide.

- One pass shows a direction. Run again before claiming an exact size.
- Arms that ran hours apart met the same GitHub but maybe not the same model service. Compare thinking tokens across
  the arms: a large shift means the host changed, not the tool.
- Costs from different days, models or efforts are different measurements. Never pool them.

## Stay honest

These hold in every round; everything else is your judgement.

- Never repeat a valid answer because it scored badly. Repeat one that failed for a reason outside the tool (a crash,
  a network error, no final answer), and say so.
- Publish a result that is worse than the last one, with its cause.
- Name what was not checked. An unknown number stays unknown.
- Never write to a repository or to GitHub, and never put a token in a report.

## Record

Write `results/rounds/<version>-<YYYY-MM-DD>/COMPARISON.md`: the answer first, then one table per question, the causes,
the setup (versions, the binary's SHA-256, host, models, effort, date) and the limits. Add a line to the
[version timeline](results/README.md#version-timeline), and a [scorecard](briefs/SCORECARD.md) when the round decides a release.
Transcripts stay local in `campaigns/<version>-<YYYY-MM-DD>/` (gitignored).
