# Feature Lab: executable plugin acceptance fixture

A local, unsigned Manifest v1 plugin that exercises every plugin contribution family. It includes a real Wasm guest, a separately compiled pure hook, PNG images, a skill bundle, a theme and an external MCP fixture. The guest starts without writing workspace files or making network requests. **Exercise Host APIs** is an explicit command that writes only the open `fixture.afdemo` buffer, uses temporary plugin storage, proposes a terminal command, and reports every host response.

## Build and test

Run from `tinyvscode/`, with Node, Python 3 and Rust's `wasm32-unknown-unknown` target installed:

```bash
python3 examples/plugin-all-features/build.py
python3 examples/plugin-all-features/testing/check_assets.py
OCTOCODE_LANE=plugin-all-features node ../packages/octocode-native/scripts/build-slot.cjs -- cargo test -p tiny-plugin --test all_features -p tiny-core --test all_features_catalog
```

The build script uses the monorepo build queue and copies both compiled modules into the package. The Rust tests execute the real guest with a recorded host fixture: all 23 host operations, all nine widget types, all 16 events, four placements, two statuses, ten menu locations, all four command-result modes, six trigger kinds, both MCP tools, form handling and hook denial. The image/MCP check validates PNG chunk checksums, exact HTML image embedding, and an actual stdio MCP subprocess. Mock host success is evidence of guest routing, not proof of a real editor mutation or network response; the platform's existing host, networking, lifecycle and headless tests cover those boundaries.

## Try it in an isolated workspace

From `tinyvscode/`, after building the editor:

```bash
mkdir -p ../.octocode/tmp/feature-lab/home ../.octocode/tmp/feature-lab/workspace
cp examples/plugin-all-features/fixture.afdemo ../.octocode/tmp/feature-lab/workspace/
TINYEDITOR_HOME="$PWD/../.octocode/tmp/feature-lab/home" target/debug/tinyeditor --plugin install --yes ./examples/plugin-all-features
python3 -c 'import json,pathlib; pathlib.Path("../.octocode/tmp/feature-lab/demo.code-workspace").write_text(json.dumps({"folders":[{"path":"workspace"}]}))'
TINYEDITOR_HOME="$PWD/../.octocode/tmp/feature-lab/home" target/debug/tinyeditor --trust ../.octocode/tmp/feature-lab/demo.code-workspace
```

This grants the example's nine permissions only in the isolated test home. The workspace file keeps the fixture folder as the explicit root even inside the parent Git repository. Open `fixture.afdemo`. Use **Feature Lab: Show Inspector**, the rail view and bottom event panel. Change the toggle/select/input (press Enter to submit input), use the row/button actions, both footer controls and the settings form. The form displays the embedded image. **Feature Lab: Exercise Host APIs** opens a report of actual responses; an absent local HTTP fixture or closed editor produces a visible refusal. Undo the inserted probe comment normally.

To exercise successful network fetches, start this optional loopback fixture in a separate terminal, stop it with Ctrl+C after the test:

```bash
python3 -m http.server 18765 --bind 127.0.0.1 --directory ../.octocode/tmp/feature-lab/workspace
```

Only that explicit loopback origin is granted. No external service or credential is required.

## Coverage and activation

| Feature | Package implementation | Activation / limit |
|---|---|---|
| Rail, side, right and bottom views | Four `[[view]]` declarations, all nine `ViewNode` types | Click the plugin rail entry or focus its inspector |
| Images | [128×128 icon](icon.png), [feature map](feature-map.png), embedded PNG in [settings form](pages/settings.html) | PNG package icon and CSP `data:` image; `ViewNode` has no image widget |
| Commands, shortcut, menus | Manifest commands, editor shortcut, ten menu locations, tab/copy/notice/selection-replace results | Command palette, keybinding or matching context menu |
| Two footer items | Status menu and form opener | Platform allows only two per plugin; other click variants are documented in the platform guide |
| Logic and storage | Wasm handlers, global preferences, workspace notes, 23-operation probe | Probe is explicit; no startup mutation |
| Events and triggers | Every canonical event and all six trigger kinds | Event inspector shows received events; startup also activates this fixture |
| MCP plugin tools | `plugin__all-features__inspect_workspace`, `plugin__all-features__record_note` | Approved install; live editor/headless workspace connection; writes blocked in restricted mode |
| External MCP | [Python stdio fixture](testing/mcp_server.py) | Separately add in Settings, command `python3`, argument the absolute script path; select it in the profile |
| Theme | [Feature Lab palette](themes/feature-lab.toml) | Copy to `$TINYEDITOR_HOME/themes/`, then select **Feature Lab**; no automatic activation |
| Skill | [Feature Lab bundle](skills/feature-lab/SKILL.md) | Copy the `feature-lab` folder to a supported skill root, or serve the package's `skills` directory with `tinyeditor --share-skills`; activation requires consent |
| Pure hook | `hooks/policy.wasm`, [source](src/policy.rs) | Explicit personal API-profile configuration below; no imports or plugin permissions |
| Language and snippet | `.afdemo` lexer/brackets and `feature` snippet | Open the bundled fixture; type the snippet prefix |
| LSP and debugger | `pylsp` catalog entry and external `debugpy` adapter | Optional installed Python tooling; not downloaded or launched by these tests |
| Consent and lifecycle | Normal plugin installer and permission grants | Disable/re-enable/uninstall through Plugins; use an isolated home |

The fixture demonstrates supported extension points. It cannot replace the native chat renderer, inject arbitrary native widgets, auto-authorize external MCP servers, or activate a bundled skill/hook by installation alone. Signing and update recovery are tested by the existing platform suites; this local fixture deliberately ships unsigned and includes no private key.

## Enable the hook explicitly

In the isolated home's personal Tiny Agent API profile, add (replace `local` with the profile ID):

```toml
[[agent.profiles.local.hooks]]
event = "before-tool"
plugin = "all-features"
wasm_path = "hooks/policy.wasm"
tools = ["write", "edit"]
```

Reconnect the profile. Matching writes must be denied with "Feature Lab test policy blocks this tool." Reads remain available. For an after-hook experiment, change the event to `after-tool`: the same denial becomes a report after the operation, not a rollback. Remove the hook and reconnect to restore normal tool behavior. This intentionally unconditional policy is a lifecycle test, not a production content policy.

## Live integration and screenshots

With a built `tinyeditor` binary, run from `tinyvscode/`:

```bash
python3 examples/plugin-all-features/testing/check_live.py target/debug/tinyeditor
```

This installs only into repository scratch, starts a headless host and MCP proxy, verifies both plugin tools and persisted notes, and stops both processes. The built-in catalog test also validates the LSP recipe with the real editor catalog.

For screenshots, use a binary built with `--features scripted`:

```bash
python3 examples/plugin-all-features/testing/capture.py target/debug/tinyeditor
```

The capture uses an isolated home and explicit workspace file, with Git discovery stopped above the fixture. It saves images under `.octocode/tmp/feature-lab-capture`. The native HTML webview is outside the egui screenshot, so the form capture proves tab opening but not HTML pixels; image embedding is checked separately. The PNG icon, custom highlighting, side/right/bottom panels, controls, footer and event log are visible in this captured editor image:

![Feature Lab running in tinyeditor](screenshots/panels.png)

## References

[Plugin APIs and limits](../../docs/PLUGINS.md), [hook contract](../../docs/AGENT_HOOKS.md), [agent setup](../../docs/AGENTS.md), [acceptance tests](../../crates/tiny-plugin/tests/all_features.rs). The UI implementation starts from the existing [Workbench example](../plugin-workbench), with additional contributions and probes for acceptance coverage.

## Headless skills and themes

From `tinyvscode/`, verify the resource-only skill endpoint without a model or account:

```sh
python3 examples/plugin-all-features/testing/check_skills.py target/debug/tinyeditor
```

This starts `--share-skills`, lists the bundle and reads back its exact descriptor. It tests export, not a model choosing or consenting to activate the skill. The live plugin check also uninstalls/reinstalls while the host stays running and verifies catalog reconciliation and retained notes.

To use the theme, copy `themes/feature-lab.toml` into your editor home's `themes/` directory and select **Feature Lab**. The Rust `feature_lab_theme_is_selected_after_explicit_copy` test verifies parsing, discovery and selection using the real theme loader. No theme, skill, external MCP server or hook becomes active merely because this package is installed. See [headless execution](../../docs/PLUGINS.md#run-without-a-window), [theme APIs](../../docs/PLUGINS.md#ship-a-theme) and [Tiny Agent extension flows](../../docs/PLUGINS.md#extend-tiny-agent).

### Tool-only package

[headless/plugin.toml](headless/plugin.toml) ships the same compiled guest with only three permissions, two agent tools and an agent-tool trigger. It declares zero panels, menus, events, language servers or other GUI contributions. Its MCP names start with `plugin__feature-lab-headless__`; optional UI refresh calls in the shared guest are refused by the host and do not affect note storage.

```sh
python3 examples/plugin-all-features/testing/check_live.py target/debug/tinyeditor --headless-only
```

`build.py` refreshes both copies of the guest from the same source. This package extends Tiny Agent with Wasm tools; the Python fixture separately demonstrates an external MCP server.
