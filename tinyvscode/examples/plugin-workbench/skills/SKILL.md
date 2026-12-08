---
name: workbench
description: "Workspace inspector, scoped note store, and live event monitor exposed by the Workbench tinyeditor plugin."
---

# Workbench plugin (`workbench`)

- Call `plugin__workbench__inspect_workspace` (optional `{"prefix":"src/"}`) to read paginated file counts, active editor metadata, Git branch, global settings, workspace notes, and per-kind event counters.
- Call `plugin__workbench__record_note` (`{"note":"..."}`) to store a repository-scoped note in `PLUGIN_KV` and refresh open Workbench views.
