//! Executable acceptance fixture: real Wasm, recorded host boundary, packaged pure hook.
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tiny_plugin::manifest::KNOWN_V1_EVENTS;
use tiny_plugin::{Host, Permission, Plugin};

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

#[derive(Default)]
struct FixtureHost {
    calls: Calls,
    storage: BTreeMap<String, String>,
}

impl Host for FixtureHost {
    fn read_file(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn changes(&mut self) -> String {
        String::new()
    }
    fn diff(&mut self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn storage_get(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn storage_set(&mut self, _: &str, _: &[u8]) -> bool {
        true
    }
    fn run_in_terminal(&mut self, _: &str) {}
    fn notify(&mut self, _: &str) -> bool {
        true
    }
    fn call(&mut self, op: &str, request: &str) -> String {
        let req: Value = serde_json::from_str(request).expect("guest sends JSON host requests");
        self.calls
            .lock()
            .expect("test call recorder is not poisoned")
            .push((op.into(), req.clone()));
        let key = format!(
            "{}:{}",
            req["scope"].as_str().unwrap_or("global"),
            req["key"].as_str().unwrap_or("")
        );
        let data = match op {
            "fs.list" => {
                json!({"files":["fixture.afdemo"],"total_matched":1,"truncated":false,"next_after":null})
            }
            "fs.read" => json!({"path":"fixture.afdemo","text":"feature demo {}"}),
            "editor.active" | "editor.selection" | "editor.read" => {
                json!({"path":"fixture.afdemo","text":"feature demo {}","revision":7,"dirty":false})
            }
            "editor.apply_edit" => {
                assert_eq!(req["expected_revision"], 7);
                assert_eq!(req["start_char"], 0);
                assert_eq!(req["end_char"], 0);
                json!({"revision":8})
            }
            "git.status" => json!({"branch":"test","staged":[],"changed":[]}),
            "git.diff" => json!({"patch":""}),
            "config.get" => json!({"value":"# fixture"}),
            "storage.set" => {
                self.storage.insert(
                    key,
                    req["value"]
                        .as_str()
                        .expect("storage.set sends a string value")
                        .into(),
                );
                json!({})
            }
            "storage.get" => json!({"value":self.storage.get(&key)}),
            "storage.delete" => json!({"deleted":self.storage.remove(&key).is_some()}),
            "storage.list" => json!({"keys":self.storage.keys().collect::<Vec<_>>()}),
            "net.fetch" => json!({"ok":true,"status":200,"headers":{},"body":"fixture"}),
            _ => json!({}),
        };
        json!({"ok":true,"data":data}).to_string()
    }
}

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-all-features")
}

fn fixture() -> (Plugin, Calls) {
    let host = FixtureHost::default();
    let calls = host.calls.clone();
    (
        Plugin::from_folder(&directory(), Box::new(host)).expect("built acceptance plugin loads"),
        calls,
    )
}

#[test]
fn all_features_declares_each_contribution_and_renders_every_widget() {
    let (mut plugin, _) = fixture();
    let manifest = plugin.manifest();
    assert_eq!(manifest.permissions.len(), Permission::ALL_V1.len());
    for permission in Permission::ALL_V1 {
        assert!(manifest.permissions.contains(&permission));
    }
    let placements: BTreeSet<_> = manifest
        .views
        .iter()
        .map(|v| format!("{:?}", v.placement))
        .collect();
    assert_eq!(
        placements,
        BTreeSet::from([
            "Rail".into(),
            "Side".into(),
            "Right".into(),
            "Bottom".into()
        ])
    );
    assert_eq!(manifest.status.len(), 2);
    assert_eq!(manifest.subscriptions.len(), KNOWN_V1_EVENTS.len());
    assert_eq!(manifest.triggers.len(), 6);
    assert!(!manifest.languages.is_empty() && !manifest.snippets.is_empty());
    assert!(!manifest.servers.is_empty() && !manifest.adapters.is_empty());
    assert!(!manifest.keybindings.is_empty());
    let menus: BTreeSet<_> = manifest
        .menus
        .iter()
        .map(|m| format!("{:?}", m.place))
        .collect();
    assert_eq!(menus.len(), 10);
    let results: BTreeSet<_> = manifest.menus.iter().map(|m| m.result.name()).collect();
    assert_eq!(
        results,
        BTreeSet::from(["tab", "copy", "replace", "notice"])
    );
    let views: Vec<_> = manifest.views.iter().map(|v| v.id.clone()).collect();
    let mut kinds = BTreeSet::new();
    for id in views {
        let nodes = plugin.view_nodes(&id).unwrap();
        assert!(!nodes.is_empty(), "{id}");
        for node in nodes {
            let value = serde_json::to_value(node).unwrap();
            kinds.insert(value["kind"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(
        kinds,
        BTreeSet::from_iter(
            [
                "heading", "markdown", "row", "button", "toggle", "input", "select", "badge",
                "code"
            ]
            .map(str::to_owned)
        )
    );
    for id in ["all-features.status_left", "all-features.status_right"] {
        assert!(!plugin.view(id).unwrap().is_empty());
    }
}

#[test]
fn all_features_routes_events_widgets_forms_and_both_agent_tools() {
    let (mut plugin, calls) = fixture();
    for event in KNOWN_V1_EVENTS {
        plugin.event(event, r#"{"path":"fixture.afdemo"}"#).unwrap();
    }
    let state: Value =
        serde_json::from_str(&plugin.agent_tool("inspect_workspace", &json!({})).unwrap()).unwrap();
    assert_eq!(state["total_events"], KNOWN_V1_EVENTS.len());
    assert_eq!(
        state["event_counts"].as_object().unwrap().len(),
        KNOWN_V1_EVENTS.len()
    );
    for (id, kind, value) in [
        ("profile", "select", json!("strict")),
        ("auto_stamp_diag", "toggle", json!(false)),
        ("note", "input", json!("from input")),
    ] {
        plugin
            .event(
                "ui:view-action",
                &json!({"view":"all-features.inspector","id":id,"kind":kind,"value":value})
                    .to_string(),
            )
            .unwrap();
    }
    plugin
        .event(
            "ui:form-submitted",
            r##"{"form":"submit","values":{"profile":"balanced","banner_prefix":"# form"}}"##,
        )
        .unwrap();
    let saved: Value = serde_json::from_str(
        &plugin
            .agent_tool("record_note", &json!({"note":"from MCP"}))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(saved["saved_note"], "from MCP");
    let state: Value =
        serde_json::from_str(&plugin.agent_tool("inspect_workspace", &json!({})).unwrap()).unwrap();
    assert_eq!(state["note"], "from MCP");
    assert_eq!(state["profile"], "balanced");
    assert_eq!(state["banner_prefix"], "# form");
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .any(|(op, _)| op == "ui.refresh_view")
    );
}

#[test]
fn all_features_probe_exercises_the_complete_host_surface_and_reports_failures() {
    let (mut plugin, calls) = fixture();
    let report: Vec<Value> =
        serde_json::from_str(&plugin.run("all-features.probe", "").unwrap()).unwrap();
    let expected = [
        "log",
        "config.get",
        "fs.read",
        "fs.list",
        "editor.active",
        "editor.selection",
        "editor.read",
        "editor.open",
        "editor.apply_edit",
        "editor.set_diagnostics",
        "editor.clear_diagnostics",
        "git.status",
        "git.diff",
        "storage.get",
        "storage.set",
        "storage.list",
        "storage.delete",
        "net.fetch",
        "ui.notify",
        "ui.open_form",
        "ui.open_panel",
        "ui.refresh_view",
        "terminal.propose",
    ];
    let reported: BTreeSet<_> = report
        .iter()
        .map(|r| r["operation"].as_str().unwrap())
        .collect();
    assert_eq!(reported, BTreeSet::from(expected));
    for row in &report {
        let response: Value = serde_json::from_str(row["response"].as_str().unwrap()).unwrap();
        assert_eq!(response["ok"], true, "{row}");
    }
    let called: BTreeSet<_> = calls
        .lock()
        .unwrap()
        .iter()
        .map(|(op, _)| op.clone())
        .collect();
    for op in expected.iter().filter(|&&op| op != "log") {
        assert!(called.contains(*op), "{op}");
    }
    // NoHost cannot satisfy editor reads: the probe must not invent a successful edit.
    let mut unavailable = Plugin::from_folder(&directory(), Box::new(tiny_plugin::NoHost)).unwrap();
    let report: Vec<Value> =
        serde_json::from_str(&unavailable.run("all-features.probe", "").unwrap()).unwrap();
    let edit = report
        .iter()
        .find(|r| r["operation"] == "editor.apply_edit")
        .unwrap();
    let response: Value = serde_json::from_str(edit["response"].as_str().unwrap()).unwrap();
    assert_eq!(response["ok"], false);
}

#[test]
fn all_features_packages_real_pngs_and_a_zero_import_hook() {
    let dir = directory();
    let icon = std::fs::read(dir.join("icon.png")).unwrap();
    assert_eq!(&icon[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(u32::from_be_bytes(icon[16..20].try_into().unwrap()), 128);
    assert_eq!(u32::from_be_bytes(icon[20..24].try_into().unwrap()), 128);
    let page = std::fs::read_to_string(dir.join("pages/settings.html")).unwrap();
    assert!(page.contains("data:image/png;base64,") && page.contains("tinyplugin://submit"));
    let hook = std::fs::read(dir.join("hooks/policy.wasm")).unwrap();
    let result = tiny_plugin::eval_pure(
        &hook,
        r#"{"version":1,"event":"before-tool","tool":{"name":"write","arguments":{}}}"#,
    )
    .unwrap();
    let result: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["decision"], "deny");
}
