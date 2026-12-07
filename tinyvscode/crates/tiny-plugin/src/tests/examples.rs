use crate::sig::{TrustTier, verify_directory};
use crate::view::ViewNode;
use crate::{Host, NoHost, Plugin};

struct RadarMockHost {
    kv: std::collections::BTreeMap<String, String>,
    diags: Vec<String>,
}

impl Host for RadarMockHost {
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
    fn call(&mut self, op: &str, req_json: &str) -> String {
        match op {
            "git.status" => r#"{"ok":true,"data":{"changed":[{"path":"src/lib.rs"}]}}"#.to_owned(),
            "editor.active" => r#"{"ok":true,"data":{"path":"src/lib.rs"}}"#.to_owned(),
            "fs.read" => {
                r#"{"ok":true,"data":{"text":"fn main() {\n    // FIXME: tighten cap\n    // TODO: add badge\n}\n"}}"#
                    .to_owned()
            }
            "storage.get" => {
                let key = serde_json::from_str::<serde_json::Value>(req_json)
                    .ok()
                    .and_then(|v| v.get("key")?.as_str().map(str::to_owned))
                    .unwrap_or_default();
                match self.kv.get(&key) {
                    Some(v) => serde_json::json!({"ok":true,"data":{"value":v}}).to_string(),
                    None => r#"{"ok":true,"data":{"value":null}}"#.to_owned(),
                }
            }
            "storage.set" => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(req_json)
                    && let (Some(k), Some(val)) = (
                        v.get("key").and_then(serde_json::Value::as_str),
                        v.get("value").and_then(serde_json::Value::as_str),
                    )
                {
                    self.kv.insert(k.to_owned(), val.to_owned());
                }
                r#"{"ok":true}"#.to_owned()
            }
            "editor.set_diagnostics" => {
                self.diags.push(req_json.to_owned());
                r#"{"ok":true}"#.to_owned()
            }
            _ => r#"{"ok":true,"data":{}}"#.to_owned(),
        }
    }
}

#[test]
fn showcase_plugin_radar_and_summary_examples_load_and_run() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let radar_dir = manifest_dir.join("../../examples/plugin-radar");
    let (_, tier) = verify_directory(&radar_dir, &[]).unwrap();
    assert!(matches!(tier, TrustTier::VerifiedAuthor { .. }));

    let mut radar = Plugin::from_folder(
        &radar_dir,
        Box::new(RadarMockHost {
            kv: std::collections::BTreeMap::new(),
            diags: Vec::new(),
        }),
    )
    .unwrap();
    assert_eq!(radar.id(), "radar");
    let nodes = radar.view_nodes("radar.panel").unwrap();
    assert!(
        nodes
            .iter()
            .any(|n| matches!(n, ViewNode::Heading { text } if text.contains("(2)")))
    );
    let mcp_json = radar
        .agent_tool("scan_markers", &serde_json::json!({"tag": "FIXME"}))
        .unwrap();
    assert!(
        mcp_json.contains("\"count\":1") && mcp_json.contains("FIXME"),
        "{mcp_json}"
    );

    let summary_dir = manifest_dir.join("../../examples/plugin-summary");
    let mut summary = Plugin::from_folder(&summary_dir, Box::new(NoHost)).unwrap();
    let report = summary
        .run("summary", "branch=main\nstaged=src/a.rs\n")
        .unwrap();
    assert!(
        report.contains("Branch: main") && report.contains(".rs: 1"),
        "{report}"
    );

    let todo_dir = manifest_dir.join("../../examples/plugin-todo");
    let mut todo = Plugin::from_folder(&todo_dir, Box::new(NoHost)).unwrap();
    let sorted = todo.run("todo.sort", "").unwrap();
    assert!(sorted.is_empty(), "{sorted}");

    let panel_dir = manifest_dir.join("../../examples/plugin-panel");
    let mut panel = Plugin::from_folder(&panel_dir, Box::new(NoHost)).unwrap();
    let reply = panel.notification("review", "approve").unwrap();
    assert_eq!(reply, "Review approved");
}
