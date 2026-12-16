---
name: octocode-documentation
description: "Load before rewriting or tightening even one sentence in a handbook, runbook or README. Write, edit or review instructions, runbooks, docs and docstrings."
---

# Octocode Documentation

For rewrites preserve names, prerequisites and warnings. For short reviews pair each issue with its correction. For a word cap, aim for half and count the full reply.

For inline rewrites return only the revision unless asked for analysis. For files check nearby conventions. Identify reader, next action and destination. Edit only on request. Reviews give location, issue, correction, severity and verification. Check supplied context before asking about a missing audience or destination that changes the edit.

## Writing rules

Follow user instructions, project style, local convention, then this skill; preserve meaning in wording-only edits.

| When | Action |
|---|---|
| A fact, API or command changes | Check its source, contract or test. For cross-file claims or ADRs use [writing and verification](references/write.md); for agent-readable pages or agent instruction files, [agent docs](references/agent-docs.md). |
| Drafting steps | Put prerequisites first and show the result of each consequential step. |
| Reviewing, or editing wording or repetition | Use the [style guide](references/style-guide.md) for review or disputed wording; open [structure and formatting](references/style-layout.md) or [code, claims and links](references/style-code-claims.md) when relevant. Give each rule one home and link where needed. |
| Comparing choices or explaining a branch | Use the [format chooser](references/report-output.md#choose-the-format). |
| Changed files | Run the [doc check](#check-before-delivery) on Markdown and project lint where available. Verify examples and commands when safe and authorized. Otherwise inspect sources. |

Before removing text, check readers can choose the next action, find rules and recognize success. Verify consequential failure risks against their source.

## Check before delivery

Run [doc-check.mjs](scripts/doc-check.mjs) from any folder with `node <skill-folder>/scripts/doc-check.mjs <changed.md>...`

For renames scan inbound links. Only `--write` changes files, and only for verified replacements.

```bash
node <skill-folder>/scripts/doc-check.mjs <docs-root> --renamed '<file.md>#<old heading>=<new heading>' --write
```

| Result | Action |
|---|---|
| Exit 0, `ok: true` | No mechanical finding. |
| `brokenLinks`, `missingAnchors` | Fix each entry; `suggestion` names the likely intended anchor. |
| `missingCommands` | Fix the path or script unless it runs the reader's own file (such as `app.mjs`) or a named folder. `counts.commands: 0` means no command was checked. |
| `staleInboundAnchors` | Without `written: true`, replace `link` with `replacement`; `replacementOk: false` means the renamed heading or file does not exist. |
| `headingIssues`, `wordListHits`, `styleIssues` | Judge in context with `wordGuidance` and `styleGuidance`; preserve names and quotes. |
| Exit 2 | Fix the named arguments; `--help` lists options. |

Deliver the document or findings with stable source anchors, checks and unverified items. For saved reviews follow [output.md](output.md). Use [render-report.mjs](scripts/render-report.mjs) to validate Markdown or produce requested HTML. Use `octocode-research` for unresolved code claims, `octocode-rfc-generator` for open decisions and `octocode-skills` for skill instructions and packaging.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
