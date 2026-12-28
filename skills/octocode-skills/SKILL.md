---
name: octocode-skills
description: "Create, audit or improve SKILL.md files, compare triggers, test activation and skill packaging, or install and sync skills."
metadata:
  labels: "SKILL.md, compare triggers, test activation, skill packaging, sync skills"
  related-skills: "octocode-agentic octocode-documentation octocode-get-started"
---

# Octocode Skills

Start with the requested folder or host. Find the [canonical source](references/find-skills.md) and separate active skills from aliases, generated copies and retired entries. Keep personal installs outside repository audits. Change only authorized sources.

## Work loop

1. **Audit.** Compare [overlapping tasks](references/check-skills.md#compare-neighbors) and trace a direct request and a branching one. Reuse unchanged guides. For many guides, [scout with `clasify`](references/scout.md) for conflicting procedures. Confirm each route in the installed files.
2. **Edit.** Define the expected result before changing triggers. Use the [template](references/template.md) only for new entries. Separate distinct outcomes and permissions.
3. **Verify.** Run [skill-review](scripts/skill-review.mjs) via `node <skill-folder>/scripts/skill-review.mjs <target> --json` or `--collections <root> --json`. Fix errors, explain warnings and exercise changed commands. In Octocode use `octocode-dev` for repository checks. Verify activation with fresh matched host runs.

## Decide placement

| Path | Include when |
|---|---|
| `SKILL.md` | Trigger, workflow, safeguards and result. |
| `references/<task>.md` | Link branch recipes directly with load conditions. |
| `scripts/` | Automate [deterministic operations](references/code-over-prose.md). Document inputs and results. |
| `assets/` | Consumed templates or inputs. |
| `output.md` | Complex reusable results. Inline simple ones. |
| Host files | Follow the consuming host’s schema. |

Preserve safeguards, recovery and evidence. Avoid arbitrary quotas. See [lobby and files](references/write-skills.md#lobby-and-files).

## Resources

| When | Read or run |
|---|---|
| Edit layout, triggers or automation | [Write skills](references/write-skills.md); [skill name and description](references/skill-description.md) |
| Audit routes or context (`--routes --sizes --commands --tells`) | [Check skills](references/check-skills.md); [run checks](references/run-checks.md) |
| Install or sync | [Install and fetch](references/install.md), [sync a local skill](references/sync-skill.md), [skill-sync](scripts/skill-sync.mjs). Preview sources and hosts before `--approve`. |
| Settings or credentials are required | [Configuration](references/configuration.md) |
| Save or render a review | [Saved report](output.md#saved-report). Validate Markdown with `--check --json` or requested HTML with `--strict --out report.html --json`. |

Return **Ready** only after required checks pass. Otherwise report **Needs work**. Give [changes, checks and gaps](output.md#response). Separate measured behavior from editorial ratings.

- Review — [evidence](references/evidence.md), [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [handoffs](references/protocol-catalog.md), [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md), [renderer](scripts/render-report.mjs).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
