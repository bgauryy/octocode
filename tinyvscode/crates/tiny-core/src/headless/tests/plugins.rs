//! Deterministic tests for `manifest_version = 1` plugins in `--headless` mode and
//! [`crate::plugin_host::AppHost`] + [`crate::plugin_host::NoUiPluginPort`].

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};
use tiny_config::{Config, Store};
use tiny_plugin::Permission;

use super::{RpcClient, spawn_headless};
use crate::plugin_host::cli::run_plugin_cli;
use crate::plugin_host::{AppHost, NoUiPluginPort, dispatch_call};

#[test]
fn app_host_with_no_ui_port_runs_fs_and_storage_and_rejects_ui_ops_as_unavailable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/hello.txt"), "headless-ok").unwrap();
    let (store, _) = Store::open(tmp.path()).unwrap();

    let mut host = AppHost {
        plugin: "demo".to_owned(),
        dir: None,
        root,
        scratch_dir: tmp.path().join("run/net"),
        cancel: Arc::new(AtomicBool::new(false)),
        restricted: false,
        permissions: vec![
            Permission::ReadWorkspace,
            Permission::Storage,
            Permission::Ui,
        ],
        host_permissions: Vec::new(),
        repo: None,
        store: Some(Arc::new(store)),
        config: Arc::new(RwLock::new(Config::default())),
        ui: Arc::new(NoUiPluginPort),
        unkeyed: 0,
    };

    let read_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "fs.read",
        r#"{"path":"src/hello.txt"}"#,
    ))
    .unwrap();
    assert_eq!(read_resp["ok"], true);
    assert_eq!(read_resp["data"]["text"], "headless-ok");

    let set_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "storage.set",
        r#"{"scope":"workspace","key":"note","value":"saved-headless"}"#,
    ))
    .unwrap();
    assert_eq!(set_resp["ok"], true);

    let get_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "storage.get",
        r#"{"scope":"workspace","key":"note"}"#,
    ))
    .unwrap();
    assert_eq!(get_resp["ok"], true);
    assert_eq!(get_resp["data"]["value"], "saved-headless");

    for (op, req) in [
        ("ui.open_panel", r#"{"view":"demo.panel"}"#),
        ("ui.refresh_view", r#"{"view":"demo.panel"}"#),
        ("editor.active", "{}"),
        (
            "editor.apply_edit",
            r#"{"path":"src/hello.txt","replacement":"x"}"#,
        ),
    ] {
        let resp: Value = serde_json::from_str(&dispatch_call(&mut host, op, req)).unwrap();
        assert_eq!(resp["ok"], false, "{op}: {resp}");
        assert_eq!(resp["error"]["code"], "unavailable", "{op}: {resp}");
    }
}

#[test]
fn headless_executes_consented_v1_plugin_tools_and_enforces_restricted_mode() {
    let home = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    std::fs::write(ws.path().join("lib.rs"), "pub fn answer() -> i32 { 42 }\n").unwrap();

    let workbench = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugin-workbench")
        .to_string_lossy()
        .into_owned();
    run_plugin_cli(
        home.path(),
        ["install", "--yes", &workbench]
            .into_iter()
            .map(OsString::from),
    )
    .expect("install workbench plugin");

    // Trusted headless run executes both mutating (`record_note`) and read-only (`inspect_workspace`) v1 tools.
    let (handle, stop, _) = spawn_headless(home.path(), ws.path(), true, None);
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    assert!(rpc.init("v1-plugin-test").get("result").is_some());

    let listed = rpc.call("tools/list", &json!({}));
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(
        names.contains(&"plugin__workbench__inspect_workspace")
            && names.contains(&"plugin__workbench__record_note"),
        "expected workbench tools in {names:?}"
    );

    let saved = rpc.tool_json(
        "plugin__workbench__record_note",
        &json!({ "note": "headless-v1-note" }),
    );
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["saved_note"], "headless-v1-note");

    let inspected = rpc.tool_json("plugin__workbench__inspect_workspace", &json!({}));
    assert_eq!(inspected["ok"], true);
    assert_eq!(inspected["note"], "headless-v1-note");
    assert!(
        inspected["files"].as_u64().unwrap_or(0) >= 1,
        "inspected={inspected}"
    );

    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();

    // Untrusted headless run blocks non-read_only v1 plugin tools with `restricted_workspace`.
    let untrusted_ws = tempfile::tempdir().unwrap();
    std::fs::write(untrusted_ws.path().join("a.rs"), "fn a() {}\n").unwrap();
    let (handle2, stop2, _) = spawn_headless(home.path(), untrusted_ws.path(), false, None);
    let mut rpc2 = RpcClient::connect(home.path(), untrusted_ws.path());
    rpc2.init("v1-plugin-restricted");
    let blocked = rpc2.call(
        "tools/call",
        &json!({
            "name": "plugin__workbench__record_note",
            "arguments": { "note": "should-fail" }
        }),
    );
    assert!(
        blocked.to_string().contains("restricted_workspace"),
        "expected restricted_workspace rejection, got {blocked}"
    );

    drop(rpc2);
    stop2.store(true, Ordering::Release);
    handle2.join().unwrap().unwrap();
}
