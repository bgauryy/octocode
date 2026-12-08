use super::*;
use crate::look::design;

thread_local! {
    /// The test's clock: each frame is 20 ms after the one before.
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Lets time pass without frames, so the next click does not count with the last.
fn pause() {
    CLOCK.with(|clock| clock.set(clock.get() + 2.0));
}

/// One frame of the tree in a 300-point-high area, with these pointer events.
fn tree_frame(ctx: &egui::Context, tree: &mut Node, events: Vec<egui::Event>) -> Option<TreeAsk> {
    let time = CLOCK.with(|clock| {
        clock.set(clock.get() + 0.02);
        clock.get()
    });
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

/// A press and a release of the left button at `y`.
fn click(ctx: &egui::Context, tree: &mut Node, y: f32) -> Vec<Option<TreeAsk>> {
    let at = egui::pos2(60.0, y);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![
        tree_frame(ctx, tree, vec![egui::Event::PointerMoved(at), button(true)]),
        tree_frame(ctx, tree, vec![button(false)]),
    ]
}

#[test]
fn a_click_selects_and_opens_and_a_double_click_renames() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "").unwrap();
    std::fs::write(root.join("a.rs"), "").unwrap();
    let mut tree = Node::root(root);
    let ctx = crate::look::typeface::test_context();
    tree_frame(&ctx, &mut tree, Vec::new());
    // Rows, one `design::ROW` each from the top: src, a.rs.
    let row = |index: u16| (f32::from(index) + 0.5) * design::ROW;
    let expanded = |tree: &Node| tree.children.as_ref().unwrap()[0].expanded;

    // One click on a file selects it and opens it, and the tree has the keyboard.
    let asks = click(&ctx, &mut tree, row(1));
    assert_eq!(asks, [None, Some(TreeAsk::Open(root.join("a.rs")))]);
    assert_eq!(selected(&ctx), Some(root.join("a.rs")));
    assert!(tree_focused(&ctx));

    // A double-click on a folder folds it on the first click only, then asks to rename.
    assert!(!expanded(&tree));
    pause();
    let first = click(&ctx, &mut tree, row(0));
    assert_eq!(first, [None, None]);
    assert!(expanded(&tree));
    let second = click(&ctx, &mut tree, row(0));
    assert_eq!(second, [None, Some(TreeAsk::Rename(root.join("src")))]);
    assert!(expanded(&tree), "the second click does not fold again");
    assert_eq!(selected(&ctx), Some(root.join("src")));

    // A press outside the tree takes the keyboard from it; the selection stays.
    pause();
    tree_frame(
        &ctx,
        &mut tree,
        vec![egui::Event::PointerMoved(egui::pos2(60.0, 500.0))],
    );
    click(&ctx, &mut tree, 500.0);
    assert!(!tree_focused(&ctx));
    assert_eq!(selected(&ctx), Some(root.join("src")));

    // A scripted run's double-click goes the same way.
    double_click_scripted(&ctx, &root.join("a.rs"));
    let asked = tree_frame(&ctx, &mut tree, Vec::new());
    assert_eq!(asked, Some(TreeAsk::Rename(root.join("a.rs"))));

    // The selection follows a rename of it or of its folder, and goes with a delete.
    ctx.data_mut(|data| data.insert_temp(selected_id(), Some(root.join("src/lib.rs"))));
    path_moved(&ctx, &root.join("src"), Some(&root.join("lib")));
    assert_eq!(selected(&ctx), Some(root.join("lib/lib.rs")));
    path_moved(&ctx, &root.join("other"), None);
    assert_eq!(selected(&ctx), Some(root.join("lib/lib.rs")));
    path_moved(&ctx, &root.join("lib/lib.rs"), None);
    assert_eq!(selected(&ctx), None);

    // The selection follows the file on show when that changes, not on every frame.
    tree.follow(&ctx, root, Some(&root.join("src/lib.rs")));
    assert_eq!(selected(&ctx), Some(root.join("src/lib.rs")));
    ctx.data_mut(|data| data.insert_temp(selected_id(), Some(root.join("a.rs"))));
    tree.follow(&ctx, root, Some(&root.join("src/lib.rs")));
    assert_eq!(selected(&ctx), Some(root.join("a.rs")));
}

#[test]
fn tree_lists_directories_first_and_hides_git() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::create_dir(dir.path().join("zdir")).unwrap();
    std::fs::write(dir.path().join("a.txt"), "").unwrap();
    std::fs::write(dir.path().join("B.txt"), "").unwrap();
    std::fs::write(dir.path().join("zdir/inner.txt"), "").unwrap();
    let mut root = Node::root(dir.path());
    let names = |root: &Node| {
        let mut rows = Vec::new();
        root.visible(0, &mut rows);
        rows.iter()
            .map(|(depth, node)| format!("{depth}:{}", node.name))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&root), ["0:zdir", "0:a.txt", "0:B.txt"]);

    // Opening a folder shows what is inside it, one level in; closing hides it again.
    root.toggle(&dir.path().join("zdir"));
    assert_eq!(
        names(&root),
        ["0:zdir", "1:inner.txt", "0:a.txt", "0:B.txt"]
    );
    root.toggle(&dir.path().join("zdir"));
    assert_eq!(names(&root).len(), 3);
}

#[test]
fn hidden_explorer_skips_root_listing_until_explorer_is_shown() {
    let home = tempfile::TempDir::new().unwrap();
    let ws = tempfile::TempDir::new().unwrap();
    std::fs::write(ws.path().join("alpha.rs"), "pub fn a() {}\n").unwrap();

    let mut app =
        crate::app::App::for_test(home.path().to_path_buf(), ws.path().to_path_buf(), true);
    assert!(!app.explorer_visible());
    assert!(!app.tree.is_loaded());

    // Running frame 1 with Explorer hidden (`SourceControl`) must not enumerate the root tree.
    let ctx = crate::look::typeface::test_context();
    app.first_frame(&ctx);
    app.receive();
    assert!(
        !app.tree.is_loaded(),
        "hidden Explorer must not list root directory on startup"
    );

    // Switching to Explorer and drawing loads the root directory on demand.
    app.show_view(crate::app::SideView::Files);
    assert!(app.explorer_visible());
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.tree.show(ui);
    });
    output.textures_delta.clear();
    assert!(app.tree.is_loaded());
}

#[test]
fn inactive_smoke_mode_skips_button_publication_during_tree_draw() {
    struct ResetSmoke;
    impl Drop for ResetSmoke {
        fn drop(&mut self) {
            crate::shell::smoke::set_active_for_test(true);
        }
    }
    let _reset = ResetSmoke;
    crate::shell::smoke::set_active_for_test(false);

    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let ws = tempfile::TempDir::new_in(&base).unwrap();
    std::fs::write(ws.path().join("alpha.rs"), "pub fn a() {}\n").unwrap();

    let mut tree = Node::root(ws.path());
    let ctx = crate::look::typeface::test_context();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        tree.show(ui);
    });
    output.textures_delta.clear();
    assert!(
        crate::shell::smoke::button_rect(&ctx, "tree:alpha.rs").is_none(),
        "ordinary sessions must not publish smoke button entries"
    );
}
