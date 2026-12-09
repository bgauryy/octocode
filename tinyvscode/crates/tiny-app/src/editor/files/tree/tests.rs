use super::*;
use tiny_ui::design;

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
    let ctx = tiny_ui::typeface::test_context();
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
    let ctx = tiny_ui::typeface::test_context();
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
    let ctx = tiny_ui::typeface::test_context();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        tree.show(ui);
    });
    output.textures_delta.clear();
    assert!(
        crate::shell::smoke::button_rect(&ctx, "tree:alpha.rs").is_none(),
        "ordinary sessions must not publish smoke button entries"
    );
}

#[test]
fn show_inline_virtualizes_offscreen_rows_in_multi_root_explorer() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let ws = tempfile::TempDir::new_in(&base).unwrap();
    for i in 0..1_500 {
        std::fs::write(ws.path().join(format!("file_{i:04}.rs")), "").unwrap();
    }
    let mut tree = Node::root(ws.path());
    let ctx = tiny_ui::typeface::test_context();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(320.0, 220.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                let _ = tree.show_inline(ui);
            });
    });
    output.textures_delta.clear();
    assert!(
        output.shapes.len() < 300,
        "expected virtualized O(viewport) shapes in show_inline for 1,500 files, got {} shapes",
        output.shapes.len()
    );
}

fn child_names(node: &Node) -> Vec<&str> {
    node.children
        .as_ref()
        .unwrap()
        .iter()
        .map(|child| child.name.as_str())
        .collect()
}

#[test]
fn subfolder_expansion_loads_children_off_ui_thread_and_adopts_sorted_results() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    let home = tempfile::TempDir::new().unwrap();
    let ws = tempfile::TempDir::new().unwrap();
    let extra = tempfile::TempDir::new().unwrap();
    let home_path = home.path().canonicalize().unwrap();
    let ws_path = ws.path().canonicalize().unwrap();
    let extra_path = extra.path().canonicalize().unwrap();

    std::fs::create_dir_all(ws_path.join("src/.git")).unwrap();
    std::fs::create_dir_all(ws_path.join("src/z_dir")).unwrap();
    std::fs::write(ws_path.join("src/b.rs"), "").unwrap();
    std::fs::write(ws_path.join("src/A.rs"), "").unwrap();
    std::fs::write(ws_path.join("root.rs"), "").unwrap();
    std::fs::create_dir_all(extra_path.join("pkg")).unwrap();
    std::fs::write(extra_path.join("pkg/mod.rs"), "").unwrap();

    let mut app = crate::app::App::for_test(home_path, ws_path, true);
    app.add_folder_to_workspace(&extra_path);
    app.tree.ensure_loaded();

    let ctx = tiny_ui::typeface::test_context();
    let repainted = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&repainted);
    ctx.set_request_repaint_callback(move |_| flag.store(true, Ordering::Relaxed));

    tree_frame(&ctx, &mut app.tree, Vec::new());
    assert!(!app.tree.children.as_ref().unwrap()[0].is_loaded());
    assert!(!app.tree.children.as_ref().unwrap()[0].loading);

    // Click row 0 (`src/`): must mark expanded + loading without synchronous `read_dir`.
    pause();
    assert_eq!(click(&ctx, &mut app.tree, 0.5 * design::ROW), [None, None]);
    let sub = &app.tree.children.as_ref().unwrap()[0];
    assert!(sub.expanded && sub.loading && !sub.is_loaded());
    assert!(repainted.load(Ordering::Relaxed));

    // Re-toggling while a load is already in flight must not queue a duplicate read.
    let src_path = app.root.join("src");
    app.tree.toggle_async(&ctx, &src_path);
    app.tree.toggle_async(&ctx, &src_path);
    assert_eq!(app.tree.requested_loads.len(), 1);

    // Expanding an unloaded subfolder under an extra workspace root queues there too.
    let extra_pkg = app.extra_roots[0].path.join("pkg");
    app.extra_roots[0].tree.expand_dir_async(&ctx, &extra_pkg);
    assert!(!app.extra_roots[0].tree.children.as_ref().unwrap()[0].is_loaded());
    assert!(app.extra_roots[0].tree.children.as_ref().unwrap()[0].loading);

    // `receive_scheduled` dispatches queued reads off-thread and adopts `Msg::FolderChildrenLoaded`.
    app.receive_scheduled(&ctx);
    assert!(app.tree.requested_loads.is_empty());
    assert!(app.extra_roots[0].tree.requested_loads.is_empty());

    let deadline = Instant::now() + Duration::from_secs(5);
    while !app.tree.children.as_ref().unwrap()[0].is_loaded()
        || !app.extra_roots[0].tree.children.as_ref().unwrap()[0].is_loaded()
    {
        app.receive_scheduled(&ctx);
        assert!(Instant::now() < deadline, "FolderChildrenLoaded timed out");
        std::thread::sleep(Duration::from_millis(5));
    }

    let sub = &app.tree.children.as_ref().unwrap()[0];
    assert!(!sub.loading);
    assert_eq!(child_names(sub), ["z_dir", "A.rs", "b.rs"]);

    let pkg = &app.extra_roots[0].tree.children.as_ref().unwrap()[0];
    assert!(!pkg.loading);
    assert_eq!(child_names(pkg), ["mod.rs"]);
}

#[test]
fn refresh_preserves_nested_expanded_folders_and_inflight_loading() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
    std::fs::write(dir.path().join("a/b/first.rs"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("c")).unwrap();
    std::fs::write(dir.path().join("c/inside.rs"), "").unwrap();

    let ctx = tiny_ui::typeface::test_context();
    let mut root = Node::root(dir.path());
    root.expand_dir(&dir.path().join("a/b"));
    root.expand_dir_async(&ctx, &dir.path().join("c"));

    std::fs::write(dir.path().join("a/b/second.rs"), "").unwrap();
    root.refresh();

    let children = root.children.as_ref().unwrap();
    let a = &children[0];
    assert!(a.expanded);
    let b = &a.children.as_ref().unwrap()[0];
    assert!(b.expanded);
    assert_eq!(child_names(b), ["first.rs", "second.rs"]);

    let c = &children[1];
    assert!(c.expanded && c.loading && !c.is_loaded());
}
