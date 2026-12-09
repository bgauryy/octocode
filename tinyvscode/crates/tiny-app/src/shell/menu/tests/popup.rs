//! Opening a menu: the keys views attach, a right-click and a scripted run.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Context, Id, Pos2};
use tiny_core::git::DiffKind;

use super::{ROOT, env, titles};
use crate::shell::menu::{
    Open, Target, attach, items, key, open_scripted, publish, scripted_key, take_request,
};

#[test]
fn scripted_keys_are_the_keys_the_views_attach() {
    let root = Path::new(ROOT);
    let same = |spec: &str, key: Id| assert_eq!(scripted_key(spec, root), Some(key), "{spec}");
    same("tree", key::tree_blank());
    same("editor", key::editor());
    same("terminal", key::terminal());
    same("file:src/a.rs", key::tree(&root.join("src/a.rs")));
    same(
        "folder:src",
        key::tree(&PathBuf::from(format!("{ROOT}/src"))),
    );
    same("tab:3", key::tab(3));
    same(
        "change:src/a.rs",
        key::change(DiffKind::Unstaged, Path::new("src/a.rs")),
    );
    same(
        "staged:a.rs",
        key::change(DiffKind::Staged, &PathBuf::from("a.rs")),
    );
    same("group:1", key::group(1));
    same("commit:0", key::commit(0));
    same("search:2", key::search(2, false));
    same("diff:1:4", key::diff_line(1, 4));
    same("terminal-tab:1", key::terminal_tab(1));
    assert_eq!(scripted_key("tab:x", root), None);
    assert_eq!(scripted_key("nothing", root), None);
    assert_ne!(key::tab(1), key::terminal_tab(1));
}

/// One frame of a window that draws a single row with a menu attached.
fn frame(ctx: &Context, events: Vec<egui::Event>) -> (bool, Option<Open>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(400.0, 300.0),
        )),
        events,
        ..Default::default()
    };
    let mut highlighted = false;
    let mut opened = None;
    let mut output = ctx.run_ui(input, |ui| {
        let (_, response) = ui.allocate_exact_size(egui::vec2(200.0, 22.0), egui::Sense::click());
        highlighted = attach(ui, &response, key::tab(7), || Target::TreeBlank);
        let changes = [];
        opened = take_request(ui.ctx(), 1, |target| items(target, &env(&changes, &[])));
    });
    output.textures_delta.clear();
    (highlighted, opened)
}

#[test]
fn a_right_click_or_a_scripted_run_opens_the_menu_once() {
    let ctx = tiny_ui::typeface::test_context();
    let at = Pos2::new(50.0, 10.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    assert!(frame(&ctx, vec![egui::Event::PointerMoved(at)]).1.is_none());
    assert!(frame(&ctx, vec![button(true)]).1.is_none());
    let (_, opened) = frame(&ctx, vec![button(false)]);
    let opened = opened.expect("the release of the right button opens the menu");
    assert_eq!(opened.pos, at);
    assert!(titles(&opened.items).contains(&"New File…"));
    // The row knows its menu is open, until the app says it closed.
    publish(&ctx, Some(&opened));
    let (highlighted, again) = frame(&ctx, Vec::new());
    assert!(again.is_none(), "one click opens one menu");
    assert!(highlighted);
    publish(&ctx, None);
    assert!(!frame(&ctx, Vec::new()).0);

    // A left click opens nothing.
    let left = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, vec![left(true)]);
    assert!(frame(&ctx, vec![left(false)]).1.is_none());

    // A scripted run names the key; the view opens the menu on its next frame, once.
    open_scripted(&ctx, key::tab(8));
    assert!(frame(&ctx, Vec::new()).1.is_none(), "another widget's key");
    open_scripted(&ctx, key::tab(7));
    assert!(frame(&ctx, Vec::new()).1.is_some());
    assert!(frame(&ctx, Vec::new()).1.is_none());
}
