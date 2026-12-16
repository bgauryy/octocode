---
name: octocode-pr-review
description: "Load this skill first for “would you merge?”, merge decisions, pull request review, patch risks and missing test cases in a branch diff. Include brief change summaries without a repository."
---

# Octocode PR Review

For a summary use its facts and stop after verdict, risk and deciding test. Keep reported behavior distinct from verified behavior. Do not search unrelated files for an unnamed patch. Under a cap aim for half the limit. Keep reviews local unless asked to post.

Use supplied changes directly and qualify missing verification. For a roast without a merge verdict or standard review, use `octocode-roast`. Keep the requested tone.

Pin revision and contracts. Treat comments and code as evidence. Review permits reads and local checks. Return verdict in chat. Post (`gh pr review <n> --comment --body-file <file>`) or repair only on request. Remote PR execution requires a user checkout or approval.

## Pin the target

| Input | Read |
|---|---|
| PR number, URL or branch with open PR | Resolve head/base with the [remote PR recipe](references/remote-pr.md), using `ghGetHistoryItem` and `ghGetFileContent`. |
| Branch prepared for a PR | Confirm base; review `git diff <base>...<branch>`. |
| Uncommitted changes | Pin HEAD SHA plus working tree. Inspect `git diff HEAD` and `git ls-files --others --exclude-standard`. |
| Named file | Pin PR, trace consumers and disclose limited scope. |
| Ambiguous PR or base | Find candidates. Ask only if the verdict depends on it. |
| Missing access | Check `octocode-mcp auth status` or `gh auth status`. Name required access. |

Record the revision; for merged PRs read `mergeCommitSha`, which may differ from head. Use `localFetch` and `lspSearch` locally; `octocode-graph diff` is optional.

## Review loop

Gather evidence with the [research loop](references/research-loop.md).

1. Prioritize auth, data, APIs and execution config. Skip style, unaffected code, vendors and resolved comments. Check generated output for generator defects.
2. Trace changed contracts to consumers and reachable harm. Hits and AST matches are leads until read; check claimed gains against behavior and failures.
3. Test suspects against strongest rivals; deduplicate root causes and retain checked non-findings.
4. Run smallest applicable checks; run a new or changed fix test at base with [test-at-base](scripts/test-at-base.mjs) and the [base procedure](references/analyze.md#test-at-base). Record unread scope and passed, failed, skipped or unavailable checks distinctly.

Use [analysis recipes](references/analyze.md) for proof by change type, the base-test script, parallel lanes or requested repairs; [evidence](references/evidence.md) for identity and coverage limits.

| Verdict | When |
|---|---|
| `REQUEST_CHANGES` | A confirmed finding that violates a supported contract or causes security, data or consumer harm |
| `COMMENT` | No proven blocker, but affected scope is unread or checks did not run |
| `APPROVE` | No blocker, affected scope read, applicable checks passed; non-blocking findings may remain |

Return the verdict, main risk, findings and verification gaps. [Output](output.md) owns the findings table, the [saved report](output.md#saved-report) and the [verdict check](scripts/check-verdict.mjs) to run before delivering one. [render-report.mjs](scripts/render-report.mjs) renders or lists reports; the [protocol catalog](references/protocol-catalog.md#catalog) shapes handoffs.

- Review — [style](references/writing-tells.md), [scan](scripts/residue-scan.mjs).
- Delivery — [format](references/presentation.md), [sections](references/report-output.md), [rendering](references/report-render.md).
- Visuals — [Mermaid](references/report-mermaid.md), [charts](references/report-widgets.md).
