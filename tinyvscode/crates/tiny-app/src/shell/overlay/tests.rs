use std::path::Path;

use eframe::egui;

use super::{NameFor, outside};

#[test]
fn only_a_press_outside_the_window_closes_it() {
    let window = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(400.0, 300.0));
    let (inside, beside) = (egui::pos2(300.0, 200.0), egui::pos2(20.0, 600.0));
    assert!(outside(Some(window), true, Some(beside)));
    assert!(!outside(Some(window), true, Some(inside)));
    // No press on this frame, or no window laid out yet: nothing closes.
    assert!(!outside(Some(window), false, Some(beside)));
    assert!(!outside(None, true, Some(beside)));
}

#[test]
fn a_rename_starts_on_the_name_with_its_stem_selected() {
    let rename = |name: &str| NameFor::Rename(Path::new("/r/src").join(name)).start();
    assert_eq!(rename("app.rs"), ("app.rs".to_owned(), 3));
    assert_eq!(rename("a.tar.gz"), ("a.tar.gz".to_owned(), 5));
    assert_eq!(rename(".env"), (".env".to_owned(), 4));
    assert_eq!(rename("Makefile"), ("Makefile".to_owned(), 8));
    assert_eq!(rename("ünï.md"), ("ünï.md".to_owned(), 3));
    assert_eq!(NameFor::NewFile("/r".into()).start(), (String::new(), 0));
}

#[test]
fn a_new_file_may_name_folders_and_nothing_else_may() {
    let file = NameFor::NewFile("/r".into());
    let folder = NameFor::NewFolder("/r".into());
    let rename = NameFor::Rename("/r/a.rs".into());
    assert_eq!(file.problem("docs/intro.md"), None);
    for bad in ["", "../x", "a/../b", ".git/x", "a//b"] {
        assert!(file.problem(bad).is_some(), "{bad:?}");
    }
    for what in [&folder, &rename] {
        assert_eq!(what.problem("b.rs"), None);
        assert!(what.problem("a/b").is_some());
        assert!(what.problem("..").is_some());
    }
    let root = Path::new("/r");
    assert_eq!(rename.title(root), "Rename a.rs");
    assert_eq!(file.title(root), "New file in the open folder");
    assert_eq!(
        NameFor::NewFolder("/r/src".into()).title(root),
        "New folder in src"
    );
}
