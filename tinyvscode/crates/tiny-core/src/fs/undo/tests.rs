use std::time::Duration;

use super::*;

struct Folder {
    _dir: tempfile::TempDir,
    root: PathBuf,
    trash: PathBuf,
}

fn folder() -> Folder {
    let dir = tempfile::TempDir::new().unwrap();
    // Canonical, as the app's root is: the temporary folder may sit behind a link.
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("repo");
    std::fs::create_dir(&root).unwrap();
    Folder {
        trash: base.join("home/trash"),
        root,
        _dir: dir,
    }
}

#[test]
fn a_new_file_or_copy_is_removed_only_while_unchanged() {
    let f = folder();
    let made = fileops::create_file(&f.root, Path::new("a.txt")).unwrap();
    let op = Op::Created {
        stamp: Stamp::of(&made),
        path: made.clone(),
    };
    std::fs::write(&made, "typed into it").unwrap();
    let err = undo(&f.root, &op).unwrap_err().to_string();
    assert!(err.contains("changed since it was made"), "{err}");
    assert!(made.exists());

    let made = fileops::create_file(&f.root, Path::new("b.txt")).unwrap();
    let op = Op::Created {
        stamp: Stamp::of(&made),
        path: made.clone(),
    };
    assert_eq!(undo(&f.root, &op).unwrap(), Undone::Removed(made.clone()));
    assert!(!made.exists());
    assert!(undo(&f.root, &op).is_err(), "nothing to remove twice");

    let copy = fileops::duplicate(&f.root, Path::new("a.txt")).unwrap();
    let op = Op::Duplicated {
        stamp: Stamp::of(&copy),
        copy: copy.clone(),
    };
    undo(&f.root, &op).unwrap();
    assert!(!copy.exists() && f.root.join("a.txt").exists());
}

#[test]
fn a_new_folder_is_removed_only_while_empty() {
    let f = folder();
    let made = fileops::create_folder(&f.root, Path::new(""), "dir").unwrap();
    std::fs::write(made.join("x"), "").unwrap();
    let op = Op::CreatedFolder(made.clone());
    assert!(
        undo(&f.root, &op)
            .unwrap_err()
            .to_string()
            .contains("not empty")
    );
    std::fs::remove_file(made.join("x")).unwrap();
    undo(&f.root, &op).unwrap();
    assert!(!made.exists());
}

#[test]
fn a_rename_goes_back_unless_the_old_name_is_taken() {
    let f = folder();
    std::fs::write(f.root.join("old.rs"), "fn main() {}").unwrap();
    let to = fileops::rename(&f.root, Path::new("old.rs"), "new.rs").unwrap();
    let op = Op::Renamed {
        from: f.root.join("old.rs"),
        to: to.clone(),
    };
    std::fs::write(f.root.join("old.rs"), "someone else's").unwrap();
    let err = undo(&f.root, &op).unwrap_err().to_string();
    assert!(err.contains("not overwritten"), "{err}");
    assert_eq!(
        std::fs::read_to_string(f.root.join("old.rs")).unwrap(),
        "someone else's"
    );
    std::fs::remove_file(f.root.join("old.rs")).unwrap();
    assert_eq!(
        undo(&f.root, &op).unwrap(),
        Undone::Renamed {
            from: to.clone(),
            to: f.root.join("old.rs")
        }
    );
    assert_eq!(
        std::fs::read_to_string(f.root.join("old.rs")).unwrap(),
        "fn main() {}"
    );
}

#[test]
fn a_deleted_item_comes_back_from_the_trash_and_survives_in_its_list() {
    let f = folder();
    std::fs::create_dir_all(f.root.join("src/deep")).unwrap();
    std::fs::write(f.root.join("src/deep/a.rs"), "a").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(f.root.join("src/deep/a.rs"), mode).unwrap();
    }
    let (full, trashed) = trash(&f.root, Path::new("src"), &f.trash).unwrap();
    assert_eq!(full, f.root.join("src"));
    assert!(!full.exists() && trashed.join("deep/a.rs").exists());
    let listed = list_trash(&f.trash);
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].origin.as_path(), listed[0].path.as_path()),
        (full.as_path(), trashed.as_path())
    );

    // Something new in its place blocks the restore; it is not overwritten.
    std::fs::write(&full, "new").unwrap();
    let op = Op::Deleted {
        from: full.clone(),
        trashed: trashed.clone(),
    };
    assert!(
        undo(&f.root, &op)
            .unwrap_err()
            .to_string()
            .contains("not overwritten")
    );
    std::fs::remove_file(&full).unwrap();
    assert_eq!(undo(&f.root, &op).unwrap(), Undone::Restored(full.clone()));
    assert_eq!(
        std::fs::read_to_string(full.join("deep/a.rs")).unwrap(),
        "a"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(full.join("deep/a.rs"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    assert!(
        list_trash(&f.trash).is_empty(),
        "the entry is gone with the restore"
    );

    // Restored from the list, as after a restart; a file whose folder went too.
    let (_, _) = trash(&f.root, Path::new("src/deep/a.rs"), &f.trash).unwrap();
    std::fs::remove_dir_all(f.root.join("src")).unwrap();
    let item = list_trash(&f.trash).remove(0);
    assert_eq!(
        restore_trashed(&f.root, &item).unwrap(),
        f.root.join("src/deep/a.rs")
    );
    assert!(f.root.join("src/deep/a.rs").exists());
}

#[test]
fn nothing_outside_the_folder_or_in_git_is_touched() {
    let f = folder();
    std::fs::create_dir(f.root.join(".git")).unwrap();
    std::fs::write(f.root.join(".git/HEAD"), "ref").unwrap();
    assert!(trash(&f.root, Path::new(".git/HEAD"), &f.trash).is_err());
    assert!(trash(&f.root, Path::new("../repo"), &f.trash).is_err());
    let outside = f.root.parent().unwrap().join("outside.txt");
    std::fs::write(&outside, "x").unwrap();
    let op = Op::Created {
        stamp: Stamp::of(&outside),
        path: outside.clone(),
    };
    assert!(undo(&f.root, &op).is_err());
    assert!(outside.exists());
}

#[test]
fn the_trash_drops_old_entries_then_the_oldest_past_its_size() {
    let f = folder();
    for name in ["a", "b", "c"] {
        std::fs::write(f.root.join(name), vec![b'x'; 10_000]).unwrap();
        trash(&f.root, Path::new(name), &f.trash).unwrap();
    }
    let now = SystemTime::now();
    let day = Duration::from_hours(24);
    assert_eq!(clean_trash(&f.trash, now, day, 1 << 20), 0);
    // Room for two: the oldest goes.
    assert_eq!(clean_trash(&f.trash, now, day, 25_000), 1);
    let left: Vec<_> = list_trash(&f.trash)
        .into_iter()
        .map(|item| item.origin.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&"a".into()));
    // A week later every entry is old.
    assert_eq!(clean_trash(&f.trash, now + 8 * day, 7 * day, 1 << 20), 2);
    assert!(list_trash(&f.trash).is_empty());
}
