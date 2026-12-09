use std::collections::BTreeMap;
use std::sync::mpsc::channel;
use std::sync::{Arc, RwLock};

use serde_json::Value;
use tiny_core::config::{Config, Store};
use tiny_core::notify::{Level, Source};
use tiny_core::plugin::Permission;
use tiny_core::plugin::manifest::{KeyWhen, KeybindingDecl, PluginManifest};
use tiny_core::plugin::sig::TrustTier;

use super::forms::{PLUGIN_FORM_CSP, parse_form_submission, wrap_plugin_form_html};
use super::keys::{parse_chord, resolve_plugin_bindings, shadows_builtin};
use super::ops::dispatch_call;
use super::triggers::{PluginRuntimeState, build_grant, compute_initial_state};
use super::{AppHost, GuiPluginPort, inside, plugin_key_of, plugin_notification};

#[test]
fn a_plugin_notification_is_checked_and_keyed_by_its_plugin() {
    let json = r#"{"key":"build","title":"Build failed","body":"3 errors","level":"error",
        "buttons":[{"id":"retry","label":"Retry"},{"id":"log","label":"Show log"}]}"#;
    let posted = plugin_notification("builder", json, 0).unwrap();
    assert_eq!(posted.title, "Build failed");
    assert_eq!(posted.body.as_deref(), Some("3 errors"));
    assert_eq!(posted.level, Level::Error);
    assert_eq!(posted.source, Source::Plugin("builder".into()));
    let buttons: Vec<_> = posted
        .buttons
        .iter()
        .map(|b| (b.id.as_str(), b.primary))
        .collect();
    assert_eq!(buttons, [("retry", true), ("log", false)]);
    assert_eq!(plugin_key_of("builder", &posted.key), Some("build"));
    assert_eq!(plugin_key_of("build", &posted.key), None);
    assert_eq!(plugin_key_of("builder", "lsp.install.x"), None);
    let first = plugin_notification("builder", r#"{"title":"a"}"#, 0).unwrap();
    let second = plugin_notification("builder", r#"{"title":"a"}"#, 1).unwrap();
    assert_ne!(first.key, second.key);
    assert_eq!(plugin_key_of("builder", &first.key), Some(""));
    assert_eq!(first.level, Level::Info);

    for bad in [
        "not json",
        r#"{"title":" "}"#,
        r#"{"title":"a","level":"loud"}"#,
        r#"{"title":"a","color":"red"}"#,
        r#"{"title":"a","buttons":[{"id":"","label":"x"}]}"#,
        r#"{"title":"a","buttons":[{"id":"tiny-notify.never","label":"x"}]}"#,
    ] {
        assert!(plugin_notification("p", bad, 0).is_none(), "{bad}");
    }
}

#[test]
fn only_paths_inside_the_folder_resolve() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    std::fs::write(root.join(".git/config"), "secret").unwrap();
    std::fs::write(dir.path().join("secret"), "").unwrap();

    assert!(inside(&root, "src/a.rs").is_some());
    assert!(inside(&root, "./src/a.rs").is_some());
    assert_eq!(inside(&root, "../secret"), None);
    assert_eq!(inside(&root, "src/../../secret"), None);
    assert_eq!(inside(&root, "/etc/hosts"), None);
    assert_eq!(inside(&root, "missing.rs"), None);
    assert_eq!(inside(&root, ".git/config"), None);

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret"), root.join("link")).unwrap();
        assert_eq!(inside(&root, "link"), None, "a link out of the folder");
    }
}

#[test]
fn host_ops_storage_scopes_and_restricted_net_fetch_guard() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path().join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/hello.txt"), "hello v1").unwrap();
    let (store, _) = Store::open(dir.path()).unwrap();
    let (tx, _rx) = channel();
    let scratch_dir = dir.path().join("run/net");
    let mut host = AppHost {
        plugin: "demo".to_owned(),
        dir: None,
        root,
        scratch_dir,
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        restricted: true,
        permissions: vec![
            Permission::ReadWorkspace,
            Permission::NetHttp,
            Permission::Storage,
        ],
        host_permissions: vec!["https://api.example.com/*".to_owned()],
        repo: None,
        store: Some(Arc::new(store)),
        config: Arc::new(RwLock::new(Config::default())),
        ui: Arc::new(GuiPluginPort::new(tx, tiny_ui::typeface::test_context())),
        unkeyed: 0,
    };

    let read_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "fs.read",
        r#"{"path":"src/hello.txt"}"#,
    ))
    .unwrap();
    assert_eq!(read_resp["ok"], true);
    assert_eq!(read_resp["data"]["text"], "hello v1");

    // Workspace vs global storage partition isolation:
    let _ = dispatch_call(
        &mut host,
        "storage.set",
        r#"{"scope":"workspace","key":"k","value":"ws-val"}"#,
    );
    let _ = dispatch_call(
        &mut host,
        "storage.set",
        r#"{"scope":"global","key":"k","value":"g-val"}"#,
    );
    let ws_val: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "storage.get",
        r#"{"scope":"workspace","key":"k"}"#,
    ))
    .unwrap();
    let g_val: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "storage.get",
        r#"{"scope":"global","key":"k"}"#,
    ))
    .unwrap();
    assert_eq!(ws_val["data"]["value"], "ws-val");
    assert_eq!(g_val["data"]["value"], "g-val");

    // Restricted workspace + read:workspace blocks outbound net.fetch exfiltration:
    let net_resp: Value = serde_json::from_str(&dispatch_call(
        &mut host,
        "net.fetch",
        r#"{"url":"https://api.example.com/v1"}"#,
    ))
    .unwrap();
    assert_eq!(net_resp["ok"], false);
    assert!(
        net_resp["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("restricted_workspace")
    );
}

#[test]
fn keybinding_precedence_never_shadows_builtins_and_honors_user_overrides() {
    let save = parse_chord("Cmd/Ctrl+S").unwrap();
    assert!(shadows_builtin(save));

    let decls = vec![
        KeybindingDecl {
            command: "steal_save".to_owned(),
            key: "Cmd/Ctrl+S".to_owned(),
            when: KeyWhen::Always,
        },
        KeybindingDecl {
            command: "scan".to_owned(),
            key: "Alt+Shift+M".to_owned(),
            when: KeyWhen::Editor,
        },
    ];
    let mut titles = BTreeMap::new();
    titles.insert("scan", "Scan");
    let mut overrides = BTreeMap::new();
    let resolved = resolve_plugin_bindings(0, "radar", "Radar", &decls, &titles, &overrides);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].command, "scan");

    overrides.insert("radar.scan".to_owned(), "none".to_owned());
    assert!(resolve_plugin_bindings(0, "radar", "Radar", &decls, &titles, &overrides).is_empty());
}

#[test]
fn csp_wrapper_and_form_submission_parser_and_grant_escalation() {
    let wrapped =
        wrap_plugin_form_html("<html><head><title>T</title></head><body>ok</body></html>");
    assert!(wrapped.contains(PLUGIN_FORM_CSP));

    let (form_id, values) =
        parse_form_submission("tinyplugin://submit?form=prefs&tag=FIXME&note=a+b%21").unwrap();
    assert_eq!(form_id, "prefs");
    assert_eq!(values["tag"], "FIXME");
    assert_eq!(values["note"], "a b!");

    let manifest = PluginManifest::parse_v1(
        r#"
manifest_version = 1
id = "radar"
name = "Radar"
version = "1.0.0"
description = "Demo"
permissions = ["read:workspace"]
"#,
    )
    .unwrap();
    let trust = TrustTier::VerifiedAuthor {
        key_id: "author:1234".to_owned(),
        public_key: "PUB1".to_owned(),
        fingerprint: "1234".to_owned(),
    };
    assert!(matches!(
        compute_initial_state(&manifest, &trust, true, None),
        PluginRuntimeState::NeedsApproval { .. }
    ));
    let grant = build_grant(&manifest, &trust, "sha", true);
    assert_eq!(
        compute_initial_state(&manifest, &trust, true, Some(&grant)),
        PluginRuntimeState::PendingTrigger
    );
    let changed_signer = TrustTier::VerifiedAuthor {
        key_id: "author:9999".to_owned(),
        public_key: "PUB2".to_owned(),
        fingerprint: "9999".to_owned(),
    };
    assert!(matches!(
        compute_initial_state(&manifest, &changed_signer, true, Some(&grant)),
        PluginRuntimeState::NeedsApproval { .. }
    ));
}
