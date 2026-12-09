Load when authoring, restructuring, or shortening a skill's `name`, `description`, `SKILL.md` lobby map, `references/`, `output.md`, or `README.md`.

# Write and structure skills

## 1. Name and trigger (`description`)

An agent sees only `name` and `description` when choosing whether to load a skill:
- **`name`:** Match the folder name (`1–64` lowercase ASCII letters, digits, single hyphens).
- **Lead with user intent:** Start `description` with `"Load this skill first when <request in user phrasing>."`, then state what it checks/produces (`<= 1,024` chars; one JSON-quoted line in Octocode public skills).
- **Separate neighbors positively:** Lead with the distinctive deliverable (merge verdict → PR review; dependency graph → Graph). Name **no** other skills and write **no** `"Not for …"` clauses (`description-negative-clause`); put neighbor handoffs inside `SKILL.md`.

## 2. `SKILL.md` as an action lobby map

`SKILL.md` (`<= 50` lines) routes the agent without directory exploration:

```markdown
---
name: <skill-name>
description: "Load this skill first when <user task>. <Distinctive actions and result>."
---
# <Title>
<1-line orientation + scope/authority gate.>
| Request / branch | Action sequence | Open 1-hop guide |
|---|---|---|
| <Mode A> | <Step 1 -> Step 2 -> verify> | [<guide>](references/<guide>.md) |
Return <usable result, evidence, and unchecked scope>. Done when <observable check>.
```

## 3. File placement and 1-hop hierarchy

Create only folders that earn their place; keep every Markdown file `<= 50` lines (`skill-length`, `doc-length`):

| Surface | Owns | Anti-pattern to avoid |
|---|---|---|
| `SKILL.md` | Task router, core guardrails, inline result check | Setup tutorials, multi-screen encyclopedias, vague step names |
| `references/<topic>.md` | One self-contained branch guide (`condition -> action -> check`) | 2-hop `"Read next"` sub-indexes or textbook glossary tables |
| `scripts/<verb-noun>.mjs` | Deterministic parsing/linting/scanning ([code over prose](code-over-prose.md)) | Wrappers around existing CLIs, test runners, or 1-line formulas |
| `output.md` | Reusable saved-report contract (`<workspace>/.octocode/<skill>/`) | Duplicating simple inline chat formatting |
| `README.md` | Human docs: install, requirements, flags, paths, troubleshooting (absolute repository URLs) | Agent prompts in `README.md` or human install prose in `SKILL.md` |

Count a shortening as an improvement only when an agent makes the same decisions in **fewer file reads** without losing safety gates, recovery paths, or completion checks. See the [Agent Skills spec](https://agentskills.io/specification).
