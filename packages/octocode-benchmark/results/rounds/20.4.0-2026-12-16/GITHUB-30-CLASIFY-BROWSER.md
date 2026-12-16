# 30 GitHub questions with `clasify` and the browser tools offered

Later on 2026-12-16, the fixed v20 build answered the same [30 GitHub questions](../../../questions/github/README.md) with two
more toolsets listed: `clasify` (a classification key was configured) and the `octocode-browser-tools` MCP server. The
`gh` answers and the fixed v20 answers without them are reused from the [`gh`/v19/v20 round](GITHUB-30.md) and the
[fixed-v20 round](GITHUB-30-FIXED.md). A second arm ran 10 of the questions with a prompt that said when to use each tool.

- **Neither tool was used.** In 40 sessions there were 0 `clasify` calls and 0 browser calls. Ten of those sessions were told
  when to use them. Answers that mention the tools say exact searches and direct reads were enough. The
  [2026-12-10 clasify round](../20.4.0-2026-12-10/COMPARISON.md#7-clasify-on-the-same-github-questions) had the same result: 0 calls when offered, 1 in 34 when instructed.
- **Quality is unchanged.** Offered: 9.67 against 9.70 for the fixed v20 without them, −0.03 (95% interval −0.22 to +0.17;
  better on 4, worse on 6, tie on 20). Instructed, on its 10 questions: 9.50 against 9.50.
- **Listing them costs 24% more.** The fixed prompt part grew from 10,888 to 20,618 tokens, and every model call reads it
  again: $2.93 against $2.36 for the 30 questions. Tool calls fell from 170 to 149, and the first answer came 1 s sooner on
  average. Both are within run-to-run noise.
- **Clasify would not have saved reading here either.** The 11 tool results in the fixed-v20 answers that pass the scout
  break-even (a file read over 8k characters, a pull request page with 15 or more hunks) hold 33% of the characters the
  agents read. They split into 15 sources. On those, clasify and the reads of the parts it answered yes cost 3.1× the
  characters the agent read, and kept 89% of the lines the answers cited ([Scout measurement](#scout-measurement)).

## Setup

| | |
|---|---|
| Host | Claude Code `2.1.341`, `claude-sonnet-5-5`, `--effort high`, one isolated session per question |
| v20 + clasify + browser | release build of the working tree on 2026-12-16 (version string `20.4.0+02fdadc6`, SHA-256 `85abf710…0a2a40`), the same GitHub tools as the fixed round plus `clasify`; `octocode-browser-tools` `0.2.2` built from the working tree, 15 tools, headless by default |
| Prompt | offered: "Answer using only your Octocode and browser tools." Instructed (Q5, Q9, Q13, Q15, Q17, Q22, Q25, Q28, Q29, Q30, chosen by their text before any run): the same, plus one sentence each on when to use `clasify` and the browser |
| Reused | `gh` answers from the [morning round](GITHUB-30.md); fixed-v20 answers from the [fixed-v20 round](GITHUB-30-FIXED.md) |
| Order | Q1–Q30 one at a time, the instructed run right after its question's offered run, a 60 s pause after each session |
| Judge | `claude-opus-5-5`, `--effort medium`, read-only `gh`; three answers per question (four on the instructed 10), labeled by a per-question seed; two judges on every question, the second with the order reversed; the score is their mean |
| Blinding and exclusion | as in the [fixed-v20 round](GITHUB-30-FIXED.md#setup); no session needed a second attempt, and no tool reply hit a rate limit |

## Result

| 30 GitHub questions | `gh` | v20 fixed | v20 + clasify + browser |
|---|---:|---:|---:|
| Quality (0–10), mean of two judges | 9.68 | **9.70** | 9.67 |
| Depth (0–5) | 4.65 | **4.78** | 4.73 |
| Questions with a false statement | 1 | 2 | 1 |
| Cost | **$1.90** | $2.36 | $2.93 |
| Tool calls | 192 | 170 | **149** |
| Fixed prompt part (tokens) | **4,361** | 10,888 | 20,618 |
| `clasify` / browser calls | — | — | 0 / 0 |

| The instructed 10 | `gh` | v20 fixed | offered | instructed |
|---|---:|---:|---:|---:|
| Quality (0–10) | 9.50 | 9.50 | 9.50 | 9.50 |
| Cost | $0.84 | $0.90 | $1.11 | $1.17 |
| `clasify` / browser calls | — | — | 0 / 0 | 0 / 0 |

The judges agreed exactly on 75 of 100 scores (mean gap 0.25; none 2 or more apart). No question moved by 2 points or more
between the arms with the tools and the fixed v20 without them, except Q30 within the instructed set (instructed 10, offered 8).

## Scout measurement

A separate agent ran `clasify` on the reads behind those 11 results (15 sources: one per query that read more than about 4k
characters), with one question taken from each benchmark question. It then opened every part answered yes at 0.7, as an
agent would. Recall is the share of the answer's citations into that source that fall in a part judged yes.

| Reads | Sources | Characters read | Characters with the scout | Ratio | Provider requests | Recall |
|---|---:|---:|---:|---:|---:|---|
| All | 15 | 137,608 | 428,347 | 3.11× | 49 | 175/196 = 89% |
| The agent read ranges or a whole doc (the scout judged the same scope) | 9 | 78,534 | 85,407 | 1.09× | 9 | 116/121 = 96% |
| The agent used `matchString` (the scout had to take the whole file) | 6 | 59,074 | 342,940 | 5.81× | 40 | 59/75 = 79% |

- **It paid on 2 sources** (0.62× and 0.81×). In both, a mixed block was read whole and the question was narrower than the
  block.
- **It broke even where the agent's read was already the deciding text.** Every part came back yes, so nothing was saved.
- **It lost on every `matchString` read.** A GitHub file source does not take `matchString`, so the scout judged and opened the
  whole file. One 14,515-character read became 21 requests.

The measurement found five defects, recorded and being fixed: request planning about 4× above the tokens billed (so
`maxRequests: 1` refuses most code files); no `matchString` in a file source; no `next.read` for the hunks of a
`ghGetHistoryItem` source; `ranges` as a JSON string served by `ghGetFileContent` but refused as a source; and no plan in the
preview of a GitHub source (documented).

## Where the two tools can help

- **`clasify`** pays when triage replaces reading: at least 20 hits to keep by meaning, a pull request with many hunks, or a
  page or log nobody has read. It does not pay on these questions. Their answers sit in a few exact lines that a search or a
  range read already finds.
- **The browser** reads rendered and live pages: an app under development, JavaScript-only docs, a console or network capture.
  For code research on GitHub, the same text is in the repository, so the GitHub tools read it directly.
- **Listing a toolset has a price even when it is unused:** about 9,700 prompt tokens here, read on every model call. Offer
  these tools for the tasks that need them rather than in every research session.

## Limits

- One pass per question. The 10 instructed questions were chosen by their text; scores on 10 questions are directional.
- The tools were listed in the prompt prefix, not deferred. A host that loads tool definitions on demand pays less of the 24%.
- The scout measurement used one question per source, written by the measuring agent from the benchmark question.
