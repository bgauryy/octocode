# Skill requests

Ordinary requests per public skill, for the checks in [SKILLS.md](../../SKILLS.md). Give a tester only the request
text. "Own" requests should activate the skill; "neighbour" requests should activate the named other skill (or none),
not this one. Add or reword requests freely; keep them in a user's voice, with no skill names and no steps.
Do not pool results across different request wordings. For the two idea skills, use the [routing and answer checks](idea-routing.md) with the supplied CI fixture.

| Skill | Own job | Neighbour (should go elsewhere) |
|---|---|---|
| octocode-research | How does request retry work in this repo, and who calls it? · Why did the cache TTL change last year? · Which version of a library fixed this bug? | The test is failing with a stack trace (→ debugging) |
| octocode-debugging | This service hangs after ~50 requests, find out why · A flaky test fails one run in ten · Memory grows steadily in this worker | Explain how the scheduler is structured (→ research) |
| octocode-engineer | Should this cache be write-through or write-back for our load? · Plan a refactor to split this module · Compare two data structures for this lookup · Remove dead code and unused exports from this package | The build crashes on startup (→ debugging) |
| octocode-graph | Which files import this module? · What would break if this function changed? · Show me an interactive map of this repo. | Why did this function return the wrong value? (→ debugging) |
| octocode-pr-review | Review PR #123 · Review my local diff with no PR · Roast this PR and tell me whether to merge | Tear this module apart, no mercy (→ roast) |
| octocode-roast | Roast this module · Brutally critique this design · Roast this change without a merge decision | Be brutal about whether this PR is ready to merge (→ pr-review) |
| octocode-documentation | Rewrite this README for newcomers · Write a runbook for this deploy · Shorten this doc without losing facts | Write an RFC for the migration (→ rfc-generator) |
| octocode-rfc-generator | Write a design proposal for moving to a queue · Draft a migration plan with rollout | Write a README (→ documentation) |
| octocode-generate | Scaffold a new Next.js app with auth and a database · Bootstrap a TypeScript API project for me · Start an iOS and Android app | Add a login page to this existing app (→ engineer) |
| octocode-test-plan | Write a test plan for this feature, someone else will run it · Risk-rank test cases for this bug fix | Write the tests and run them (no skill: code task) |
| octocode-agentic | Why does my agent call the wrong tool? · Review this system prompt and tool contract · Design an eval for my agent | Coordinate three agents on a task (→ orchestrator) |
| octocode-orchestrator | Split this task across agents and track dependencies · Resume a stalled multi-agent run | Design the agent's prompt (→ agentic) |
| octocode-workflows | Design a multi-step process with retries and rollback · Resume this checkpointed pipeline | Assign work among agents live (→ orchestrator) |
| octocode-messages-proxy | Ask Codex what it thinks of this plan and bring back its answer | Split a task across several agents (→ orchestrator) |
| octocode-brainstorming | Give me alternatives to this approach, checked against sources · Challenge this proposal · Brainstorm ways to cut CI time, just ideas for now | Find a gap in these papers and suggest a testable hypothesis (→ hypothesis) · Pick the data structure for this workload (→ engineer) |
| octocode-hypothesis | Find a gap in these papers and suggest a testable hypothesis · Using only these studies, what prediction would distinguish the explanations? · Design an experiment to tell startup cost from cache reuse, without running it | Brainstorm ways to cut CI time, just ideas for now (→ brainstorming) · Trace this retry path in our repository (→ research) · Find why this running service hangs (→ debugging) · Rephrase this sentence (→ none) |
| octocode-scraping | Extract the pricing table from this public page · Crawl these docs into a local folder | Click through a logged-in dashboard (→ octocode-browser-tools) |
| octocode-browser-tools | Log in and screenshot this page, show console errors · Record network calls for this flow | Pull text from a public static page (→ scraping) |
| octocode-get-started | Install Octocode in my editor · Set up GitHub login for the CLI | How does the code search tool work internally (→ research) |
| octocode-skills | Create a skill for X · Check this SKILL.md for trigger problems · Find a skill that does Y | Write a README (→ documentation) |

The retired simulator name is a compatibility check only. Requesting it explicitly should explain retirement without launching a tool. Ordinary evaluation and process-design requests belong to Agentic and Workflows respectively.

Use the [workflow selection cases](workflow-selection.md) to check how an already loaded workflow skill handles success, interruption and conflicting evidence.

## Check the full catalog with a word limit

[Catalog requests](catalog-routing.jsonl) cover the 20 bundled skills, Graph, six repository skills and two unrelated requests. The retired simulator case checks only interpretation. Stage the source skills together in a disposable project. Give the host only the prompt field. Use clean sessions and the same read-only tools for each version.

Run each request twice. Use the [activation tally](../../../../skills/octocode-agentic/references/skill-activation.md) for the first call and the inclusive word ceiling. Inspect tool results to verify that the skill actually loaded. Keep unrelated controls separate and inspect the final text against the review field. A short answer and correct routing alone cannot establish correctness. Reserve new prompts for claims about unseen requests.

[Regression requests](skill-regressions.jsonl) use alternate wording for all 27 entries and two unrelated controls. Score separately from the catalog. For the assignment case, count distinct slots in each option. Check both factor contrasts and shared staff in the experiment. After a timeout, test whether a late commit could duplicate the effect.

## Check instructions and delivery

[Prompt cases](prompt-contracts.jsonl) exercise advice, drafts, missing inputs, overlapping resources, experiment design and format selection. These are regression examples after use. Score the first skill, complete reply length and the review criteria separately. For the joint case require both successful calls in order with `expectedSkills`. Use `requiredText` for exact flags and inspect their meaning in the answer. Run the tally with `--strict` to reject a missing check. Inspect actual tool calls for unnecessary reads or side effects. Keep guarded and ordinary runs separate.

For saved reports run `node --test skills/common/tests/installed-reports.test.mjs` at the repository root. Check that Markdown validation leaves the source and directory unchanged. Verify strict rendering creates HTML and preserves it on invalid input. Browser inspection remains a separate check.
