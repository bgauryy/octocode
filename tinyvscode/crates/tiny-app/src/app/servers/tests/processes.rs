//! One process per server identity, the language id of each document, settings reloads,
//! exits, restarts and a definition that a slow server holds.

use super::{Lab, lab, pump, tab_of};
use crate::app::App;
use crate::app::tabs::Tab;

/// Opens `names` and waits until the recorder logged `opens` opens in all.
fn open_all(lab: &Lab, app: &mut App, names: &[&str], opens: usize) {
    for name in names {
        lab.open(app, name, "export const a = 1;\n");
    }
    pump(app, "the opens", |_| lab.events("open").len() >= opens);
}

/// Saves `name` with `text` and waits for the save to reach the server: every job queued
/// before it has been sent by then.
fn save_and_settle(lab: &Lab, app: &mut App, name: &str, text: &str) {
    let path = lab.root.join(name);
    let before = lab.count("save", name);
    app.lsp_sync(&path, text.to_owned(), true);
    pump(app, "the save", |_| lab.count("save", name) > before);
}

/// The language id each file was opened with.
fn ids(lab: &Lab) -> Vec<(String, String)> {
    let mut ids: Vec<(String, String)> = lab
        .events("open")
        .into_iter()
        .map(|(_, _, rest)| {
            let name = rest[0].rsplit('/').next().unwrap().to_owned();
            (name, rest[1].clone())
        })
        .collect();
    ids.sort();
    ids
}

#[test]
fn files_mapped_to_one_command_share_one_server_with_their_own_ids() {
    let Some(lab) = lab() else { return };
    let shared = lab.command("ts");
    let keys = ["ts", "tsx", "mts", "cts", "jsx"];
    let servers: Vec<(&str, String)> = keys.iter().map(|key| (*key, shared.clone())).collect();
    let mut app = lab.app(&servers);
    open_all(
        &lab,
        &mut app,
        &["a.ts", "b.tsx", "c.mts", "d.cts", "e.jsx"],
        5,
    );
    assert_eq!(lab.events("init").len(), 1, "one initialization");
    assert_eq!(app.lsp.running.len(), 1);
    assert_eq!(
        ids(&lab),
        [
            ("a.ts", "typescript"),
            ("b.tsx", "typescriptreact"),
            ("c.mts", "typescript"),
            ("d.cts", "typescript"),
            ("e.jsx", "javascriptreact"),
        ]
        .map(|(name, id)| (name.to_owned(), id.to_owned()))
    );
}

#[test]
fn deliberately_different_commands_get_their_own_servers() {
    let Some(lab) = lab() else { return };
    let mut app = lab.app(&[("ts", lab.command("one")), ("tsx", lab.command("two"))]);
    open_all(&lab, &mut app, &["a.ts", "b.ts", "c.tsx"], 3);
    let inits = lab.events("init");
    assert_eq!(inits.len(), 2);
    assert_ne!(inits[0].0, inits[1].0, "two processes");
    assert_eq!(app.lsp.running.len(), 2);
    let tag_of = |name: &str| {
        lab.events("open")
            .into_iter()
            .find(|(_, _, rest)| rest[0].ends_with(&format!("/{name}")))
            .map(|(_, tag, _)| tag)
            .unwrap()
    };
    assert_eq!(
        (tag_of("a.ts"), tag_of("b.ts")),
        ("one".into(), "one".into())
    );
    assert_eq!(tag_of("c.tsx"), "two");
}

#[test]
fn a_changed_command_moves_each_open_file_to_the_new_server_once() {
    let Some(lab) = lab() else { return };
    let mut app = lab.app(&[("ts", lab.command("old"))]);
    open_all(&lab, &mut app, &["a.ts", "b.ts"], 2);

    app.config.lsp.insert("ts".into(), lab.command("new"));
    app.apply_config();
    pump(&mut app, "the new server's opens", |_| {
        lab.events("open")
            .iter()
            .filter(|(_, tag, _)| tag == "new")
            .count()
            == 2
    });
    // Applying the same settings again changes nothing.
    app.apply_config();
    save_and_settle(&lab, &mut app, "a.ts", "export const a = 2;\n");
    save_and_settle(&lab, &mut app, "b.ts", "export const b = 2;\n");
    let opens_on = |tag: &str, name: &str| {
        lab.events("open")
            .iter()
            .filter(|(_, t, rest)| t == tag && rest[0].ends_with(&format!("/{name}")))
            .count()
    };
    for name in ["a.ts", "b.ts"] {
        assert_eq!(
            opens_on("new", name),
            1,
            "{name} opened on the new server once"
        );
        assert_eq!(opens_on("old", name), 1);
    }
    assert_eq!(lab.events("init").len(), 2);
    assert_eq!(app.lsp.running.len(), 1, "the old server stopped");
    assert!(lab.events("save").iter().all(|(_, tag, _)| tag == "new"));
}

#[cfg(unix)]
#[test]
fn an_idle_server_that_exits_is_noticed_and_a_restart_reattaches_each_file_once() {
    let Some(lab) = lab() else { return };
    let mut app = lab.app(&[("ts", lab.command("x"))]);
    open_all(&lab, &mut app, &["a.ts", "b.ts"], 2);
    let first = lab.events("init")[0].0.clone();
    let killed = std::process::Command::new("kill")
        .args(["-9", &first])
        .status()
        .unwrap();
    assert!(killed.success());
    // No typing, no saving: the exit alone updates the window.
    pump(&mut app, "the exit", |app| !app.has_running_lsp());
    assert_eq!(app.lsp.failed.len(), 1);
    assert!(app.lsp.documents.is_empty());

    app.active_tab = tab_of(&app, &lab.root.join("a.ts"));
    app.restart_lsp();
    pump(&mut app, "the restart", |app| {
        app.has_running_lsp() && lab.events("open").len() == 4
    });
    save_and_settle(&lab, &mut app, "a.ts", "export const a = 2;\n");
    save_and_settle(&lab, &mut app, "b.ts", "export const b = 2;\n");
    let second: Vec<String> = lab
        .events("init")
        .into_iter()
        .map(|(pid, ..)| pid)
        .filter(|pid| *pid != first)
        .collect();
    assert_eq!(second.len(), 1, "one new process");
    for name in ["a.ts", "b.ts"] {
        let opens = lab
            .events("open")
            .into_iter()
            .filter(|(pid, _, rest)| *pid == second[0] && rest[0].ends_with(&format!("/{name}")))
            .count();
        assert_eq!(opens, 1, "{name} reattached once");
    }
    assert!(app.lsp.failed.is_empty());
}

#[test]
fn a_definition_the_server_holds_does_not_hold_up_closes_and_saves() {
    let Some(lab) = lab() else { return };
    let mut app = lab.app(&[("ts", lab.command("x"))]);
    open_all(&lab, &mut app, &["a.ts", "b.ts"], 2);
    let a = lab.root.join("a.ts");
    app.active_tab = tab_of(&app, &a);
    app.go_to_definition();
    pump(&mut app, "the definition request", |_| {
        !lab.events("definition").is_empty()
    });
    // The server answers only once it is told a file closed.
    let index = tab_of(&app, &a);
    app.close_tab(index);
    save_and_settle(&lab, &mut app, "b.ts", "export const b = 2;\n");
    let def = lab.root.join("def.ts");
    pump(&mut app, "the definition answer", |app| {
        app.tabs
            .iter()
            .any(|tab| matches!(tab, Tab::Editor(editor) if editor.path == def))
    });
    assert_eq!(lab.count("close", "a.ts"), 1);
}
