# Testing environment

How to isolate an agent before a check or a benchmark round. An agent that sees your project instructions, memory or
an earlier answer measures those, not the tool. How to run and judge a round is in [METHOD.md](METHOD.md).

**One rule: give the agent the tools of its arm, a fresh context, a fixed build and the question. Nothing else.**

## Who does what

| Job | Fresh per | Tools | Sees |
|---|---|---|---|
| Runner: answers | question and arm | its arm's tools only | the question and one line of instruction |
| [Judge](briefs/judge.md): grades | question | read-only `gh` or shell on the source | the question and the answers without names |
| Checker: reviews a tool | tool or group | the tool, and the expert's tool beside it | the tool's [questions](questions/tools/README.md) |
| [Independent rater](briefs/independent-raters.md) | group of tools | those tools and read-only ground truth | its brief |
| You, who run the round | round | everything | never answer a question yourself |

## Tools per arm

Limit tools with the host's allowlist, not with a request to avoid them.

| Arm | Allowed |
|---|---|
| Octocode, MCP | its MCP tools; no shell, file, web or other MCP tool |
| Octocode, CLI | one shell tool limited to `octocode-mcp …` |
| `gh` | `gh` and text filters (`jq`, `base64`, `head`, `tail`, `sed`, `grep`, `wc`, `sort`, `uniq`, `cut`, `tr`); deny every form that writes (`-X POST`, `PUT`, `PATCH`, `DELETE`, `pr create`, `issue create`, …) |
| Local shell | read-only `rg`, `grep`, `find`, `ls`, `cat`, `sed -n`, `git` reads, `ast-grep` |

When two versions of Octocode are compared, give both the same scope. On GitHub questions, turn local tools off in a
version that serves them by default: their definitions would cost it tokens and bring nothing.

## A clean session

| Concern | Do |
|---|---|
| Folder | start in an empty folder **outside** this repository: inside it, the host offers this project's instructions and memory |
| Environment | start from an empty environment (`env -i` with `HOME`, `USER`, `PATH`), so no `OCTOCODE_*`, `GH_*` or host setting leaks in |
| Octocode home | a new, empty `HOME` in the server's `env` for each session: no cache or saved plan, so each answer comes from the live API |
| Processes | its own `TMPDIR` per session. v20 leaves an idle `octocode-mcp serve` behind: stop it by PID when the session ends (its command line shows the copied binary's path) |
| Build | copy the binary aside before the round and note its version and SHA-256. A rebuild during a round must not replace it. Time release builds only |
| Token | one GitHub token for all arms, in the environment. Delete any config file that holds it when the session ends |
| Rate limit | check `gh api rate_limit` before each arm; a run that met the limit does not count |
| Clones (local questions) | pinned per [local/README.md](local/README.md), clean, and never written to |

The first event of a Claude Code transcript lists the tools, servers, skills and folder the session got. Read it once per
arm: it is the proof of isolation.

## Check startup and discovery separately

Before comparing token counts, run the same no-tool prompt in each setup, for example
`Do not call any tools. Reply with the word OK.` Record input, cached input and output. Check the working
directory and inherited instructions if the input size changes unexpectedly. A new folder under a checkout
can inherit project context even when empty. Exclude these probes from the scored set.

To isolate discovery, repeat one small read with and without the tool name. Compare the actual arguments
and reply before attributing a difference to the host. Treat a routing hint or a loaded research skill as a
separate experiment and include its tokens. Keep the ordinary server arm unchanged. For hosts whose input
counter includes cached tokens, subtract cached input once and report output separately.

For a paired test of native routing, freeze one binary and use its `schema --view routing` output with
the same preset and environment as MCP. Start each question in a fresh directory outside the checkout.
Only the routed directory gets that line as project instructions, for example in a temporary `AGENTS.md`
if the host reads it. Keep the user question identical. Alternate which arm goes first and run one
session at a time. Record any extra host instructions and check against a one-lookup control before
interpreting the result. A change to MCP startup instructions is a separate experiment.

## When something looks wrong

| You see | Likely cause |
|---|---|
| A tool that is not in the arm | host tools not limited; the run does not count |
| An answer that quotes a rubric or another arm | leaked context; the run does not count |
| A server that answers unlike its schema | an older MCP server still running |
| `unauthorized`, or no GitHub results | no token in the new home |
| One arm thinks far more or less than the others | a different effort, or the host changed |

Afterwards, stop what you started by PID, never by name, and remove your scratch folders.
