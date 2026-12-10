# Create-plugin toolkit and skill

Create tinyeditor UI, headless or data plugins; package companion skills, hooks and themes. The [agent workflow](SKILL.md) links each feature to its implementation guide. The [manifest schema](assets/plugin-manifest-v1.schema.json) lists accepted fields.

## Setup

The bundled CLI needs Node 20+ and no npm install. Wasm guests also need Rust and `rustup target add wasm32-unknown-unknown`. Make this folder discoverable by your coding agent, for example:

```sh
ln -s /absolute/create-plugin ~/.cursor/skills/create-plugin
```

Ask the agent to use `create-plugin`, naming the behavior and whether it needs GUI, headless tools or language data. The skill includes all references and runtime dependencies.

## Create, install and use

Run toolkit commands from this skill's directory:

```sh
node scripts/plugin-tool.mjs init --dir ./my-plugin --id my-plugin --name "My Plugin" --template panel
```

Choose `panel`, `net`, `agent`, `full`, `data` or `legacy-v4`. `full` covers common UI/tool features; it does not configure every extension surface. `agent` also includes UI; remove those contributions for a tool-only plugin.

Follow [build and install](references/build-install-test.md): build/copy the Wasm guest (skip for data packs), validate, then install:

```sh
node scripts/plugin-tool.mjs validate --dir ./my-plugin
tinyeditor --plugin install --dev ./my-plugin
```

Approve its capabilities, open **Plugins** with `Cmd/Ctrl+Shift+X`, enable it and open its view or run its command. Headless tools need a running workspace host. [External MCP/skills](references/agent-integrations.md) and [hooks/themes](references/hooks-and-themes.md) each need separate setup.

## Commands

Sign only after the final build and asset edits. `--strict` is for signed release packages:

```sh
node scripts/plugin-tool.mjs keygen --out-dir ~/.tinyeditor/keys --key-id publisher
node scripts/plugin-tool.mjs sign --dir ./my-plugin --key ~/.tinyeditor/keys/publisher.key --key-id publisher
node scripts/plugin-tool.mjs validate --dir ./my-plugin --strict
node scripts/plugin-tool.mjs pack --dir ./my-plugin --out ./my-plugin.tinyplugin
node scripts/plugin-tool.mjs --help
```

`validate-view`, `validate-index` and `schema` check UI JSON, catalog entries and export the manifest schema. Each command supports `--help`. Rebuild and reinstall to update; `tinyeditor --plugin uninstall my-plugin` removes the install while retaining scoped data. Keep private keys outside the package.
