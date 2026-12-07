use std::path::Path;

use super::{MAX_WORKSPACE_ROOTS, WorkspaceSpec, is_workspace_file, strip_jsonc};

#[test]
fn strips_jsonc_comments_and_trailing_commas_preserving_strings() {
    let raw = r#"{
        // Top-level comment with "quotes"
        "name": "http://localhost:3000 /* keep */ ,]",
        /* Multi-line
           block comment */
        "folders": [
            { "path": "apps/web", "name": "Web App", },
            { "path": "../shared", },
        ],
    }"#;
    let dir = tempfile::TempDir::new().unwrap();
    let base = dir.path().join("mono");
    std::fs::create_dir_all(base.join("apps/web")).unwrap();
    std::fs::create_dir_all(dir.path().join("shared")).unwrap();

    let spec = WorkspaceSpec::parse_workspace_jsonc(&base, None, raw).unwrap();
    assert_eq!(spec.display_name(), "http://localhost:3000 /* keep */ ,]");
    let roots = spec.roots();
    assert_eq!(roots.len(), 2);
    assert_eq!(roots[0].display_name(), "Web App");
    assert_eq!(
        roots[0].path,
        std::fs::canonicalize(base.join("apps/web")).unwrap()
    );
    assert_eq!(
        roots[1].path,
        std::fs::canonicalize(dir.path().join("shared")).unwrap()
    );
    assert!(strip_jsonc(raw).contains("http://localhost:3000 /* keep */ ,]"));
}

#[test]
fn save_and_reload_code_workspace_round_trips_relative_and_external_roots() {
    let dir = tempfile::TempDir::new().unwrap();
    let repo_a = dir.path().join("alpha");
    let repo_b = dir.path().join("external/beta");
    std::fs::create_dir_all(&repo_a).unwrap();
    std::fs::create_dir_all(&repo_b).unwrap();

    let initial = WorkspaceSpec::SingleFolder(repo_a.clone())
        .with_added_folder(&repo_b)
        .unwrap();
    let ws_file = repo_a.join("fullstack.code-workspace");
    assert!(is_workspace_file(&ws_file));

    let saved = initial.save_workspace_file(&ws_file).unwrap();
    assert_eq!(saved.display_name(), "fullstack");
    assert!(saved.storage_key().starts_with("wsfile:"));

    let loaded = WorkspaceSpec::from_open_target(&ws_file).unwrap();
    assert_eq!(loaded.roots().len(), 2);
    assert_eq!(loaded.storage_key(), saved.storage_key());
}

#[test]
fn single_folder_key_matches_store_key_and_add_remove_promotes_and_demotes() {
    let dir = tempfile::TempDir::new().unwrap();
    let a = dir.path().join("one");
    let b = dir.path().join("two");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();

    let single = WorkspaceSpec::from_open_target(&a).unwrap();
    assert_eq!(single.storage_key(), crate::store::key(&a));

    // Adding duplicate is a no-op
    let dup = single.with_added_folder(&a.join(".")).unwrap();
    assert_eq!(dup, single);

    // Adding second folder promotes to ad-hoc MultiRoot
    let multi = single.with_added_folder(&b).unwrap();
    assert_eq!(multi.roots().len(), 2);
    assert!(multi.storage_key().starts_with("adhoc:"));
    assert_eq!(multi.display_name(), "one (+1)");

    // Removing second folder demotes ad-hoc MultiRoot back to SingleFolder
    let back = multi.with_removed_folder(&b);
    assert_eq!(back, single);

    // Removing last folder yields NoWorkspace
    assert_eq!(back.with_removed_folder(&a), WorkspaceSpec::NoWorkspace);
}

#[test]
fn enforces_max_workspace_roots_cap() {
    let mut spec = WorkspaceSpec::NoWorkspace;
    for idx in 0..MAX_WORKSPACE_ROOTS {
        spec = spec
            .with_added_folder(Path::new(&format!("/virtual/root-{idx}")))
            .unwrap();
    }
    assert_eq!(spec.roots().len(), MAX_WORKSPACE_ROOTS);
    assert!(
        spec.with_added_folder(Path::new("/virtual/overflow"))
            .is_err()
    );
}
