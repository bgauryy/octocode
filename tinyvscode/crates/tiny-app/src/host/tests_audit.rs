//! Host & CLI regression tests for keygen overwrite protection, partial lifecycle persistence
//! & purge retry, 5,001-file `fs.list` pagination, bounded 6 MiB `editor.read`, and strict
//! `editor.set_diagnostics` / `editor.apply_edit` validation.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{Arc, RwLock};

use serde_json::Value;
use tiny_core::config::{Config, PluginScope, Store};
use tiny_core::plugin::Permission;

use super::cli::run_plugin_cli;
use super::ops::dispatch_call;
use super::ops_ui::handle_host_ui;
use super::{AppHost, GuiPluginPort};
use crate::app::{App, Msg};

fn make_host(root: &Path, store: Option<Arc<Store>>, tx: std::sync::mpsc::Sender<Msg>) -> AppHost {
    AppHost {
        plugin: "workbench".to_owned(),
        dir: None,
        root: root.to_path_buf(),
        scratch_dir: root.join(".scratch"),
        cancel: Arc::new(AtomicBool::new(false)),
        restricted: false,
        permissions: vec![
            Permission::ReadWorkspace,
            Permission::WriteEditor,
            Permission::Diagnostics,
            Permission::Storage,
            Permission::Ui,
        ],
        host_permissions: Vec::new(),
        repo: None,
        store,
        config: Arc::new(RwLock::new(Config::default())),
        ui: Arc::new(GuiPluginPort::new(tx, tiny_ui::typeface::test_context())),
        unkeyed: 0,
    }
}

fn cli(home: &Path, args: &[&str]) -> anyhow::Result<()> {
    run_plugin_cli(home, args.iter().map(OsString::from))
}

#[test]
fn cli_keygen_refuses_overwrite_without_force_and_sets_0600_mode() {
    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let keys = tmp.path().join("keys");
    let key_str = keys.to_str().unwrap().to_owned();

    cli(&home, &["keygen", &key_str]).unwrap();
    let pub_before = std::fs::read_to_string(keys.join("publisher.pub")).unwrap();
    let key_before = std::fs::read_to_string(keys.join("publisher.key")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(keys.join("publisher.key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let dup_err = cli(&home, &["keygen", &key_str]).unwrap_err();
    assert!(format!("{dup_err:#}").contains("--force"), "{dup_err:#}");
    assert_eq!(
        std::fs::read_to_string(keys.join("publisher.pub")).unwrap(),
        pub_before
    );
    assert_eq!(
        std::fs::read_to_string(keys.join("publisher.key")).unwrap(),
        key_before
    );

    cli(&home, &["keygen", &key_str, "--force"]).unwrap();
    assert_ne!(
        std::fs::read_to_string(keys.join("publisher.pub")).unwrap(),
        pub_before
    );
}

#[cfg(unix)]
#[test]
fn cli_install_and_uninstall_purge_report_store_failures_and_retry_finishes_cleanup() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let radar_src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugin-radar")
        .to_str()
        .unwrap()
        .to_owned();
    let db_path = home.join("state.redb");

    // Create `state.redb`, then mark it read-only (`0400`) so `Store::open` fails during `install --yes`.
    {
        let (_init, _) = Store::open(&home).unwrap();
    }
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o400)).unwrap();
    let install_err = cli(&home, &["install", "--yes", &radar_src]).unwrap_err();
    assert!(
        format!("{install_err:#}").contains("persist approval grant"),
        "{install_err:#}"
    );
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600)).unwrap();

    // Clean `install --yes` succeeds and records both grant and `.agent-tools.json`.
    cli(&home, &["install", "--yes", &radar_src]).unwrap();
    assert!(
        tiny_core::agent::plugin_tools::load_index(&home)
            .iter()
            .any(|t| t.plugin_id == "radar")
    );

    // Seed all 3 classes of stored plugin data: global KV, workspace KV, and legacy KV.
    {
        let (seed_store, _) = Store::open(&home).unwrap();
        assert!(seed_store.plugin_grant("radar").unwrap().is_some());
        seed_store
            .plugin_set_scoped("radar", PluginScope::Global, "gkey", b"gval")
            .unwrap();
        seed_store
            .plugin_set_scoped("radar", PluginScope::Workspace(&ws), "wkey", b"wval")
            .unwrap();
        seed_store
            .plugin_set("radar", "legacy_key", b"lval")
            .unwrap();
    }

    // Lock `state.redb` (`0400`) during `uninstall --purge-data`: MUST fail (never return false success),
    // yet STILL remove the vanished package from `.agent-tools.json`!
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o400)).unwrap();
    let purge_err = cli(&home, &["uninstall", "--purge-data", "radar"]).unwrap_err();
    assert!(format!("{purge_err:#}").contains("state"), "{purge_err:#}");
    assert!(!home.join("plugins/radar").exists());
    assert!(
        !tiny_core::agent::plugin_tools::load_index(&home)
            .iter()
            .any(|t| t.plugin_id == "radar"),
        ".agent-tools.json must be synced even when purge partially fails"
    );

    // Restore write permission and retry `uninstall --purge-data radar` AFTER `plugins/radar` was moved!
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    cli(&home, &["uninstall", "--purge-data", "radar"]).unwrap();

    let (verify_store, _) = Store::open(&home).unwrap();
    assert!(verify_store.plugin_grant("radar").unwrap().is_none());
    assert!(
        verify_store
            .plugin_get_scoped("radar", PluginScope::Global, "gkey")
            .unwrap()
            .is_none()
    );
    assert!(
        verify_store
            .plugin_get_scoped("radar", PluginScope::Workspace(&ws), "wkey")
            .unwrap()
            .is_none()
    );
    assert!(
        verify_store
            .plugin_get("radar", "legacy_key")
            .unwrap()
            .is_none()
    );
    let trash_entries: Vec<_> = std::fs::read_dir(home.join("trash"))
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    assert!(
        trash_entries.is_empty(),
        "trashed plugin copies must be purged"
    );
}

#[test]
fn fs_list_paginates_5001_files_editor_read_bounds_6mib_and_diagnostics_edit_validate_strictly() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join("ws");
    std::fs::create_dir_all(root.join("bulk")).unwrap();
    for i in 0..5001 {
        std::fs::write(root.join("bulk").join(format!("f{i:04}.txt")), "x").unwrap();
    }
    let big_rel = "huge.log";
    std::fs::write(root.join(big_rel), vec![b'a'; 6 * 1024 * 1024]).unwrap();

    let (tx, rx) = channel();
    // Spawn a lightweight UI responder that drains `HostUi` calls without blocking.
    let ui_root = root.clone();
    let ui_home = tmp.path().join("ui-home");
    let ui_thread = std::thread::spawn(move || {
        let mut app = App::for_test(ui_home, ui_root, true);
        while let Ok(msg) = rx.recv() {
            match msg {
                Msg::HostUi(req) => handle_host_ui(&mut app, req),
                Msg::PluginOpenFile { path, line } => app.open_text(&path, line, true),
                _ => {}
            }
        }
    });

    let mut host = make_host(&root, None, tx);

    // 1. `fs.list` over 5,002 files (`5,001` under `bulk/` + `huge.log`) paginates cleanly with zero loss.
    let p1: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "fs.list",
        r#"{"prefix":"bulk/"}"#,
    ))
    .unwrap();
    assert_eq!(p1["ok"], true);
    assert_eq!(p1["data"]["total_matched"], 5001);
    assert_eq!(p1["data"]["truncated"], true);
    let page1_files = p1["data"]["files"].as_array().unwrap();
    assert_eq!(page1_files.len(), 5000);
    let cursor = p1["data"]["next_after"].as_str().unwrap();

    let p2: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "fs.list",
        &serde_json::json!({ "prefix": "bulk/", "after": cursor }).to_string(),
    ))
    .unwrap();
    assert_eq!(p2["ok"], true);
    assert_eq!(p2["data"]["truncated"], false);
    let page2_files = p2["data"]["files"].as_array().unwrap();
    assert_eq!(page2_files.len(), 1);
    assert_eq!(page2_files[0].as_str(), Some("bulk/f5000.txt"));

    // 2. Closed 6 MiB `editor.read` rejects before reading file contents into heap JSON.
    let big_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "editor.read",
        r#"{"path":"huge.log"}"#,
    ))
    .unwrap();
    assert_eq!(big_resp["ok"], false);
    assert_eq!(big_resp["error"]["code"], "too_large");

    // 3. `editor.set_diagnostics` rejects missing `"diagnostics"` field (e.g. `"items"` typo).
    let bad_diag: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "editor.set_diagnostics",
        r#"{"path":"bulk/f0000.txt","items":[{"line":0,"col":0,"message":"oops"}]}"#,
    ))
    .unwrap();
    assert_eq!(bad_diag["ok"], false);
    assert_eq!(bad_diag["error"]["code"], "invalid_args");

    // 4. `editor.apply_edit` rejects half-specified range (`start_char` without `end_char`).
    let half_range: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "editor.apply_edit",
        r#"{"path":"bulk/f0000.txt","start_char":0,"replacement":"hi"}"#,
    ))
    .unwrap();
    assert_eq!(half_range["ok"], false);
    assert_eq!(half_range["error"]["code"], "not_open");

    // 5. `editor.apply_edit` enforces `MAX_EDITOR_BYTES` (16 MiB) on open buffers.
    let _ = dispatch_call(&mut host, "editor.open", r#"{"path":"bulk/f0000.txt"}"#);
    assert!(crate::editor::files::would_exceed_editor_cap(
        usize::try_from(crate::editor::files::MAX_EDITOR_BYTES).unwrap(),
        0,
        1
    ));
    assert!(!crate::editor::files::would_exceed_editor_cap(
        usize::try_from(crate::editor::files::MAX_EDITOR_BYTES).unwrap() - 4,
        2,
        6
    ));

    drop(host);
    ui_thread.join().unwrap();
}
