# External MCP and skills

These are separate activation flows; neither has an automatic plugin-manifest registration field.

## External MCP server

1. Implement a stdio or supported HTTP MCP server; test initialization, tool listing and a tool call independently.
2. For personal servers, use **Settings → MCP Servers**, set command/arguments or URL and credentials, enable the server, then select its ID in the API profile's `mcp_servers`.
3. Alternatively put literal stdio argv or an unauthenticated HTTP URL under `mcpServers` in workspace `mcp.json` or `.agent/mcp.json`. Workspace discovery requires trust.

```json
{"mcpServers":{"example":{"command":"python3","args":["/absolute/server.py"]}}}
```

Reconnect the profile and verify the server's tools appear and execute through Tiny Agent's permission flow. A plugin's `[[server]]` is LSP configuration, not this MCP configuration. Do not put credentials in a distributed package.

## Skill bundle

Create `<name>/SKILL.md` with matching lowercase/hyphenated name and a description:

```markdown
---
name: my-helper
description: Use the plugin to inspect this workspace and record a note.
---
Call `plugin__my-plugin__inspect` through the attached workspace host.
```

Keep references, scripts and assets inside that named folder. Use real tool names and describe required permissions; a skill is instructions, not executable plugin registration.

To discover it locally, copy the folder into workspace `.agents/skills/`, `skills/` or `.agent/skills/`, or personal `$TINYEDITOR_HOME/skills/` (default `~/.tinyeditor/skills/`). User `.agents/skills`, `.claude/skills`, `.cursor/skills` and `.codex/skills` roots also work. Installed plugin folders are not discovery roots.

For MCP sharing, configure a server running `tinyeditor --share-skills /absolute/skills`. Check `skills/list`, `resources/list` and `resources/read`. Tiny Agent lists metadata before loading instructions; activation requires consent. Verify discovery and activation separately, and do not claim a model used the skill merely because resource export passed.
