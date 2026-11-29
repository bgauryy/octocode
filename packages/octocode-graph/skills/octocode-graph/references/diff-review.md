Load when reviewing a pull request, branch or refactor using saved graph comparisons.

# Review snapshot changes

Start with [diff evidence and limits](diff.md).

## Review a change by its structure

1. Build or refresh, then run `diff` and read the high findings first.
2. For each new cycle, `cycle <file>` and `order <file> --imports`: read the crossing edge's line and decide whether to cut it.
3. For each new package dependency, `path <from-file> <to-file>` shows the route; check it against the intended layering.
4. For each file with more dependents, `impact <file> depth 2` lists what to retest; `critical path <file> --up` shows the longest chain above it.
5. Cite the lines behind each finding (`files <path>:<line>`, then read them).

## Review a pull request

Use the PR's merge base and head, not the current base tip and head. GitHub's [three-dot comparison](https://docs.github.com/en/pull-requests/reference/branches#three-dot-and-two-dot-git-diff-comparisons) compares the merge base to the head; a two-dot comparison can include unrelated changes on the base branch.

1. Resolve and record the exact revisions with `git merge-base <base-ref> <head-ref>` and `git rev-parse <head-ref>`. Materialize those revisions into separate clean directories without changing the shared working tree. Use the same repository-relative scope, package version, exclusions and LSP mode for both builds.
2. Build saved exports into distinct result directories. For a reproducible syntax-only comparison:

   ```sh
   octocode-graph build /path/to/merge-base --out /path/to/review/before --lsp off
   octocode-graph build /path/to/pr-head --out /path/to/review/after --lsp off
   octocode-graph diff /path/to/review/before /path/to/review/after --json
   ```

   The saved exports can have different absolute source roots; their matching file identities are root-relative. With MCP, call `diff_graph` with `before`, `after` and `format: "json"`. Keep the recorded Git revisions alongside the results; a result directory name alone does not establish a revision.
3. Check snapshot identities and coverage, then read the review findings, following every returned `next` to finish the comparison. Inspect signature changes, call witnesses and dependency semantics against source from the appropriate revision. Use the head graph's `impact`, `callers` and `check` results to select tests and evaluate dependency rules. A graph finding identifies a review target; it does not prove a runtime regression.
4. Also read `git diff <base-ref>...<head-ref>`: saved graph comparisons cannot establish that source bodies are unchanged when the export records no content digests. Native `drift` can detect digest changes, but only between retained snapshots of the same absolute scope; its scope guard does not permit these two checkout roots.
