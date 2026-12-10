# Build, install and verify

## Build

Use Node 20+ for the bundled toolkit and Rust with `wasm32-unknown-unknown` for guests. A `data` template needs no Wasm build. Scaffolded crate names replace ID hyphens with underscores; MCP tool names preserve them.

When the guest sits inside another Cargo workspace, add an empty `[workspace]` to its `Cargo.toml`. In the Octocode monorepo run Cargo through its build-slot wrapper with `OCTOCODE_LANE=plugin-author`; elsewhere use Cargo directly:

```sh
cargo build --manifest-path <dir>/Cargo.toml --release --target wasm32-unknown-unknown
cp <dir>/target/wasm32-unknown-unknown/release/plugin_<id_underscored>.wasm <dir>/plugin.wasm
node <skill-folder>/scripts/plugin-tool.mjs validate --dir <dir>
tinyeditor --plugin check <dir>
```

The toolkit reports JSON `errors[]` and `warnings[]`; fix errors. Plain validation permits unsigned development packages. `--strict` requires a signature and any required compiled guest: sign only after final asset changes.

## Install and use

```sh
tinyeditor --plugin install --dev <dir>
tinyeditor --plugin list
```

`--dev` links the local source; ordinary install copies/stages it. Review declared capabilities and approve through the install flow; `--yes` explicitly grants them. For tests, set `TINYEDITOR_HOME` to an isolated scratch home on every editor command. In this monorepo keep scratch under `.octocode/tmp/create-plugin/`.

Open **Plugins** (`Cmd/Ctrl+Shift+X`), enable the package, open its declared view or invoke its command. Settings use `[plugins.<id>]`. For headless tools start the workspace host, connect MCP and call the listed tool; for skills, external servers, hooks and themes complete their separate setup.

## Verify the requested surface

| Surface | Evidence to collect |
|---|---|
| UI, icons and forms | Open the declared placement; click controls; submit fields; check refresh and resulting state. Native HTML rendering needs a real webview check. |
| Logic, edits and network | Call real handlers; verify results, permission refusal, stale-revision refusal and allowed/blocked hosts as relevant. |
| Headless/MCP | Check listing, valid/invalid arguments, read-only/mutating tools and restricted-workspace refusal. |
| Skills, hooks, themes, LSP/debugger | Check discovery plus activation; launch configured external processes only when needed and authorized. |
| Lifecycle | Disable/re-enable; reinstall a changed package; uninstall while the host runs; confirm stale tools disappear and retained data behaves as documented. |

Update by rebuilding and rerunning install; changed assets retire the old instance after discovery. Reinstall development links to trigger lifecycle reconciliation. Ordinary uninstall retains scoped data; purge only when requested:

```sh
tinyeditor --plugin uninstall <id>
# Destructive removal of retained plugin data:
tinyeditor --plugin uninstall --purge-data <id>
```

Return the package path, exact commands and UI actions to activate it, results of actual checks, and remaining untested surfaces. Mock host tests do not prove real editor, network or model behavior.
