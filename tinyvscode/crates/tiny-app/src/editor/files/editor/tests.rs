use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use super::*;

#[test]
fn editor_round_trip_and_limits() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("note.txt");
    std::fs::write(&path, "one\n").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let now = Instant::now();
    editor.text.push_str("two\n");
    editor.typed(now);
    editor.save(false).unwrap();
    assert!(!editor.dirty);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
    // Its own write is not a change on disk.
    editor.reload_if_changed();
    assert!(!editor.disk_changed && editor.history.can_undo());
    assert_eq!(editor.text, "one\ntwo\n");

    // Another program rewrites the file: a clean editor follows it, as one undo step.
    let later = SystemTime::now() + Duration::from_secs(5);
    let rewrite = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(later).unwrap();
    };
    rewrite("theirs\n");
    editor.reload_if_changed();
    assert_eq!(editor.text, "theirs\n");
    assert!(!editor.dirty);
    editor.undo(now);
    assert_eq!(editor.text, "one\ntwo\n");
    editor.redo(now);
    assert_eq!(editor.text, "theirs\n");
    editor.save(false).unwrap();

    // With unsaved edits the text is kept and no save writes over the change: not one
    // after a pause, and not the first explicit one; the second explicit one does.
    editor.text.push_str("mine\n");
    editor.typed(now);
    std::fs::write(&path, "theirs again, longer\n").unwrap();
    editor.reload_if_changed();
    assert_eq!(editor.text, "theirs\nmine\n");
    assert!(editor.disk_changed);
    assert_eq!(editor.save_due_in(now, Duration::ZERO), None);
    let err = editor.save(false).unwrap_err().to_string();
    assert!(err.contains("changed on disk"), "{err}");
    assert!(editor.save(true).is_err());
    editor.save(true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\nmine\n");

    // "Reload from disk" takes theirs, and undo brings mine back.
    editor.text.push_str("more\n");
    editor.typed(now);
    std::fs::write(&path, "theirs at last\n").unwrap();
    assert!(editor.save(false).is_err());
    editor.reload().unwrap();
    assert_eq!(
        (editor.text.as_str(), editor.dirty),
        ("theirs at last\n", false)
    );
    editor.undo(now);
    assert_eq!(editor.text, "theirs\nmine\nmore\n");
    // "Keep mine" writes over theirs at once.
    std::fs::write(&path, "theirs once more\n").unwrap();
    editor.reload_if_changed();
    editor.keep_mine().unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "theirs\nmine\nmore\n"
    );

    let binary = dir.path().join("bin");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(Editor::open(&binary).is_err());
}

#[test]
fn a_deleted_file_is_written_again_only_when_the_user_saves() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gone.txt");
    std::fs::write(&path, "kept\n").unwrap();
    let now = Instant::now();

    // Clean: the text stays, the editor says the file is deleted, nothing writes it.
    let mut clean = Editor::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    clean.reload_if_changed();
    assert!(clean.deleted && !clean.dirty && !clean.disk_changed);
    assert_eq!(clean.text, "kept\n");

    // Unsaved edits: no save after a pause, on leaving or on closing (`explicit` false).
    std::fs::write(&path, "kept\n").unwrap();
    let mut dirty = Editor::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    dirty.text.push_str("mine\n");
    dirty.typed(now);
    dirty.reload_if_changed();
    assert!(dirty.deleted && dirty.dirty);
    assert_eq!(dirty.save_due_in(now, Duration::ZERO), None);
    let err = dirty.save(false).unwrap_err().to_string();
    assert!(err.contains("deleted on disk"), "{err}");
    assert!(!path.exists());

    // The user saves: the file is back with the tab's text, and the mark goes.
    dirty.save(true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept\nmine\n");
    assert!(!dirty.deleted && !dirty.dirty);

    // Back on disk by other means: the clean editor drops the mark and follows the file.
    clean.reload_if_changed();
    assert!(!clean.deleted);
    assert_eq!(clean.text, "kept\nmine\n");
}

#[test]
fn edits_are_due_for_saving_after_the_pause_counted_from_the_last_one() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let delay = Duration::from_secs(1);
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    assert_eq!(editor.save_due_in(start, delay), None, "nothing to save");
    editor.text.push('a');
    editor.typed(start);
    assert_eq!(
        editor.save_due_in(at(400), delay),
        Some(Duration::from_millis(600))
    );
    // Another edit starts the pause again.
    editor.text.push('b');
    editor.typed(at(900));
    assert_eq!(
        editor.save_due_in(at(1500), delay),
        Some(Duration::from_millis(400))
    );
    assert_eq!(editor.save_due_in(at(1900), delay), Some(Duration::ZERO));
    editor.save(false).unwrap();
    assert_eq!(editor.save_due_in(at(5000), delay), None);

    // A save that fails is not tried again after a pause until the next edit.
    let mut readonly = std::fs::metadata(&path).unwrap().permissions();
    readonly.set_readonly(true);
    std::fs::set_permissions(&path, readonly).unwrap();
    editor.text.push('c');
    editor.typed(at(6000));
    let err = editor.save(false).unwrap_err().to_string();
    assert!(err.contains("read-only"), "{err}");
    assert!(editor.dirty && editor.save_error.is_some() && !editor.disk_changed);
    assert_eq!(editor.save_due_in(at(9000), delay), None);
    editor.text.push('d');
    editor.typed(at(9000));
    assert_eq!(editor.save_due_in(at(9000), delay), Some(delay));

    // A file removed from disk under unsaved edits is not made again after a pause.
    std::fs::remove_file(&path).unwrap();
    assert!(editor.save(false).is_err());
    assert!(editor.deleted && editor.dirty);
    assert_eq!(editor.save_due_in(at(20_000), delay), None);
    assert!(!path.exists());
}

#[test]
fn a_save_replaces_the_file_whole_and_keeps_what_is_not_content() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("script.sh");
    std::fs::write(&path, "old\n").unwrap();
    let listing = |dir: &Path| {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o750)).unwrap();
        write_file(&path, b"new\n").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750, "the permissions stay");

        // A link stays a link; the file it points at is written.
        let link = dir.path().join("link.sh");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        write_file(&link, b"through the link\n").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "through the link\n"
        );

        // A file with a second name is written in place: both names see the change.
        let other = dir.path().join("hard.sh");
        std::fs::hard_link(&path, &other).unwrap();
        write_file(&path, b"both\n").unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "both\n");
    }
    write_file(&path, b"plain\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain\n");
    // No new file is left beside it.
    let names = listing(dir.path());
    assert!(
        names.iter().all(|name| !name.ends_with(".tinyeditor-save")),
        "{names:?}"
    );

    // A read-only file is refused, and stays as it was.
    let mut readonly = std::fs::metadata(&path).unwrap().permissions();
    readonly.set_readonly(true);
    std::fs::set_permissions(&path, readonly).unwrap();
    let err = write_file(&path, b"nope").unwrap_err().to_string();
    assert!(err.contains("read-only"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain\n");
    let mut writable = std::fs::metadata(&path).unwrap().permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "the test makes its own file writable again"
    )]
    writable.set_readonly(false);
    std::fs::set_permissions(&path, writable).unwrap();

    // A new file is made.
    let fresh = dir.path().join("fresh.txt");
    write_file(&fresh, b"hi").unwrap();
    assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "hi");
}

#[test]
fn partial_staged_write_and_rename_failures_preserve_original_and_adopt_saved_path_stays_clean() {
    use std::io::Write as _;

    let dir = tempfile::TempDir::new().unwrap();
    let target = dir.path().join("important.txt");
    let original = b"17-byte-original\n";
    assert_eq!(original.len(), 17);
    std::fs::write(&target, original).unwrap();
    let old_meta = std::fs::metadata(&target).unwrap();

    // 1. Partial 4,096-byte write failure during an 8,192-byte staged replacement must delete temp
    //    and leave the 17-byte original completely untouched.
    let temp1 = dir.path().join(".partial.tinyeditor-save");
    let f1 = std::fs::File::create(&temp1).unwrap();
    let big = vec![b'X'; 8192];
    let err1 = crate::editor::files::save::commit_staged(
        f1,
        &temp1,
        &target,
        &target,
        Some(&old_meta),
        &big,
        |f, b| {
            f.write_all(&b[..4096])?;
            Err(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "simulated 4096-byte quota limit",
            ))
        },
        |from, to| std::fs::rename(from, to),
    )
    .unwrap_err();
    assert!(err1.to_string().contains("could not write"), "{err1}");
    assert!(!temp1.exists(), "failed staged write must remove temp file");
    assert_eq!(std::fs::read(&target).unwrap(), original);

    // 2. Rename failure after writing temp must also leave original untouched and remove temp.
    let temp2 = dir.path().join(".rename-fail.tinyeditor-save");
    let f2 = std::fs::File::create(&temp2).unwrap();
    let err2 = crate::editor::files::save::commit_staged(
        f2,
        &temp2,
        &target,
        &target,
        Some(&old_meta),
        &big,
        std::io::Write::write_all,
        |_from, _to| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated rename refusal",
            ))
        },
    )
    .unwrap_err();
    assert!(err2.to_string().contains("could not write"), "{err2}");
    assert!(!temp2.exists());
    assert_eq!(std::fs::read(&target).unwrap(), original);

    // 3. `Save As` (`adopt_saved_path`): single write transitions path, language, stamp, and clean
    //    flags with zero false `dirty` or `disk_changed`, and subsequent autosave writes new path.
    let mut editor = Editor::open(&target).unwrap();
    editor.text = "fn saved_as() -> i32 { 42 }\n".to_owned();
    editor.typed(Instant::now());
    assert!(editor.dirty);

    let dest = dir.path().join("promoted.rs");
    write_file(&dest, editor.text.as_bytes()).unwrap();
    editor.adopt_saved_path(dest.clone());
    assert_eq!(editor.path, dest);
    assert!(!editor.dirty && !editor.disk_changed && !editor.deleted);
    assert!(editor.save_error.is_none());
    assert!(
        editor.language.is_some(),
        ".rs extension must adopt Rust highlighting"
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        original,
        "source file must remain intact"
    );

    editor.reload_if_changed();
    assert!(
        !editor.dirty && !editor.disk_changed,
        "freshly adopted stamp must not report disk_changed"
    );

    editor.text.push_str("// second edit\n");
    editor.typed(Instant::now());
    editor.save(false).unwrap();
    assert!(
        std::fs::read_to_string(&dest)
            .unwrap()
            .contains("// second edit")
    );
    assert_eq!(std::fs::read(&target).unwrap(), original);
}

#[test]
fn one_diff_per_edit_keeps_the_line_index_and_undo_exact_across_the_size_limit() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "fn a() {}\n").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    let now = Instant::now();
    let check = |editor: &mut Editor| assert_eq!(&*editor.buf.snapshot(), editor.text.as_str());

    editor.text.insert_str(3, "bc");
    editor.typed(now);
    check(&mut editor);
    // Past `1 MiB` the history is skipped, and back under it the index must not trust it.
    editor.text.push_str(&"x".repeat(1 << 20));
    editor.changed(now);
    check(&mut editor);
    let cut = editor.text.len() - (1 << 20);
    editor.text.truncate(cut);
    editor.changed(now);
    check(&mut editor);
    editor.text.insert(0, 'z');
    editor.typed(now);
    check(&mut editor);
    editor.undo(now);
    check(&mut editor);
    assert_eq!(editor.text, "fn bca() {}\n");
}
