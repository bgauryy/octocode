use super::*;

/// A scratch root with `a.rs`, `b.rs` and `src/lib.rs`.
fn root() -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.rs"), "a").unwrap();
    std::fs::write(dir.path().join("b.rs"), "b").unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "lib").unwrap();
    dir
}

/// Deletes as the app does: into a trash folder, here inside the scratch root.
fn delete(root: &Path, path: &Path) -> Result<PathBuf> {
    undo::trash(root, path, &root.join(".trash")).map(|(full, _)| full)
}

fn message(result: Result<PathBuf>) -> String {
    format!("{:#}", result.unwrap_err())
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn an_existing_target_is_never_overwritten() {
    let dir = root();
    let root = dir.path();
    let err = message(rename(root, Path::new("a.rs"), "b.rs"));
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(
        (read(&root.join("a.rs")), read(&root.join("b.rs"))),
        ("a".into(), "b".into())
    );

    let err = message(create_file(root, Path::new("a.rs")));
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(read(&root.join("a.rs")), "a");
    let err = message(create_folder(root, Path::new(""), "src"));
    assert!(err.contains("already exists"), "{err}");
    // A folder may not take a file's name either.
    let err = message(rename(root, Path::new("src"), "a.rs"));
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(read(&root.join("src/lib.rs")), "lib");

    let made = rename(root, Path::new("a.rs"), "c.rs").unwrap();
    assert_eq!(made, root.join("c.rs"));
    assert!(!root.join("a.rs").exists());
    assert_eq!(read(&made), "a");
    // A folder moves with what it holds.
    let made = rename(root, Path::new("src"), "lib").unwrap();
    assert_eq!(read(&made.join("lib.rs")), "lib");
    let err = message(rename(root, Path::new("gone.rs"), "x.rs"));
    assert!(err.contains("no longer exists"), "{err}");
}

#[test]
fn a_rename_that_changes_only_the_case_goes_through() {
    let dir = root();
    let root = dir.path();
    let made = rename(root, Path::new("a.rs"), "A.rs").unwrap();
    let names: Vec<String> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"A.rs".to_owned()), "{names:?}");
    assert!(!names.contains(&"a.rs".to_owned()), "{names:?}");
    assert_eq!(read(&made), "a");

    // Another file's name in another case: refused where the disk ignores case, and a
    // plain rename where it does not. Either way `b.rs` keeps its content.
    let ignores_case = root.join("B.RS").exists();
    let result = rename(root, Path::new("A.rs"), "B.rs");
    assert_eq!(result.is_err(), ignores_case);
    assert_eq!(read(&root.join("b.rs")), "b");
}

#[test]
fn names_must_be_one_component() {
    for name in ["", ".", "..", "a/b", ".git", "nul\0"] {
        assert!(name_problem(name).is_some(), "{name:?}");
    }
    for name in ["a", ".env", "a b.txt", "..rc", "ünï"] {
        assert_eq!(name_problem(name), None, "{name:?}");
    }
    let dir = root();
    let root = dir.path();
    for name in ["", "..", "../x", "src/x"] {
        assert!(rename(root, Path::new("a.rs"), name).is_err(), "{name:?}");
        assert!(
            create_folder(root, Path::new(""), name).is_err(),
            "{name:?}"
        );
    }
    assert_eq!(read(&root.join("a.rs")), "a");
}

#[test]
fn nothing_leaves_the_root_or_enters_git() {
    let outer = tempfile::TempDir::new().unwrap();
    let root = outer.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("a.rs"), "a").unwrap();
    std::fs::create_dir(outer.path().join("outside")).unwrap();
    std::fs::write(outer.path().join("outside/secret"), "s").unwrap();

    // `.GIT` is the same folder as `.git` where the volume ignores case.
    for path in [
        "../x",
        "src/../../x",
        "/etc/x",
        ".git/x",
        "src/.git/x",
        ".GIT/x",
        "src/.Git/hooks/x",
        "",
        ".",
        "./",
        "./../x",
    ] {
        let err = message(create_file(&root, Path::new(path)));
        assert!(
            err.contains("leaves the folder") || err.contains(".git") || err.contains("itself"),
            "{path:?}: {err}"
        );
    }
    assert!(create_folder(&root, Path::new(".git"), "hooks2").is_err());
    // `.` segments stay inside the root.
    let made = create_file(&root, Path::new("./sub/./dot.rs")).unwrap();
    assert_eq!(made, root.join("sub/dot.rs"));
    assert!(create_folder(&root, Path::new(".GIT"), "hooks2").is_err());
    assert!(create_folder(&root, Path::new(""), ".Git").is_err());
    assert!(rename(&root, Path::new("a.rs"), ".GIT").is_err());
    assert!(create_folder(&root, Path::new(".."), "x").is_err());
    assert!(rename(&root, Path::new(".git"), "git").is_err());
    assert!(rename(&root, Path::new("../outside"), "inside").is_err());
    assert!(duplicate(&root, Path::new("../outside/secret")).is_err());
    assert!(delete(&root, Path::new("../outside")).is_err());
    assert!(delete(&root, Path::new(".git")).is_err());
    assert!(delete(&root, Path::new("")).is_err());
    assert!(!outer.path().join("x").exists());
    assert!(!root.join(".git/x").exists() && !root.join(".git/hooks2").exists());
    assert!(root.join(".git").is_dir() && outer.path().join("outside/secret").exists());

    #[cfg(unix)]
    {
        // A link to a folder outside: nothing is made, renamed or deleted through it.
        std::os::unix::fs::symlink(outer.path().join("outside"), root.join("link")).unwrap();
        let err = message(create_file(&root, Path::new("link/new.rs")));
        assert!(err.contains("symbolic link"), "{err}");
        assert!(create_file(&root, Path::new("link/deep/new.rs")).is_err());
        assert!(create_folder(&root, Path::new("link"), "dir").is_err());
        assert!(rename(&root, Path::new("link/secret"), "public").is_err());
        assert!(duplicate(&root, Path::new("link/secret")).is_err());
        assert!(delete(&root, Path::new("link/secret")).is_err());
        let outside: Vec<_> = std::fs::read_dir(outer.path().join("outside"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(outside, ["secret"]);

        // The link itself is a name in the folder: deleting it leaves its target alone.
        assert!(duplicate(&root, Path::new("link")).is_err());
        delete(&root, Path::new("link")).unwrap();
        assert!(!exists(&root.join("link")));
        assert_eq!(read(&outer.path().join("outside/secret")), "s");
    }
}

#[test]
fn a_write_stays_inside_the_root_and_never_through_a_link() {
    let outer = tempfile::TempDir::new().unwrap();
    let root = outer.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(outer.path().join("secret"), "s").unwrap();
    let written = write_file(&root, Path::new("docs/a.md"), b"one").unwrap();
    assert_eq!(read(&written), "one");
    // Content writes replace what is there.
    write_file(&root, Path::new("docs/a.md"), b"two").unwrap();
    assert_eq!(read(&written), "two");
    let leftovers = std::fs::read_dir(root.join("docs")).unwrap().count();
    assert_eq!(leftovers, 1, "no staging file is left behind");
    #[cfg(unix)]
    {
        // A script stays a script.
        use std::os::unix::fs::PermissionsExt;
        let script = write_file(&root, Path::new("run.sh"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        write_file(&root, Path::new("run.sh"), b"#!/bin/sh\necho\n").unwrap();
        let mode = std::fs::metadata(&script).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(read(&script), "#!/bin/sh\necho\n");
    }
    for path in ["../x", "/etc/x", ".git/config", "", "docs"] {
        assert!(
            write_file(&root, Path::new(path), b"x").is_err(),
            "{path:?}"
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outer.path().join("secret"), root.join("link")).unwrap();
        let err = message(write_file(&root, Path::new("link"), b"x"));
        assert!(err.contains("symbolic link"), "{err}");
        assert_eq!(read(&outer.path().join("secret")), "s");
    }
    assert!(!outer.path().join("x").exists());
}

#[test]
fn a_new_file_makes_the_folders_it_names() {
    let dir = root();
    let root = dir.path();
    let made = create_file(root, Path::new("docs/guide/intro.md")).unwrap();
    assert_eq!(made, root.join("docs/guide/intro.md"));
    assert_eq!(read(&made), "");
    // Into a folder that exists, and a folder beside it.
    create_file(root, Path::new("src/main.rs")).unwrap();
    let folder = create_folder(root, Path::new("src"), "bin").unwrap();
    assert!(folder.is_dir());
    assert_eq!(relative_to(root, &folder), Some(Path::new("src/bin")));
    assert_eq!(relative_to(root, root), None);
    assert_eq!(relative_to(root, Path::new("/elsewhere/x")), None);
}

#[test]
fn copies_are_numbered_and_keep_the_extension() {
    assert_eq!(copy_name("a.rs", 1), "a copy.rs");
    assert_eq!(copy_name("a.rs", 2), "a copy 2.rs");
    assert_eq!(copy_name("Makefile", 1), "Makefile copy");
    assert_eq!(copy_name(".env", 3), ".env copy 3");
    assert_eq!(copy_name("a.tar.gz", 1), "a.tar copy.gz");

    let dir = root();
    let root = dir.path();
    let first = duplicate(root, Path::new("a.rs")).unwrap();
    let second = duplicate(root, Path::new("a.rs")).unwrap();
    assert_eq!(first, root.join("a copy.rs"));
    assert_eq!(second, root.join("a copy 2.rs"));
    assert_eq!((read(&first), read(&second)), ("a".into(), "a".into()));
    let nested = duplicate(root, Path::new("src/lib.rs")).unwrap();
    assert_eq!(nested, root.join("src/lib copy.rs"));
    assert!(
        duplicate(root, Path::new("src")).is_err(),
        "folders are not copied"
    );
}

#[test]
fn delete_removes_a_file_or_a_whole_folder() {
    let dir = root();
    let root = dir.path();
    std::fs::create_dir(root.join("src/deep")).unwrap();
    std::fs::write(root.join("src/deep/x"), "").unwrap();
    assert_eq!(count_files(&root.join("src")), 2);
    delete(root, Path::new("a.rs")).unwrap();
    delete(root, Path::new("src")).unwrap();
    assert!(!root.join("a.rs").exists() && !root.join("src").exists());
    assert!(root.join("b.rs").exists());
    let err = message(delete(root, Path::new("a.rs")));
    assert!(err.contains("no longer exists"), "{err}");
}

#[test]
fn move_entry_moves_files_and_folders_and_blocks_cycles_and_collisions() {
    let dir = root();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::create_dir_all(root.join("pkg/sub")).unwrap();
    std::fs::write(root.join("pkg/sub/mod.rs"), "pkg_mod").unwrap();

    // Move file into folder.
    let moved_file = move_entry(root, Path::new("a.rs"), root, Path::new("src")).unwrap();
    assert_eq!(moved_file, root.join("src/a.rs"));
    assert!(!root.join("a.rs").exists());
    assert_eq!(read(&moved_file), "a");

    // Moving to its current parent is refused as a no-op.
    let same_dir = message(move_entry(
        root,
        Path::new("src/a.rs"),
        root,
        Path::new("src"),
    ));
    assert!(same_dir.contains("already in"), "{same_dir}");

    // Existing destination name is never overwritten.
    std::fs::write(root.join("b_in_src.rs"), "keep").unwrap();
    let _ = rename(root, Path::new("b_in_src.rs"), "lib_dup.rs").unwrap();
    std::fs::write(root.join("lib.rs"), "other").unwrap();
    let exists_err = message(move_entry(
        root,
        Path::new("lib.rs"),
        root,
        Path::new("src"),
    ));
    assert!(exists_err.contains("already exists"), "{exists_err}");
    assert_eq!(read(&root.join("src/lib.rs")), "lib");

    // Moving a folder into itself or its own descendant is refused.
    let self_err = message(move_entry(root, Path::new("src"), root, Path::new("src")));
    assert!(self_err.contains("into itself"), "{self_err}");
    let desc_err = message(move_entry(
        root,
        Path::new("src"),
        root,
        Path::new("src/nested"),
    ));
    assert!(desc_err.contains("into itself"), "{desc_err}");

    // Moving a whole folder into another folder preserves nested contents.
    let moved_dir = move_entry(root, Path::new("pkg"), root, Path::new("src/nested")).unwrap();
    assert_eq!(moved_dir, root.join("src/nested/pkg"));
    assert!(!root.join("pkg").exists());
    assert_eq!(read(&moved_dir.join("sub/mod.rs")), "pkg_mod");

    // Moving back up to workspace root works cleanly.
    let back_up = move_entry(root, Path::new("src/nested/pkg"), root, Path::new("")).unwrap();
    assert_eq!(back_up, root.join("pkg"));
    assert_eq!(read(&root.join("pkg/sub/mod.rs")), "pkg_mod");
}

#[test]
fn copy_into_dir_copies_files_and_folders_with_numbered_disambiguation() {
    let dir = root();
    let root = dir.path();
    let ext = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(ext.path().join("feature/.git")).unwrap();
    std::fs::write(ext.path().join("feature/.git/HEAD"), "ignored").unwrap();
    std::fs::write(ext.path().join("feature/index.ts"), "export const x = 1;").unwrap();

    // Copy external folder into `src/`, skipping `.git`.
    let imported = copy_into_dir(&ext.path().join("feature"), root, Path::new("src")).unwrap();
    assert_eq!(imported, root.join("src/feature"));
    assert_eq!(read(&imported.join("index.ts")), "export const x = 1;");
    assert!(!imported.join(".git").exists());

    // Importing again disambiguates with `copy` instead of overwriting.
    let imported2 = copy_into_dir(&ext.path().join("feature"), root, Path::new("src")).unwrap();
    assert_eq!(imported2, root.join("src/feature copy"));
    assert_eq!(read(&imported2.join("index.ts")), "export const x = 1;");

    // Copying a folder into its own descendant is refused.
    let cycle = message(copy_into_dir(
        &root.join("src"),
        root,
        Path::new("src/feature"),
    ));
    assert!(cycle.contains("into itself"), "{cycle}");
}

#[test]
fn create_only_publishes_once_and_preserves_existing_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("nested/note");
    save_content(dir.path(), file, b"original", true).unwrap();
    assert!(save_content(dir.path(), file, b"replacement", true).is_err());
    assert_eq!(std::fs::read(dir.path().join(file)).unwrap(), b"original");
}

#[cfg(unix)]
#[test]
fn hard_linked_file_saves_in_place_preserving_inode_and_updating_both_links() {
    use std::os::unix::fs::MetadataExt as _;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let link_a = write_file(root, Path::new("a.txt"), b"initial content").unwrap();
    let link_b = root.join("b.txt");
    std::fs::hard_link(&link_a, &link_b).unwrap();

    let meta_before = std::fs::metadata(&link_a).unwrap();
    assert_eq!(meta_before.nlink(), 2);
    let ino_before = meta_before.ino();

    // Longer rewrite exercises the in-place write + sync_all fallback without replacing the inode.
    write_file(root, Path::new("a.txt"), b"updated in-place payload").unwrap();
    assert_eq!(std::fs::metadata(&link_a).unwrap().ino(), ino_before);
    assert_eq!(std::fs::metadata(&link_b).unwrap().ino(), ino_before);
    assert_eq!(read(&link_a), "updated in-place payload");
    assert_eq!(read(&link_b), "updated in-place payload");

    // Shorter rewrite must truncate cleanly with no trailing bytes or stray staging files.
    write_file(root, Path::new("a.txt"), b"ok").unwrap();
    assert_eq!(std::fs::metadata(&link_a).unwrap().ino(), ino_before);
    assert_eq!(std::fs::metadata(&link_b).unwrap().ino(), ino_before);
    assert_eq!(read(&link_a), "ok");
    assert_eq!(read(&link_b), "ok");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 2);
}
