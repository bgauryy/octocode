use std::sync::{Arc, Mutex};

use crate::sig::{TrustTier, verify_directory};
use crate::view::{ViewItem, ViewNode};
use crate::{Host, NoHost, Plugin};

#[derive(Default)]
pub(super) struct RadarProbe {
    pub(super) text: String,
    pub(super) fs_reads: usize,
    pub(super) diag_pubs: usize,
}

/// Answers Radar's host calls with one changed file that holds a FIXME and a TODO.
pub(super) struct RadarMockHost {
    kv: std::collections::BTreeMap<String, String>,
    probe: Arc<Mutex<RadarProbe>>,
}

impl RadarMockHost {
    pub(super) fn new() -> Self {
        Self::with_probe(Arc::new(Mutex::new(RadarProbe {
            text: "fn main() {\n    // FIXME: tighten cap\n    // TODO: add badge\n}\n".to_owned(),
            fs_reads: 0,
            diag_pubs: 0,
        })))
    }

    pub(super) fn with_probe(probe: Arc<Mutex<RadarProbe>>) -> Self {
        Self {
            kv: std::collections::BTreeMap::new(),
            probe,
        }
    }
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
                let mut probe = self.probe.lock().unwrap();
                probe.fs_reads += 1;
                serde_json::json!({"ok":true,"data":{"text": probe.text}}).to_string()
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
                self.probe.lock().unwrap().diag_pubs += 1;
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

    let mut radar = Plugin::from_folder(&radar_dir, Box::new(RadarMockHost::new())).unwrap();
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

#[test]
fn radar_paired_views_scan_once_and_rescan_on_content_or_filter_changes() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let radar_dir = manifest_dir.join("../../examples/plugin-radar");
    let probe = Arc::new(Mutex::new(RadarProbe {
        text: "fn main() {\n    // FIXME: one\n    // TODO: two\n}\n".to_owned(),
        fs_reads: 0,
        diag_pubs: 0,
    }));
    let mut radar = Plugin::from_folder(
        &radar_dir,
        Box::new(RadarMockHost::with_probe(probe.clone())),
    )
    .unwrap();

    // Paired refresh (`radar.panel` + `radar.status`) reads files and publishes diagnostics once.
    let nodes = radar.view_nodes("radar.panel").unwrap();
    let status = radar.view("radar.status").unwrap();
    assert!(
        nodes
            .iter()
            .any(|n| matches!(n, ViewNode::Heading { text } if text.contains("(2)")))
    );
    assert_eq!(status, vec![ViewItem::Text("📡 2".to_owned())]);
    {
        let p = probe.lock().unwrap();
        assert_eq!(p.fs_reads, 1, "paired views must read each file once");
        assert_eq!(
            p.diag_pubs, 1,
            "paired views must publish diagnostics once per file"
        );
    }

    // External edit with unchanged Git status produces fresh results on the next paired refresh.
    probe.lock().unwrap().text =
        "fn main() {\n    // FIXME: one\n    // TODO: two\n    // SAFETY: three\n}\n".to_owned();
    let nodes = radar.view_nodes("radar.panel").unwrap();
    let status = radar.view("radar.status").unwrap();
    assert!(
        nodes
            .iter()
            .any(|n| matches!(n, ViewNode::Heading { text } if text.contains("(3)")))
    );
    assert_eq!(status, vec![ViewItem::Text("📡 3".to_owned())]);
    assert_eq!(probe.lock().unwrap().fs_reads, 2);

    // Filter update and MCP tool override stay isolated and accurate.
    radar
        .event(
            "ui:form-submitted",
            &serde_json::json!({ "tag": "FIXME" }).to_string(),
        )
        .unwrap();
    let status = radar.view("radar.status").unwrap();
    let nodes = radar.view_nodes("radar.panel").unwrap();
    assert_eq!(status, vec![ViewItem::Text("📡 1".to_owned())]);
    assert!(
        nodes
            .iter()
            .any(|n| matches!(n, ViewNode::Heading { text } if text.contains("(1)")))
    );
    let override_json = radar
        .agent_tool("scan_markers", &serde_json::json!({ "tag": "SAFETY" }))
        .unwrap();
    assert!(
        override_json.contains("\"count\":1") && override_json.contains("SAFETY"),
        "{override_json}"
    );
    // Workspace filter (`FIXME`) remains intact after tool override.
    assert_eq!(
        radar.view("radar.status").unwrap(),
        vec![ViewItem::Text("📡 1".to_owned())]
    );
}
