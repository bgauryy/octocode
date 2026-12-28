# Output

Keep advice in chat. For an observed run lead with the verified finding, source URL or capture path, observed post-action state, and any unread scope or gaps. Place screenshots beside the claim with alt text and viewport context; link full JSON, HAR, and trace files instead of pasting them.

## Paths

- Ephemeral captures (per browser session, returned as `sessionTmpDir` by `open`): `<workspace>/.octocode/octocode-browser-tools/tmp/sessions/<sessionKey>/<run>/`
- Durable `session` captures: `<workspace>/.octocode/octocode-browser-tools/sessions/<id>/`
- Saved reports (when requested or needed for multi-step handoff): `<workspace>/.octocode/octocode-browser-tools/<YYYY-MM-DD>-<slug>.md` (a user-named path takes precedence).

## Saved report format

<!-- report-contract {"statuses":["Pass","Fail","Partial"],"required":["Finding","Steps","Gaps"],"anyOf":[]} -->

Give the answer under the title or in Finding. If another installed Octocode skill provides a report renderer, run `node <path-to-renderer> <file.md> --check` on the default report path. Use the path to that skill’s `render-report.mjs` in its scripts folder. For requested HTML add `--strict --out <file.html>` in place of `--check`, then inspect the page. Markdown works independently.

Start with YAML frontmatter (`status`: `Pass` | `Fail` | `Partial`, `question`, optional `captures` folder and `next`), followed by `# <Title>`, `## Finding`, `## Steps`, and `## Gaps` (`None.` when complete):

| # | Action | Observed state | Capture | Result |
| --- | --- | --- | --- | --- |

For unfinished work or blockers requiring user action, summarize with SBAR (situation, background, assessment, recommendation) and retain target, frame, and session IDs.
