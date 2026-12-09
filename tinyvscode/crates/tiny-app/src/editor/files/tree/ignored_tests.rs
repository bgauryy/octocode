use std::path::Path;

use super::*;

/// What an ignore rule hides is marked, with everything under an ignored folder, and its
/// row is drawn in the weak color.
#[test]
fn ignored_entries_are_marked_and_drawn_faded() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    for folder in [".git", "target/debug", "src"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
    for name in [
        "kept.txt",
        "a.log",
        "target/debug/out.txt",
        "src/b.log",
        "src/main.rs",
    ] {
        std::fs::write(root.join(name), "").unwrap();
    }
    let mut tree = Node::root(root);
    for folder in ["src", "target", "target/debug"] {
        tree.toggle(&root.join(folder));
    }
    let mut rows = Vec::new();
    tree.visible(0, &mut rows);
    let ignored: Vec<&Path> = rows
        .iter()
        .filter(|(_, node)| node.ignored)
        .map(|(_, node)| node.path.strip_prefix(root).unwrap())
        .collect();
    let wanted = [
        "src/b.log",
        "target",
        "target/debug",
        "target/debug/out.txt",
        "a.log",
    ];
    assert_eq!(ignored, wanted.map(Path::new));

    let ctx = tiny_ui::typeface::test_context();
    let (mut text, mut weak) = (egui::Color32::PLACEHOLDER, egui::Color32::PLACEHOLDER);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        ui.allocate_ui(egui::vec2(400.0, 300.0), |ui| tree.show(ui));
    });
    output.textures_delta.clear();
    let color_of = |name: &str| {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) if shape.galley.text() == name => {
                    Some(shape.galley.job.sections[0].format.color)
                }
                _ => None,
            })
    };
    assert_ne!(text, weak);
    assert_eq!(color_of("a.log"), Some(weak));
    assert_eq!(color_of("out.txt"), Some(weak));
    assert_eq!(color_of("kept.txt"), Some(text));
    assert_eq!(color_of("main.rs"), Some(text));
}

/// A refresh re-reads the open folders and marks them as a first read does: a rule added
/// since then counts, and a folder under an ignored one stays ignored.
#[test]
fn a_refresh_marks_ignored_entries_again() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    for folder in [".git", "target/debug", "src"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    for name in ["target/debug/out.txt", "src/main.rs", "src/notes.md"] {
        std::fs::write(root.join(name), "").unwrap();
    }
    let mut tree = Node::root(root);
    for folder in ["src", "target", "target/debug"] {
        tree.toggle(&root.join(folder));
    }
    let ignored = |tree: &Node| -> Vec<PathBuf> {
        let mut rows = Vec::new();
        tree.visible(0, &mut rows);
        rows.iter()
            .filter(|(_, node)| node.ignored)
            .map(|(_, node)| node.path.strip_prefix(root).unwrap().to_owned())
            .collect()
    };
    let under_target = ["target", "target/debug", "target/debug/out.txt"].map(PathBuf::from);
    assert_eq!(ignored(&tree), under_target);

    std::fs::write(root.join(".gitignore"), "target/\n*.md\n").unwrap();
    tree.refresh();
    let mut wanted = vec![PathBuf::from("src/notes.md")];
    wanted.extend(under_target);
    assert_eq!(ignored(&tree), wanted);
    assert_eq!(
        tree.children.as_ref().map(Vec::len),
        Some(3),
        "src, target, .gitignore"
    );
}
