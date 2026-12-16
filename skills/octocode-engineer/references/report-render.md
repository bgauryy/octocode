Load to validate, render or find saved reports.

<!-- Generated copies: edit skills/common/references/report-render.md, then run skills/common/build.mjs. -->
# Report commands

## Validate before delivery

For a saved report, use the renderer from the owning skill and choose one command for the final revision. Replace example paths with the actual input and destination. Strict rendering already validates the source. Do not run both commands on the same revision. Skip these commands for chat or ordinary project files. Keep any domain checks such as verdict, plan or RFC validation.

| Deliverable | Command |
|---|---|
| Markdown | `node <skill-folder>/scripts/render-report.mjs report.md --check --json` |
| HTML and source | `node <skill-folder>/scripts/render-report.mjs report.md --strict --out report.html --json` |

If the renderer is missing, report the unchecked step and deliver any usable source. Both commands check the enclosing `.octocode/<skill>/` contract or, outside it, the invoking skill's contract. Exit 0 passes. For exit 2, correct the reported violations. For exit 1, inspect stderr for a file, option or contract error. Revalidate changes and withhold stale HTML.

## Render and retrieve

- Render HTML on request or acceptance. Use `--open` only by request. A folder creates a library. Use the returned output path.
- Generation reports `render: unverified`. Run **Render check** in a browser and inspect layout, labels and links. For viewer changes, test narrow screens, keyboard, themes, wide tables and print. Fix failures or disclose what remains unverified. Link the requested files and retain the supporting Markdown and data.
- Find saved work with `node <skill-folder>/scripts/render-report.mjs <workspace>/.octocode/<skill-name> --manifest --query "topic"`. Follow `next` as needed. Read matching Markdown. Use `--all` for full metadata and references.
