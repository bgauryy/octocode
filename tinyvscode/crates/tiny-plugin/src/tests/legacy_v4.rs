use std::sync::Arc;

use super::legacy_core::{MANIFEST, MENU_MANIFEST};
use super::{Recorded, data_folder};
use crate::manifest::legacy::LegacyManifest;
use crate::{
    LANGUAGE_API, LanguageDecl, MAX_MANIFEST_BYTES, NOTIFICATION, NoHost, Permission, Placement,
    Plugin, load_dir,
};

const SELECTION_PLUGIN: &str = r#"
  (module
    (import "tiny" "selection" (func $selection (result i64)))
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 1024))
    (func (export "tiny_alloc") (param $len i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get $len)))
      (local.get $ptr))
    (func (export "tiny_run") (param i32 i32 i32 i32) (result i64)
      (call $selection)))
"#;

const DATA_MANIFEST: &str = r#"
name = "lang-zig"
api = 4
[[language]]
extensions = ["zig", "zon"]
line_comments = ["//"]
block_comment = ["/*", "*/"]
quotes = ['"', "'"]
short_single_quote = true
long_strings = [['\\', "\n"]]
keywords = ["const", "fn", "pub"]
[[server]]
name = "zls"
languages = ["zig", "zon"]
command = "zls"
runtime = "none"
[[server.install]]
kind = "brew"
formula = "zls"
"#;

const NOTIFICATION_JSON: &str = r#"{"key":"build","title":"Build failed","buttons":[{"id":"retry","label":"Retry"},{"id":"log","label":"Show log"}]}"#;

const NOTIFY_MANIFEST: &str = r#"
name = "builder"
api = 4
permissions = ["notify"]
[[command]]
id = "build"
title = "Build"
[[on]]
event = "notification"
"#;

fn notify_plugin() -> Vec<u8> {
    wat::parse_str(format!(
        r#"
  (module
    (import "tiny" "notify" (func $notify (param i32 i32) (result i64)))
    (import "tiny" "log" (func $log (param i32 i32)))
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 1024))
    (data (i32.const 0) "{json}")
    (data (i32.const 512) "posted")
    (data (i32.const 520) "refused")
    (func (export "tiny_alloc") (param $len i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get $len)))
      (local.get $ptr))
    (func (export "tiny_run") (param i32 i32 i32 i32) (result i64)
      (if (result i64) (i64.eq (call $notify (i32.const 0) (i32.const {len})) (i64.const 1))
        (then (i64.or (i64.shl (i64.const 512) (i64.const 32)) (i64.const 6)))
        (else (i64.or (i64.shl (i64.const 520) (i64.const 32)) (i64.const 7)))))
    (func (export "tiny_on") (param $event i32) (param $event_len i32) (param $ctx i32) (param $ctx_len i32) (result i64)
      (call $log (local.get $event) (local.get $event_len))
      (i64.or
        (i64.shl (i64.extend_i32_u (local.get $ctx)) (i64.const 32))
        (i64.extend_i32_u (local.get $ctx_len)))))
"#,
        json = NOTIFICATION_JSON.replace('"', "\\\""),
        len = NOTIFICATION_JSON.len(),
    ))
    .unwrap()
}

fn notify_folder(manifest: &str) -> tempfile::TempDir {
    let dir = data_folder(manifest);
    std::fs::write(dir.path().join("plugin.wasm"), notify_plugin()).unwrap();
    dir
}

#[test]
fn the_selection_needs_the_permission_to_read_the_workspace() {
    let mk = |manifest: &str| {
        let dir = data_folder(manifest);
        std::fs::write(
            dir.path().join("plugin.wasm"),
            wat::parse_str(SELECTION_PLUGIN).unwrap(),
        )
        .unwrap();
        dir
    };
    let dir = mk(MENU_MANIFEST);
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(Recorded::default())).unwrap();
    assert_eq!(plugin.menus().len(), 2);
    assert!(plugin.permissions().contains(&Permission::WriteSelection));
    assert_eq!(
        plugin
            .run_on("lines.sort", "where=editor\n", Some("b\na"))
            .unwrap(),
        "b\na"
    );
    assert!(plugin.run("lines.sort", "").is_err());

    let without = MENU_MANIFEST.replace("\"read:workspace\", ", "");
    let dir = mk(&without);
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(Recorded::default())).unwrap();
    let err = format!("{:#}", plugin.run("lines.sort", "").unwrap_err());
    assert!(
        err.contains("`selection`") && err.contains("read:workspace"),
        "{err}"
    );
}

#[test]
fn a_data_only_plugin_loads_without_a_module() {
    let dir = data_folder(DATA_MANIFEST);
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    assert!(!plugin.has_module());
    assert_eq!(
        plugin.languages(),
        [LanguageDecl {
            brackets: vec![('(', ')'), ('[', ']'), ('{', '}')],
            extensions: vec!["zig".into(), "zon".into()],
            line_comments: vec!["//".into()],
            block_comment: Some(("/*".into(), "*/".into())),
            quotes: vec!['"', '\''],
            short_single_quote: true,
            long_strings: vec![("\\\\".into(), "\n".into())],
            keywords: vec!["const".into(), "fn".into(), "pub".into()],
        }]
    );
    let server = &plugin.servers()[0];
    assert_eq!(server.name, "zls");
    assert_eq!(server.table["runtime"].as_str(), Some("none"));
    assert_eq!(server.table["install"][0]["kind"].as_str(), Some("brew"));

    let err = plugin.run("x", "").unwrap_err().to_string();
    assert!(err.contains("no WebAssembly module"), "{err}");
    assert!(plugin.running.is_none());
    assert!(plugin.notification("k", "b").unwrap().is_empty());

    let home = tempfile::TempDir::new().unwrap();
    let target = home.path().join("lang-zig");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("plugin.toml"), DATA_MANIFEST).unwrap();
    let (plugins, errors) = load_dir(home.path(), |_| Box::new(NoHost));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(plugins[0].languages().len(), 1);
}

#[test]
fn a_plugin_without_a_module_declares_nothing_that_runs_in_one() {
    for (entry, named) in [
        ("[[command]]\nid = \"a\"\ntitle = \"A\"\n", "`[[command]]`"),
        ("[[view]]\nid = \"a\"\n", "`[[view]]`"),
        ("[[status]]\nid = \"a\"\n", "`[[status]]`"),
        ("[[on]]\nevent = \"notification\"\n", "`[[on]]`"),
    ] {
        let dir = data_folder(&format!("name = \"x\"\napi = 4\n{entry}"));
        let err = format!(
            "{:#}",
            Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap_err()
        );
        assert!(err.contains("plugin.wasm") && err.contains(named), "{err}");
    }
    let dir = data_folder("name = \"x\"\napi = 3\n");
    let err = format!(
        "{:#}",
        Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap_err()
    );
    assert!(err.contains("plugin.wasm is missing"), "{err}");
    assert!(err.contains(&format!("api = {LANGUAGE_API}")), "{err}");
}

#[test]
fn a_malformed_language_fails_with_its_line_and_column() {
    let language_line = DATA_MANIFEST
        .lines()
        .position(|line| line == "[[language]]")
        .unwrap()
        + 1;
    for (change, expected) in [
        (("[\"zig\", \"zon\"]\nline", "[\"Zig\"]\nline"), "`Zig`"),
        (("[\"zig\", \"zon\"]\nline", "[\".zig\"]\nline"), "`.zig`"),
        (
            ("[\"zig\", \"zon\"]\nline", "[]\nline"),
            "`extensions` is empty",
        ),
        (("[\"/*\", \"*/\"]", "[\"/*\"]"), "block_comment"),
        (("['\"', \"'\"]", "['\"\"']"), "quotes"),
        (("[\"//\"]", "[\"\"]"), "`line_comments` has an empty entry"),
        (("keywords", "colour = 1\nkeywords"), "colour"),
    ] {
        let text = DATA_MANIFEST.replacen(change.0, change.1, 1);
        let err = format!("{:#}", LegacyManifest::parse(&text).unwrap_err());
        assert!(err.contains(expected), "{expected}: {err}");
        let at = err
            .split("line ")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .and_then(|line| line.parse::<usize>().ok())
            .unwrap();
        assert!((language_line..language_line + 10).contains(&at), "{err}");
        assert!(err.contains("column "), "{err}");
    }
    let text = DATA_MANIFEST.replace("languages = [\"zig\", \"zon\"]", "languages = []");
    let err = format!("{:#}", LegacyManifest::parse(&text).unwrap_err());
    assert!(err.contains("zls: `languages` is empty"), "{err}");
}

#[test]
fn interface_4_entries_and_view_placements() {
    let needs = format!("needs `api = {LANGUAGE_API}`");
    for (manifest, what) in [
        (DATA_MANIFEST.replace("api = 4", "api = 3"), "`[[language]]`"),
        (
            "name = \"x\"\napi = 3\n[[server]]\nname = \"s\"\nlanguages = [\"x\"]\ncommand = \"s\"\n".to_owned(),
            "`[[server]]`",
        ),
        (
            "name = \"x\"\napi = 3\n[[view]]\nid = \"v\"\nplacement = \"side\"\n".to_owned(),
            "`placement`",
        ),
        (
            "name = \"x\"\napi = 3\n[[on]]\nevent = \"notification\"\n".to_owned(),
            "\"notification\"",
        ),
        (
            "name = \"x\"\napi = 2\npermissions = [\"notify\"]\n".to_owned(),
            "`notify`",
        ),
    ] {
        let err = format!("{:#}", LegacyManifest::parse(&manifest).unwrap_err());
        assert!(err.contains(what) && err.contains(&needs), "{err}");
    }
    LegacyManifest::parse(MANIFEST).unwrap();
    LegacyManifest::parse(MENU_MANIFEST).unwrap();

    for placement in Placement::ALL {
        let text = format!(
            "name = \"x\"\napi = 4\n[[view]]\nid = \"v\"\nplacement = \"{}\"\n",
            placement.name()
        );
        assert_eq!(
            LegacyManifest::parse(&text).unwrap().views()[0].placement,
            placement
        );
    }
}

#[test]
fn notify_permission_and_callbacks_and_manifest_bounds() {
    let dir = notify_folder(&NOTIFY_MANIFEST.replace("permissions = [\"notify\"]\n", ""));
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(Recorded::default())).unwrap();
    let err = format!("{:#}", plugin.run("build", "").unwrap_err());
    assert!(
        err.contains("`notify` without the `notify` permission"),
        "{err}"
    );

    let dir = notify_folder(NOTIFY_MANIFEST);
    let host = Recorded::default();
    let notified = Arc::clone(&host.notified);
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(host)).unwrap();
    assert_eq!(plugin.run("build", "").unwrap(), "posted");
    assert_eq!(*notified.lock().unwrap(), [NOTIFICATION_JSON]);
    assert_eq!(
        plugin.notification("build", "retry").unwrap(),
        "key=build\nbutton=retry"
    );
    assert_eq!(plugin.take_log(), [NOTIFICATION]);

    let big = tempfile::TempDir::new().unwrap();
    let file = std::fs::File::create(big.path().join("plugin.toml")).unwrap();
    file.set_len(MAX_MANIFEST_BYTES + 1).unwrap();
    let err = Plugin::from_folder(big.path(), Box::new(NoHost))
        .unwrap_err()
        .to_string();
    assert!(err.contains("at most"), "{err}");
}
