use std::path::Path;

use eframe::egui;

use super::*;
use tiny_ui::design;

thread_local! {
    static DND_CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(10.0) };
}

fn step_tree(
    ctx: &egui::Context,
    tree: &mut Node,
    mut events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> Option<TreeAsk> {
    let time = DND_CLOCK.with(|c| {
        c.set(c.get() + 0.02);
        c.get()
    });
    events.insert(0, egui::Event::ModifiersChanged(modifiers));
    let input = egui::RawInput {
        time: Some(time),
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let mut asked = None;
    let mut output = ctx.run_ui(input, |ui| {
        ui.allocate_ui(egui::vec2(400.0, 300.0), |ui| asked = tree.show(ui));
    });
    output.textures_delta.clear();
    asked
}

fn row_y(idx: u16) -> f32 {
    (f32::from(idx) + 0.5) * design::ROW
}

fn drain_tree_loads(tree: &mut Node) {
    for folder in tree.take_requested_loads() {
        let children = Node::read_children(&folder);
        let _ = tree.adopt_loaded_folder(&folder, children);
    }
}

#[test]
fn drag_and_drop_auto_expands_collapsed_folder_and_moves_file() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::TempDir::new_in(&base).unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::write(root.join("src/nested/mod.rs"), "").unwrap();
    std::fs::create_dir_all(root.join("pkg")).unwrap();
    std::fs::write(root.join("a.rs"), "fn main() {}\n").unwrap();

    let mut tree = Node::root(root);
    let ctx = tiny_ui::typeface::test_context();
    step_tree(&ctx, &mut tree, Vec::new(), egui::Modifiers::NONE);

    // Drag `a.rs` (row 2) UP onto collapsed `src/` (row 1); hold >= SPRING_EXPAND_SECS.
    let start = egui::pos2(80.0, row_y(2));
    let over_src = egui::pos2(80.0, row_y(1));
    step_tree(
        &ctx,
        &mut tree,
        vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        egui::Modifiers::NONE,
    );
    // First move starts the drag on row 2; next frame hovering row 1 starts the 450ms spring timer.
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_src)],
        egui::Modifiers::NONE,
    );
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_src)],
        egui::Modifiers::NONE,
    );
    assert!(!tree.children.as_ref().unwrap()[1].expanded);

    DND_CLOCK.with(|c| c.set(c.get() + crate::shell::dnd::SPRING_EXPAND_SECS + 0.05));
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_src)],
        egui::Modifiers::NONE,
    );
    assert!(
        tree.children.as_ref().unwrap()[1].expanded,
        "hovering collapsed folder during drag must spring it open"
    );
    assert!(
        !tree.children.as_ref().unwrap()[1].is_loaded(),
        "spring-loaded expand must defer directory reads off the UI thread"
    );
    drain_tree_loads(&mut tree);

    // Row 2 is now `src/nested/`; drop `a.rs` directly into `src/nested/`.
    let over_nested = egui::pos2(80.0, row_y(2));
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_nested)],
        egui::Modifiers::NONE,
    );
    let asked = step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerButton {
            pos: over_nested,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        egui::Modifiers::NONE,
    );
    assert_eq!(
        asked,
        Some(TreeAsk::Move {
            from: root.join("a.rs"),
            dest_dir: root.join("src/nested"),
        })
    );
}

#[test]
fn modifier_drag_copies_folder_and_refuses_cycle_drop() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::TempDir::new_in(&base).unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::create_dir_all(root.join("pkg")).unwrap();

    let mut tree = Node::root(root);
    tree.expand_dir(&root.join("src"));
    let ctx = tiny_ui::typeface::test_context();
    step_tree(&ctx, &mut tree, Vec::new(), egui::Modifiers::NONE);

    let copy_mods = egui::Modifiers {
        alt: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Default::default()
    };
    let pkg_pos = egui::pos2(80.0, row_y(0));
    let over_src = egui::pos2(80.0, row_y(1));
    step_tree(
        &ctx,
        &mut tree,
        vec![
            egui::Event::PointerMoved(pkg_pos),
            egui::Event::PointerButton {
                pos: pkg_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: copy_mods,
            },
        ],
        copy_mods,
    );
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_src)],
        copy_mods,
    );
    let copied = step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerButton {
            pos: over_src,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: copy_mods,
        }],
        copy_mods,
    );
    assert_eq!(
        copied,
        Some(TreeAsk::Copy {
            from: root.join("pkg"),
            dest_dir: root.join("src"),
        })
    );

    // Dragging `src/` (row 1) onto its own child `src/nested/` (row 2) is refused.
    DND_CLOCK.with(|c| c.set(c.get() + 2.0));
    let over_nested = egui::pos2(80.0, row_y(2));
    step_tree(
        &ctx,
        &mut tree,
        vec![
            egui::Event::PointerMoved(over_src),
            egui::Event::PointerButton {
                pos: over_src,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        egui::Modifiers::NONE,
    );
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(over_nested)],
        egui::Modifiers::NONE,
    );
    let invalid = step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerButton {
            pos: over_nested,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        egui::Modifiers::NONE,
    );
    assert_eq!(invalid, None);
}

#[test]
fn adding_folder_and_keyboard_navigation_open_and_show_folder_contents() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let home = tempfile::TempDir::new_in(&base).unwrap();
    let ws1 = tempfile::TempDir::new_in(&base).unwrap();
    let ws2 = tempfile::TempDir::new_in(&base).unwrap();
    std::fs::create_dir_all(ws1.path().join("folder_a")).unwrap();
    std::fs::write(ws1.path().join("folder_a/inside.rs"), "pub fn x() {}\n").unwrap();
    std::fs::write(ws2.path().join("added.rs"), "pub fn y() {}\n").unwrap();

    let mut app =
        crate::app::App::for_test(home.path().to_path_buf(), ws1.path().to_path_buf(), true);
    app.add_folder_to_workspace(ws2.path());
    assert!(app.show_sidebar);
    assert_eq!(app.side_view, crate::app::SideView::Files);
    assert_eq!(app.extra_roots.len(), 1);
    assert!(app.extra_roots[0].tree.is_loaded());

    let mut tree = Node::root(ws1.path());
    let ctx = tiny_ui::typeface::test_context();
    step_tree(&ctx, &mut tree, Vec::new(), egui::Modifiers::NONE);
    let at = egui::pos2(60.0, row_y(0));
    step_tree(
        &ctx,
        &mut tree,
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        egui::Modifiers::NONE,
    );
    step_tree(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        egui::Modifiers::NONE,
    );
    let send_key = |key: egui::Key, tree: &mut Node| {
        step_tree(
            &ctx,
            tree,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        )
    };
    send_key(egui::Key::ArrowLeft, &mut tree);
    assert!(!tree.children.as_ref().unwrap()[0].expanded);
    send_key(egui::Key::ArrowRight, &mut tree);
    assert!(tree.children.as_ref().unwrap()[0].expanded);
    drain_tree_loads(&mut tree);
    send_key(egui::Key::ArrowDown, &mut tree);
    assert_eq!(selected(&ctx), Some(ws1.path().join("folder_a/inside.rs")));
    let opened = send_key(egui::Key::Enter, &mut tree);
    assert_eq!(
        opened,
        Some(TreeAsk::Open(ws1.path().join("folder_a/inside.rs")))
    );
}
