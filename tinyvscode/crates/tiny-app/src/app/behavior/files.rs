use super::*;

#[test]
fn editing_undo_redo_save_and_reopen_preserve_unicode_and_line_endings() {
    for original in ["plain\n", "café 🐙\r\nsecond\r\n", "", "no final newline"] {
        let mut flow = Flow::new();
        let path = flow.file("notes.txt", original);
        flow.open(&path);
        let edited = format!("{original}追加 🦀");
        flow.edit(&path, &edited);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        flow.act(Action::Undo);
        assert_eq!(flow.text(&path), original);
        flow.act(Action::Redo);
        assert_eq!(flow.text(&path), edited);
        flow.save(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        flow.act(Action::CloseTab);
        assert!(
            !flow
                .app
                .tabs
                .iter()
                .any(|tab| tab.path() == Some(path.as_path()))
        );
        flow.open(&path);
        assert_eq!(flow.text(&path), edited);
    }
}

#[test]
fn duplicate_delete_and_file_undo_preserve_source_and_contents() {
    let mut flow = Flow::new();
    let source = flow.file("notes.txt", "important 🐙\r\n");
    flow.open(&source);
    flow.act(Action::Duplicate(source.clone()));
    flow.until("duplicate acknowledged", |app| !app.file_journal.is_empty());
    let copy = match flow.app.file_journal.back().unwrap() {
        crate::editor::undo::Op::Duplicated { copy, .. } => copy.clone(),
        op => panic!("expected duplicate acknowledgement: {op:?}"),
    };
    flow.open(&copy);
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(&source).unwrap()
    );
    flow.act(Action::Delete(copy.clone()));
    flow.until("deleted tab closes", |app| {
        !app.tabs
            .iter()
            .any(|tab| tab.path() == Some(copy.as_path()))
    });
    assert!(!copy.exists());
    assert!(source.exists());
    flow.act(Action::UndoFileOperation);
    flow.until("trash restored", |_| copy.exists());
    assert_eq!(std::fs::read(copy).unwrap(), std::fs::read(source).unwrap());
}
