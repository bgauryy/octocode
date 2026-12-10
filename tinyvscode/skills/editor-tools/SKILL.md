---
name: editor-tools
description: Use when choosing Tinyeditor tools for live editor text, disk searches, large logs, OCR, reusable transformations, or restoring a chat plan.
---

# Work through Tinyeditor

Choose the source before calling a tool:

| Need | Route |
|---|---|
| Current text, including unsaved buffers | `search` with `action: read/search`; retain the returned revision |
| Symbol identity, references, rename preview, diagnostics | `lsp`; inspect capabilities/results before applying edits |
| Advanced disk-only search or saved logs | `bash`; check the program exists and disclose unsaved buffers omitted |
| Image text | `search(action: ocr)`; follow returned `next` arguments, including snapshot and languages |
| Saved chat progress, including after restart | `plan(action: get)` |
| Shared owners/dependencies/readiness | `a2a(action: tasks, taskAction: status)` |
| Runnable commands | `search(action: context)` → `tasks`; these are not the chat plan |
| Repeatable transformation | `codemod(action: list)` → `inspect` → `run(id, digest, inputJson)`; apply separately with checked edits |

## Search, shell and edits

Use includeGlobs/excludeGlobs to narrow search before matching. Select resultMode `matches`, `files`, or `count`; counts marked incomplete are lower bounds. Page until no continuation remains or disclose unread scope. Research workers use live editor reads; worktree workers use their sandbox's disk.

On a POSIX host with ripgrep installed:

```sh
rg --files -g '*.rs' src
rg -n -F -- 'literal needle' src
rg -n -g '*.rs' -e 'first_pattern' -e 'second_pattern' src
rg -l -e 'pattern' src
sed -n '120,180p' path/to/file
tail -n 100 path/to/saved-build.log
```

Save complete build output to a task artifact and retain the command's exit code. A tail is a preview, not the complete result. For background jobs use start → poll → kill when no longer needed. Adapt commands to the actual shell. Never bypass a denied edit through shell, a codemod or another agent. Read a fresh revision before overwriting a file.

## Workers and extensions

Context workers receive no tools. Research workers require an editor connection. Worktree workers cannot use the parent's LSP, OCR or external tools.

Research extension grants name `tool` (`mcp` or `skill`), exact `arguments` without goal/reason, and `revision`. Inspect the selected MCP schema or skill resource first to obtain its revision. Workspace MCP grants also pin `serverRevision` from listing before connecting the child. MCP grants require read-only/idempotent metadata and current parent policy; metadata alone grants nothing. A changed revision or different arguments requires a new explicit grant. Skills cannot elevate worker authority. No child installs servers or spawns children.

## Plans and transformations

Keep unfinished plan steps pending even when a turn ends. A plan entry may link `taskRef: {scope: "repository", id: "task-id"}`. Shared status is read from A2A on plan retrieval/reopen; it is not a second mutable owner/dependency record. Refresh the plan after shared-task changes. Replacing/clearing a nonempty shared board requires its current `expectedRevision`. Claim a ready task before completing it.

Save named codemods only intentionally, with input/output schemas and successful fixtures. IDs are origin-qualified (`home/name-version`). Inspect the code and digest before running. Save a new version ID rather than overwrite an existing artifact; installing dependencies is a separate decision. Named bundles currently use Node/Python; one-off WASM remains supported.
