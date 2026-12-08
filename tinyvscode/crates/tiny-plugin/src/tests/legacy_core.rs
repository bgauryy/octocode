use std::sync::Arc;

use super::Recorded;
use crate::manifest::legacy::LegacyManifest;
use crate::{
    API, LANGUAGE_API, MenuPlace, NOTIFICATION, NoHost, Permission, Placement, Plugin, PluginMenu,
    ResultMode, RowAction, ViewItem, load_dir, parse_view,
};

const PLUGIN: &str = r#"
  (module
    (import "tiny" "log" (func $log (param i32 i32)))
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 1024))
    (data (i32.const 64) "ran")
    (func (export "tiny_alloc") (param $len i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get $len)))
      (local.get $ptr))
    (func (export "tiny_run") (param $cmd i32) (param $cmd_len i32) (param $ctx i32) (param $ctx_len i32) (result i64)
      (if (i32.eq (i32.load8_u (local.get $cmd)) (i32.const 115))
        (then (loop $forever (br $forever))))
      (call $log (i32.const 64) (i32.const 3))
      (i64.or
        (i64.shl (i64.extend_i32_u (local.get $ctx)) (i64.const 32))
        (i64.extend_i32_u (local.get $ctx_len)))))
"#;

const PLUGIN_MANIFEST: &str = r#"
name = "Echo"
api = 2

[[command]]
id = "echo"
title = "Echo context"

[[command]]
id = "spin"
title = "Spin forever"
"#;

const FOLDER_PLUGIN: &str = r#"
  (module
    (import "tiny" "read_file" (func $read_file (param i32 i32) (result i64)))
    (import "tiny" "changes" (func $changes (result i64)))
    (import "tiny" "storage_set" (func $storage_set (param i32 i32 i32 i32) (result i32)))
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 1024))
    (data (i32.const 0) "seen")
    (func (export "tiny_alloc") (param $len i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get $len)))
      (local.get $ptr))
    (func (export "tiny_run") (param $cmd i32) (param $cmd_len i32) (param $ctx i32) (param $ctx_len i32) (result i64)
      (call $read_file (local.get $cmd) (local.get $cmd_len)))
    (func (export "tiny_view") (param $id i32) (param $id_len i32) (result i64)
      (drop (call $storage_set (i32.const 0) (i32.const 4) (local.get $id) (local.get $id_len)))
      (call $changes)))
"#;

pub(super) const MANIFEST: &str = r#"
    name = "files"
    api = 2
    permissions = ["read:workspace", "storage"]
    [[command]]
    id = "notes.txt"
    title = "Show notes"
    [[view]]
    id = "files.changes"
    title = "Changes"
    [[on]]
    event = "status-changed"
"#;

pub(super) const MENU_MANIFEST: &str = r#"
    name = "lines"
    api = 3
    permissions = ["read:workspace", "write:selection"]
    [[command]]
    id = "lines.sort"
    title = "Sort Lines"
    [[command]]
    id = "lines.count"
    title = "Count Lines"
    [[menu]]
    where = "editor"
    command = "lines.sort"
    extensions = [".RS", "ts"]
    selection = true
    result = "replace"
    [[menu]]
    where = "file"
    command = "lines.count"
"#;

fn plugin_folder(manifest: &str, wasm: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("plugin.toml"), manifest).unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), wasm).unwrap();
    dir
}

fn plugin() -> (tempfile::TempDir, Plugin) {
    let dir = plugin_folder(PLUGIN_MANIFEST, &wat::parse_str(PLUGIN).unwrap());
    let loaded = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    (dir, loaded)
}

pub(super) fn folder(manifest: &str) -> tempfile::TempDir {
    plugin_folder(manifest, &wat::parse_str(FOLDER_PLUGIN).unwrap())
}

#[test]
fn reads_manifest_and_runs_a_command() {
    let (_dir, mut loaded) = plugin();
    assert_eq!(loaded.name(), "Echo");
    let ids: Vec<_> = loaded.commands().iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["echo", "spin"]);
    assert_eq!(loaded.commands()[0].title, "Echo context");

    let context = "root=/repo\nbranch=main\nchanged=a.rs\n";
    assert_eq!(loaded.run("echo", context).unwrap(), context);
    assert_eq!(loaded.take_log(), ["ran"]);
    assert!(loaded.take_log().is_empty());
}

#[test]
fn a_looping_plugin_is_stopped_and_stays_usable() {
    let (_dir, mut loaded) = plugin();
    loaded.fuel_per_call = 100_000;
    let err = loaded.run("spin", "").unwrap_err().to_string();
    assert!(err.contains("Echo"), "{err}");
    assert_eq!(loaded.run("echo", "still here").unwrap(), "still here");
}

#[test]
fn a_module_without_the_abi_is_refused() {
    let dir = plugin_folder(PLUGIN_MANIFEST, &wat::parse_str("(module)").unwrap());
    let mut loaded = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    let err = format!("{:#}", loaded.run("echo", "").unwrap_err());
    assert!(err.contains("memory"), "{err}");
}

#[test]
fn load_dir_reports_bad_files_and_keeps_good_ones() {
    let dir = tempfile::TempDir::new().unwrap();
    let wasm = wat::parse_str(PLUGIN).unwrap();
    for (name, manifest) in [("a_good", PLUGIN_MANIFEST), ("b_bad", "not a manifest")] {
        let sub = dir.path().join(name);
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("plugin.toml"), manifest).unwrap();
        std::fs::write(sub.join("plugin.wasm"), &wasm).unwrap();
    }
    std::fs::write(dir.path().join("c_loose.wasm"), &wasm).unwrap();
    std::fs::write(dir.path().join("ignored.txt"), b"x").unwrap();
    let (plugins, errors) = load_dir(dir.path(), |_| Box::new(NoHost));
    assert_eq!(plugins.len(), 1);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].0.ends_with("b_bad"));

    let (plugins, errors) = load_dir(&dir.path().join("missing"), |_| Box::new(NoHost));
    assert!(plugins.is_empty() && errors.is_empty());
}

#[test]
fn folder_plugin_loads_lazily_and_reaches_the_host() {
    let dir = folder(MANIFEST);
    let host = Recorded::default();
    let stored = Arc::clone(&host.stored);
    let mut loaded = Plugin::from_folder(dir.path(), Box::new(host)).unwrap();
    assert_eq!(loaded.name(), "files");
    assert_eq!(loaded.commands()[0].title, "Show notes");
    assert_eq!(loaded.views()[0].id, "files.changes");
    assert!(loaded.manifest().wants_status_events());
    assert!(loaded.running.is_none());

    assert_eq!(loaded.run("notes.txt", "").unwrap(), "from the workspace");
    assert!(loaded.running.is_some());
    assert!(loaded.run("other.txt", "").is_err());

    let items = loaded.view("files.changes").unwrap();
    assert_eq!(
        items,
        [
            ViewItem::Row {
                label: "lib.rs".into(),
                detail: "src".into(),
                action: Some(RowAction::Open {
                    path: "src/lib.rs".into(),
                    line: Some(12),
                }),
            },
            ViewItem::Text("plain line".into()),
        ]
    );
    assert_eq!(
        *stored.lock().unwrap(),
        [("seen".to_owned(), b"files.changes".to_vec())]
    );
}

#[test]
fn an_import_without_its_permission_does_not_load() {
    let manifest = MANIFEST.replace(r#"["read:workspace", "storage"]"#, r#"["storage"]"#);
    let dir = folder(&manifest);
    let mut loaded = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    let err = format!("{:#}", loaded.run("notes.txt", "").unwrap_err());
    assert!(
        err.contains("`read_file`") && err.contains("read:workspace"),
        "{err}"
    );
}

#[test]
fn manifest_rejects_what_it_does_not_know() {
    let newer = format!("api = {}", API + 1);
    let newer_message = format!("interface {}", API + 1);
    for (change, expected) in [
        (("api = 2", newer.as_str()), newer_message.as_str()),
        (("api = 2", "api = 1"), "interface 1"),
        (
            ("\"storage\"]", "\"network\"]"),
            "unknown permission `network`",
        ),
        (("name = \"files\"", "name = \"files\"\ncolor = 1"), "color"),
        (("name = \"files\"", "name = \" \""), "no name"),
    ] {
        let text = MANIFEST.replace(change.0, change.1);
        assert_ne!(text, MANIFEST);
        let err = format!("{:#}", LegacyManifest::parse(&text).unwrap_err());
        assert!(err.contains(expected), "{expected}: {err}");
    }
}

#[test]
fn menu_entries_are_read_and_checked() {
    let manifest = LegacyManifest::parse(MENU_MANIFEST).unwrap();
    assert_eq!(
        manifest.menus().unwrap(),
        [
            PluginMenu {
                place: MenuPlace::Editor,
                command: "lines.sort".into(),
                extensions: vec!["rs".into(), "ts".into()],
                selection: true,
                result: ResultMode::Replace,
            },
            PluginMenu {
                place: MenuPlace::File,
                command: "lines.count".into(),
                extensions: Vec::new(),
                selection: false,
                result: ResultMode::Tab,
            },
        ]
    );
    for place in MenuPlace::ALL {
        assert_eq!(MenuPlace::parse(place.name()), Some(place));
    }
    for mode in ResultMode::ALL {
        assert_eq!(ResultMode::parse(mode.name()), Some(mode));
    }
    for (change, expected) in [
        (("where = \"file\"", "where = \"sidebar\""), "`sidebar`"),
        (
            ("command = \"lines.count\"", "command = \"lines.gone\""),
            "`lines.gone`",
        ),
        (("result = \"replace\"", "result = \"print\""), "`print`"),
        (
            ("selection = true", "selection = true\nwhen = \"x\""),
            "when",
        ),
        (("api = 3", "api = 2"), "api = 3"),
        ((", \"write:selection\"", ""), "write:selection"),
        (("where = \"editor\"", "where = \"tab\""), "editor"),
    ] {
        let text = MENU_MANIFEST.replace(change.0, change.1);
        let err = format!("{:#}", LegacyManifest::parse(&text).unwrap_err());
        assert!(err.contains(expected), "{expected}: {err}");
    }
    assert!(
        LegacyManifest::parse(MANIFEST)
            .unwrap()
            .menus()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_example_plugin_manifests_load() {
    let todo = LegacyManifest::parse(include_str!("../../../../examples/plugin-todo/plugin.toml"))
        .unwrap();
    let menus = todo.menus().unwrap();
    let here = menus.iter().find(|m| m.command == "todo.here").unwrap();
    assert_eq!(
        (here.place, here.extensions.as_slice()),
        (MenuPlace::Editor, ["rs".to_owned()].as_slice())
    );
    let sort = menus.iter().find(|m| m.command == "todo.sort").unwrap();
    assert_eq!((sort.selection, sort.result), (true, ResultMode::Replace));

    let panel = LegacyManifest::parse(include_str!(
        "../../../../examples/plugin-panel/plugin.toml"
    ))
    .unwrap();
    assert_eq!(panel.api, LANGUAGE_API);
    assert_eq!(panel.permissions().unwrap(), [Permission::Notify]);
    assert_eq!(panel.views()[0].placement, Placement::Right);
    assert!(panel.wants(NOTIFICATION));
    assert_eq!(panel.languages[0].extensions, ["review"]);
}

#[test]
fn view_rows_and_load_dir_folders() {
    let items = parse_view("row\tRun\t\tcommand:x.y\nrow\tC:\\a\t\topen:C:\\a\nrow\tbare\n");
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[0],
        ViewItem::Row {
            label: "Run".into(),
            detail: String::new(),
            action: Some(RowAction::Command("x.y".into())),
        }
    );

    let home = tempfile::TempDir::new().unwrap();
    let dir = folder(MANIFEST);
    let target = home.path().join("files");
    std::fs::create_dir(&target).unwrap();
    for name in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(dir.path().join(name), target.join(name)).unwrap();
    }
    std::fs::create_dir(home.path().join("not-a-plugin")).unwrap();
    let mut asked = Vec::new();
    let (plugins, errors) = load_dir(home.path(), |name| {
        asked.push(name.to_owned());
        Box::new(NoHost)
    });
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(plugins.len(), 1);
    assert_eq!(asked, ["files"]);
}
