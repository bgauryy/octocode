# Octocode skills

Choose a skill by the task you want your agent to complete. Run `npx -y @octocodeai/octocode-mcp skill list` to see the bundled skills and which are installed. Each skill folder has a `README.md` for you: when to use it, requirements, every setting and how to set it, what it produces and where, and troubleshooting. Its `SKILL.md` holds the agent's instructions.

| Skill | Use it to |
|---|---|
| [octocode-get-started](octocode-get-started/SKILL.md) | Install Octocode, connect your agent, sign in to GitHub, and verify a first tool call. |
| [octocode-research](octocode-research/SKILL.md) | Answer how code works or why it changed, with citations to source files or commits. |
| [octocode-debugging](octocode-debugging/SKILL.md) | Diagnose a crash, wrong result, hang, or slowdown using runtime evidence. |
| [octocode-graph](../packages/octocode-graph/skills/octocode-graph/SKILL.md) | Query dependencies, callers and change impact, build a stitched graph or explore a repository in the viewer (shipped in `@octocodeai/octocode-graph`). |
| [octocode-brainstorming](octocode-brainstorming/SKILL.md) | Generate alternatives, combine ideas and challenge a proposal against its constraints. |
| [octocode-hypothesis](octocode-hypothesis/SKILL.md) | Find a research gap, make falsifiable predictions and design or run a test that separates rival explanations. |
| [octocode-engineer](octocode-engineer/SKILL.md) | Choose an implementation or architecture by comparing trade-offs against the workload. |
| [octocode-generate](octocode-generate/SKILL.md) | Scaffold a new web, mobile, desktop, API, CLI, library or AI project: asks what first, researches current CLIs with Octocode, one approved plan, version-checked stack, SHA-pinned CI templates and green quality gates across 12 ecosystems. |
| [octocode-rfc-generator](octocode-rfc-generator/SKILL.md) | Write, revise, or review an RFC, design proposal, or migration plan, with each decision traced to tasks and checks. |
| [octocode-pr-review](octocode-pr-review/SKILL.md) | Review a pull request, proposed branch or local diff and decide whether to merge. |
| [octocode-roast](octocode-roast/SKILL.md) | Request blunt criticism of code or design, even without a diff. For a merge decision, use PR Review. |
| [octocode-test-plan](octocode-test-plan/SKILL.md) | Write a risk-ranked test plan with setup, expected results, and pass criteria for its executor. |
| [octocode-documentation](octocode-documentation/SKILL.md) | Write, shorten, or review technical docs and check their commands and links. |
| [octocode-scraping](octocode-scraping/SKILL.md) | Extract text, tables, or links from public pages, or save a site for repeated searches. |
| [octocode-browser-tools](../packages/octocode-browser-tools/skills/octocode-browser-tools/SKILL.md) | Operate a live Chrome page, inspect console or network activity, or capture a screenshot or trace. |
| [octocode-agentic](octocode-agentic/SKILL.md) | Design or debug an AI agent and evaluate its prompts, context, tool calls, and behavior. |
| [octocode-agentic-simulator](octocode-agentic-simulator/SKILL.md) | Retired. The compatibility entry explains earlier results and points to supported alternatives. |
| [octocode-skills](octocode-skills/SKILL.md) | Find, author, audit, install, or sync Agent Skills and check their standalone references. |
| [octocode-learning](octocode-learning/SKILL.md) (beta) | Save reusable feedback about tools, project context and working preferences using agent memory when available, otherwise `.octocode/LEARN.md`. |
| [octocode-workflows](octocode-workflows/SKILL.md) | Design or resume a multi-step process with handoffs, retries, and completion checks. |
| [octocode-orchestrator](octocode-orchestrator/SKILL.md) | Assign, track, and recover existing agents on one task, and bring their results together. |
| [octocode-messages-proxy](octocode-messages-proxy/SKILL.md) | Send a message to another agent and receive its reply. |

## Install a skill

From your project directory, install the research skill for Codex. Choose a bundled skill from `octocode-mcp skill list` (`octocode-graph` installs from [`@octocodeai/octocode-graph`](../packages/octocode-graph/skills/octocode-graph/README.md#install)), and use `skill install --help` to see supported platforms.

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-research --platform codex --project-dir .
```

Use `--global` for all projects or `--dry-run` to preview the installation. When you ask for a saved report, the usual location is `<workspace>/.octocode/<skill-name>/`. You can also name a destination.
