use super::*;

#[test]
fn replace_all_updates_unsaved_buffers_and_closed_files_but_respects_scope() {
    for needle in ["old", "café", "🐙"] {
        let mut flow = Flow::new();
        let open = flow.file("open.txt", "disk version");
        let closed = flow.file("closed.txt", &format!("{needle}\r\n"));
        let ignored = flow.file("ignored.txt", needle);
        flow.open(&open);
        let unsaved = format!("{needle}\n{needle}\n");
        flow.edit(&open, &unsaved);
        flow.app.search.query.text = needle.into();
        flow.app.search.query.match_case = true;
        flow.app.search.exclude_files = "ignored.txt".into();
        flow.app.search.replace_text = "$1 literal 🦀".into();
        flow.act(Action::Search);
        flow.until("unsaved search results", |app| {
            app.search.match_count() == 3
        });
        flow.act(Action::ReplaceInFiles);
        flow.until("replacement completes", |app| {
            app.ui_state.replacement.is_none()
        });
        assert_eq!(flow.text(&open), unsaved.replace(needle, "$1 literal 🦀"));
        assert_eq!(std::fs::read_to_string(&open).unwrap(), "disk version");
        assert_eq!(
            std::fs::read_to_string(closed).unwrap(),
            "$1 literal 🦀\r\n"
        );
        assert_eq!(std::fs::read_to_string(ignored).unwrap(), needle);
        flow.act(Action::Undo);
        assert_eq!(flow.text(&open), unsaved);
        flow.act(Action::Redo);
        flow.save(&open);
        assert_eq!(
            std::fs::read_to_string(open).unwrap(),
            unsaved.replace(needle, "$1 literal 🦀")
        );
    }
}

#[test]
fn restricted_workspace_refuses_replace_without_touching_disk_or_buffer() {
    let mut flow = Flow::new();
    let path = flow.file("source.txt", "original");
    flow.open(&path);
    flow.app.restricted = true;
    flow.app.search.query.text = "original".into();
    flow.app.search.replace_text = "lost".into();
    flow.act(Action::ReplaceInFiles);
    assert!(flow.app.ui_state.replacement.is_none());
    assert_eq!(flow.text(&path), "original");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
}
