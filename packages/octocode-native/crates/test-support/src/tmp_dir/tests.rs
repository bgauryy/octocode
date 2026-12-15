use super::{TmpDir, scratch_root_from_home};
use std::path::Path;

#[test]
fn tmp_dir_uses_home_octocode_tmp_with_owner_only_permissions_and_cleans_up_on_drop() {
    let created_path = {
        let dir = TmpDir::new();
        let written = dir.write("nested/sample.txt", "hello");
        assert!(written.is_file());
        let shown = dir.path();
        assert!(
            shown.contains(".octocode/tmp/test-support/octocode-test-")
                || shown.contains(".octocode\\tmp\\test-support\\octocode-test-"),
            "expected ~/.octocode/tmp/test-support scratch path, got: {shown}"
        );
        assert!(
            !dir.0
                .ancestors()
                .any(|ancestor| ancestor.join(".git").exists() || ancestor.join(".jj").exists()),
            "TmpDir must have no .git/.jj ancestor so IgnoreRules treats it as outside a repository"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let parent = dir.0.parent().expect("scratch parent");
            let parent_mode = std::fs::metadata(parent)
                .expect("parent metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(parent_mode, 0o700, "scratch root must be 0o700");
            let dir_mode = std::fs::metadata(&dir.0)
                .expect("dir metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700, "temp dir must be 0o700");
        }
        dir.0.clone()
    };
    assert!(
        !created_path.exists(),
        "TmpDir must remove directory on drop"
    );
}

#[test]
fn scratch_root_from_home_resolves_clean_home_and_rejects_repository_or_missing_paths() {
    let outside = tempfile::tempdir().expect("outside tempdir");
    let clean_home = outside.path().join("home");
    std::fs::create_dir_all(&clean_home).expect("create clean_home");
    assert_eq!(
        scratch_root_from_home(&clean_home),
        Some(clean_home.join(".octocode/tmp/test-support"))
    );

    assert_eq!(
        scratch_root_from_home(&outside.path().join("missing-home")),
        None
    );
    assert_eq!(scratch_root_from_home(Path::new("relative/home")), None);

    let repo_root = outside.path().join("repo");
    let home_inside_repo = repo_root.join("nested-home");
    std::fs::create_dir_all(repo_root.join(".git")).expect("create .git");
    std::fs::create_dir_all(&home_inside_repo).expect("create home_inside_repo");
    assert_eq!(scratch_root_from_home(&home_inside_repo), None);
}
