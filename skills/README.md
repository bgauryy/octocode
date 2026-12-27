# Octocode skills

Choose by the result you need. Each link opens the agent instructions. For setup, settings, examples and troubleshooting, open the same folder’s `README.md`. Run `npx -y @octocodeai/octocode-mcp skill list` to see bundled skills and installation status.

**Labels** highlight trigger words and phrases from each skill’s description. Match the requested task before choosing a skill. The **Related skills** column suggests where to go for a different result. Pick only the tasks you need. Each entry lists these optional names in `metadata.related-skills`. They grant no permissions and trigger no automatic calls.

## Set up and investigate

| Name | Description | Labels | Related skills by task |
|---|---|---|---|
| [octocode-get-started](octocode-get-started/SKILL.md) | Install Octocode, connect a client or verify your first local read. | install Octocode, MCP client, GitHub access, local smoke test | [skills](octocode-skills/SKILL.md) to install a skill · [research](octocode-research/SKILL.md) to trace code |
| [octocode-research](octocode-research/SKILL.md) | Trace callers, explain code or find the commit behind a change. | explain code, trace callers, re-exports, find consumers, commit history | [debugging](octocode-debugging/SKILL.md) to isolate a failure · [engineer](octocode-engineer/SKILL.md) to change code · [scraping](octocode-scraping/SKILL.md) to collect public pages |
| [octocode-debugging](octocode-debugging/SKILL.md) | Reproduce a failure or isolate a slowdown, hang or crash. | hang, crash, timeout, memory leak, slowdown, flaky tests | [research](octocode-research/SKILL.md) to trace callers · [engineer](octocode-engineer/SKILL.md) to fix a cause · [test-plan](octocode-test-plan/SKILL.md) to plan regression coverage |
| [octocode-scraping](octocode-scraping/SKILL.md) | Collect public page data, follow pagination or search a saved site. | extract prices, public pages, crawl, paginated listings, saved sites | [research](octocode-research/SKILL.md) to verify code claims · [critical-inquiry](octocode-critical-inquiry/SKILL.md) to weigh conflicting sources |

## Choose how to reach a decision

Start with the question you need answered. For example, to propose two designs and test them, start with brainstorming and pass the feasible options to hypothesis. Stop there unless you also need a decision on approval.

| Name | Description | Labels | Related skills by task |
|---|---|---|---|
| [octocode-brainstorming](octocode-brainstorming/SKILL.md) | Generate different feasible options under the same constraints. | brainstorm, alternatives, compare options, resource allocation | [reasoning](octocode-reasoning/SKILL.md) to prove feasibility · [hypothesis](octocode-hypothesis/SKILL.md) to compare options experimentally |
| [octocode-reasoning](octocode-reasoning/SKILL.md) | Check whether a conclusion follows from the premises, find a counterexample or test feasibility. | logic, inference, necessary and sufficient conditions, proof, deduction, contradiction, counterexample, feasibility | [critical-inquiry](octocode-critical-inquiry/SKILL.md) to challenge premises · [hypothesis](octocode-hypothesis/SKILL.md) to test a prediction · [consensus](octocode-consensus/SKILL.md) to check assent |
| [octocode-critical-inquiry](octocode-critical-inquiry/SKILL.md) | Decide which conflicting evidence or assumptions to trust. | disputed claims, conflicting sources, hidden assumptions | [research](octocode-research/SKILL.md) to verify source claims · [reasoning](octocode-reasoning/SKILL.md) to prove implications · [hypothesis](octocode-hypothesis/SKILL.md) to design a test |
| [octocode-hypothesis](octocode-hypothesis/SKILL.md) | Design a test that separates competing explanations. | controlled experiments, causal hypotheses, competing predictions, confounders, research gaps | [brainstorming](octocode-brainstorming/SKILL.md) to generate alternatives · [critical-inquiry](octocode-critical-inquiry/SKILL.md) to audit evidence · [test-plan](octocode-test-plan/SKILL.md) to specify regression checks |
| [octocode-consensus](octocode-consensus/SKILL.md) | Check whose approval counts and what objections remain. | consensus, voting rules, signoff, unresolved objections | [critical-inquiry](octocode-critical-inquiry/SKILL.md) to resolve a factual dispute · [reasoning](octocode-reasoning/SKILL.md) to check feasibility · [rfc-generator](octocode-rfc-generator/SKILL.md) to document a decision |

## Build, review and document

| Name | Description | Labels | Related skills by task |
|---|---|---|---|
| [octocode-generate](octocode-generate/SKILL.md) | Plan or scaffold the first release of a new project. | first release, scaffold, new project, from scratch, minimal user journey | [rfc-generator](octocode-rfc-generator/SKILL.md) to propose a design · [engineer](octocode-engineer/SKILL.md) to extend existing code |
| [octocode-engineer](octocode-engineer/SKILL.md) | Change existing code, choose an API or simplify a design. | existing codebase, refactor, remove duplication, API design, architecture | [debugging](octocode-debugging/SKILL.md) to reproduce a fault · [test-plan](octocode-test-plan/SKILL.md) to define coverage · [pr-review](octocode-pr-review/SKILL.md) to assess a diff · [generate](octocode-generate/SKILL.md) to start a new project |
| [octocode-rfc-generator](octocode-rfc-generator/SKILL.md) | Write or review a design decision, migration or rollback plan. | RFC, design proposal, migration plan, rollback plan | [brainstorming](octocode-brainstorming/SKILL.md) to explore alternatives · [consensus](octocode-consensus/SKILL.md) to check approvals · [engineer](octocode-engineer/SKILL.md) to implement the design · [workflows](octocode-workflows/SKILL.md) to plan migration checkpoints |
| [octocode-pr-review](octocode-pr-review/SKILL.md) | Decide whether a PR, branch or patch is safe to merge. | review a PR, pull request, local diff, patch summary, merge verdict | [research](octocode-research/SKILL.md) to verify impact · [test-plan](octocode-test-plan/SKILL.md) to specify missing tests · [roast](octocode-roast/SKILL.md) to critique without a verdict |
| [octocode-roast](octocode-roast/SKILL.md) | Get a blunt critique and a concrete repair without a merge verdict. | roast, blunt critique, failure example | [pr-review](octocode-pr-review/SKILL.md) to decide whether to merge · [engineer](octocode-engineer/SKILL.md) to repair a defect |
| [octocode-test-plan](octocode-test-plan/SKILL.md) | Define risk-ranked cases, expected results and pass criteria. | test plans, QA scenarios, regression checks, acceptance cases | [debugging](octocode-debugging/SKILL.md) to reproduce a failure · [pr-review](octocode-pr-review/SKILL.md) to decide whether to merge |
| [octocode-documentation](octocode-documentation/SKILL.md) | Write or edit technical instructions and check commands and links. | technical documentation, README, runbooks, docstrings | [research](octocode-research/SKILL.md) to verify examples · [rfc-generator](octocode-rfc-generator/SKILL.md) to propose a change · [skills](octocode-skills/SKILL.md) to edit skill instructions |

## Work with agents

| Name | Description | Labels | Related skills by task |
|---|---|---|---|
| [octocode-workflows](octocode-workflows/SKILL.md) | Design a repeatable process with checkpoints and safe retries. | reusable workflows, checkpoints, handoffs, safe retries, resume interrupted work | [orchestrator](octocode-orchestrator/SKILL.md) to assign live work · [reasoning](octocode-reasoning/SKILL.md) to decompose a problem · [consensus](octocode-consensus/SKILL.md) to resolve objections · [learning](octocode-learning/SKILL.md) to save reusable feedback |
| [octocode-orchestrator](octocode-orchestrator/SKILL.md) | Assign live work, recover a stalled worker or integrate results. | parallel agents, assign ownership, conflicting edits, stalled agent | [workflows](octocode-workflows/SKILL.md) to design a process · [messages-proxy](octocode-messages-proxy/SKILL.md) to relay a message · [agentic](octocode-agentic/SKILL.md) to inspect worker behavior |
| [octocode-messages-proxy](octocode-messages-proxy/SKILL.md) | Draft a question, deliver an authorized message or collect a reply. | draft a question, relay a message, collect a reply, inter-agent messaging | [orchestrator](octocode-orchestrator/SKILL.md) to assign ownership · [agentic](octocode-agentic/SKILL.md) to diagnose delivery |
| [octocode-agentic](octocode-agentic/SKILL.md) | Diagnose an agent’s prompts, context, tool calls or stopping behavior. | agent loops, stop signals, lost context, repeated tool calls, MCP bindings, host hooks | [skills](octocode-skills/SKILL.md) to repair triggers · [orchestrator](octocode-orchestrator/SKILL.md) to coordinate workers · [workflows](octocode-workflows/SKILL.md) to design recovery · [agentic-simulator](octocode-agentic-simulator/SKILL.md) to interpret archived scores only |
| [octocode-skills](octocode-skills/SKILL.md) | Create, compare, test, install or sync Agent Skills. | SKILL.md, compare triggers, test activation, skill packaging, sync skills | [agentic](octocode-agentic/SKILL.md) to measure activation · [documentation](octocode-documentation/SKILL.md) to polish user guides · [get-started](octocode-get-started/SKILL.md) to connect a client |
| [octocode-learning](octocode-learning/SKILL.md) (beta) | Save reusable feedback or correct a prior preference (beta). | project preferences, reusable corrections, user feedback, saved lessons | [reasoning](octocode-reasoning/SKILL.md) to resume a saved decision · [skills](octocode-skills/SKILL.md) to codify a reusable procedure |

## Archived results

| Name | Description | Labels | Related skills by task |
|---|---|---|---|
| [octocode-agentic-simulator](octocode-agentic-simulator/SKILL.md) | Retired. The compatibility entry explains earlier results and points to supported alternatives. | archived simulator scores, virtual steps, simulated time | [agentic](octocode-agentic/SKILL.md) to evaluate live traces · [workflows](octocode-workflows/SKILL.md) to redesign the process |

## Package-owned skills

| Skill | Use it to |
|---|---|
| [octocode-graph](../packages/octocode-graph/skills/octocode-graph/SKILL.md) | Query dependencies, callers and change impact, build a stitched graph or explore a repository in the viewer (shipped in `@octocodeai/octocode-graph`). |
| [octocode-browser-tools](../packages/octocode-browser-tools/skills/octocode-browser-tools/SKILL.md) | Operate a live Chrome page, inspect console or network activity, or capture a screenshot or trace. |

## Install a skill

From your project directory, install the research skill for Codex. Choose a bundled skill from `octocode-mcp skill list` (`octocode-graph` installs from [`@octocodeai/octocode-graph`](../packages/octocode-graph/skills/octocode-graph/README.md#install)), and use `skill install --help` to see supported platforms.

```sh
npx -y @octocodeai/octocode-mcp skill install octocode-research --platform codex --project-dir .
```

Use `--global` for all projects or `--dry-run` to preview the installation. When you ask for a saved report, the usual location is `<workspace>/.octocode/<skill-name>/`. You can also name a destination.
