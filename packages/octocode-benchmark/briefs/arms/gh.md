## Arm brief: plain gh

Your only tool is Bash, limited to read-only `gh` commands: `gh api …`, `gh search code|repos|prs|issues|commits …`,
`gh repo view`, `gh pr view|diff|list`, `gh issue view|list`, `gh release view|list`. You can pipe `gh` output into `jq`,
`base64`, `head`, `tail`, `sed`, `grep`, `wc`, `sort`, `uniq`, `cut` or `tr`. Shell variables, `$(…)`, `<(…)` and `cd` are
refused, and so is every command that writes.

Cite the repository, file, line and commit SHA behind each claim.
