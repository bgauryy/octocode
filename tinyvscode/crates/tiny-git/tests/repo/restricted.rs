//! Restricted mode: a folder that is not trusted runs none of the programs it configures.

use std::fs;
use std::path::Path;

use tempfile::TempDir;
use tiny_git::{DiffKind, PatchAction, Repo};

use crate::common::{edited, git, only_change, repo_with_commit};

/// A repository whose own configuration names programs: a file-system monitor that `git
/// status` runs and a hook that `git commit` runs. Each program creates a marker file.
#[cfg(unix)]
fn repo_with_planted_programs() -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let (dir, _) = repo_with_commit();
    let script = |name: &str, marker: &Path| {
        let path = dir.path().join(".git").join(name);
        fs::write(&path, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let monitor_ran = dir.path().join(".git/monitor-ran");
    let hook_ran = dir.path().join(".git/hook-ran");
    let monitor = script("monitor.sh", &monitor_ran);
    git(
        dir.path(),
        &["config", "core.fsmonitor", monitor.to_str().unwrap()],
    );
    script("hooks/pre-commit", &hook_ran);
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    (dir, monitor_ran, hook_ran)
}

#[cfg(unix)]
#[test]
fn restricted_repository_runs_none_of_its_programs() {
    let (dir, monitor_ran, hook_ran) = repo_with_planted_programs();
    let repo = Repo::discover_as(dir.path(), true).unwrap();
    assert!(repo.is_restricted());

    let change = only_change(&repo);
    let diff = repo.diff(&change, DiffKind::Unstaged).unwrap();
    assert_eq!(diff.hunks.len(), 2);
    repo.stage(&["f.txt"]).unwrap();
    repo.unstage(&["f.txt"]).unwrap();
    repo.apply_hunk(&diff, 0, PatchAction::Stage).unwrap();
    assert!(repo.branches().unwrap().contains(&"main".to_owned()));
    assert!(!monitor_ran.exists(), "the file-system monitor ran");

    let err = repo.commit("no", false).unwrap_err().to_string();
    assert!(err.contains("restricted"), "{err}");
    let err = repo
        .sync(tiny_git::SyncVerb::Fetch)
        .unwrap_err()
        .to_string();
    assert!(err.contains("restricted"), "{err}");
    assert!(!hook_ran.exists(), "the hook ran");

    // The control: once trusted, the same calls do run them, so the markers can appear.
    repo.set_restricted(false);
    repo.status().unwrap();
    assert!(monitor_ran.exists(), "git did not run the planted monitor");
    repo.commit("yes", false).unwrap();
    assert!(hook_ran.exists(), "git did not run the planted hook");
}

#[cfg(unix)]
#[test]
fn restricted_repository_with_filters_is_not_read() {
    let (dir, _) = repo_with_commit();
    let marker = dir.path().join(".git/filter-ran");
    git(
        dir.path(),
        &[
            "config",
            "filter.plant.clean",
            &format!("touch '{}'; cat", marker.display()),
        ],
    );
    fs::write(dir.path().join(".gitattributes"), "*.txt filter=plant\n").unwrap();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();

    let repo = Repo::discover_as(dir.path(), true).unwrap();
    let err = repo.status().unwrap_err().to_string();
    assert!(err.contains("filter.plant.clean"), "{err}");
    assert!(repo.stage(&["f.txt"]).is_err());
    assert!(!marker.exists(), "the filter ran");

    repo.set_restricted(false);
    repo.stage(&["f.txt"]).unwrap();
    assert!(marker.exists(), "git did not run the planted filter");
}

/// A filter defined in the per-worktree configuration file, where `git config --local` does
/// not look.
#[cfg(unix)]
#[test]
fn restricted_repository_with_a_worktree_filter_is_not_read() {
    let (dir, _) = repo_with_commit();
    let marker = dir.path().join(".git/worktree-filter-ran");
    git(dir.path(), &["config", "extensions.worktreeConfig", "true"]);
    git(
        dir.path(),
        &[
            "config",
            "--worktree",
            "filter.plant.clean",
            &format!("touch '{}'; cat", marker.display()),
        ],
    );
    fs::write(dir.path().join(".gitattributes"), "*.txt filter=plant\n").unwrap();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();

    let repo = Repo::discover_as(dir.path(), true).unwrap();
    assert!(
        repo.status().is_err(),
        "the folder's filter was not noticed"
    );
    assert!(!marker.exists(), "the filter ran");

    repo.set_restricted(false);
    repo.stage(&["f.txt"]).unwrap();
    assert!(marker.exists(), "git did not run the planted filter");
}

/// A signed commit and a configuration that makes `git log` verify signatures with a
/// program of the folder's choosing.
#[cfg(unix)]
#[test]
fn restricted_repository_does_not_verify_signatures_with_its_program() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, _) = repo_with_commit();
    let marker = dir.path().join(".git/gpg-ran");
    let program = dir.path().join(".git/fake-gpg.sh");
    // Enough of gpg for git to accept a signature from it and to ask it to verify one.
    let script = format!(
        "#!/bin/sh\ntouch '{}'\necho '[GNUPG:] SIG_CREATED D' >&2\n\
         printf -- '-----BEGIN PGP SIGNATURE-----\\nfake\\n-----END PGP SIGNATURE-----\\n'\n",
        marker.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        dir.path(),
        &["config", "gpg.program", program.to_str().unwrap()],
    );
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    git(dir.path(), &["commit", "-q", "-S", "-am", "signed"]);
    git(dir.path(), &["config", "log.showSignature", "true"]);
    fs::remove_file(&marker).unwrap();

    let repo = Repo::discover_as(dir.path(), true).unwrap();
    assert_eq!(repo.log(5).unwrap().len(), 2);
    assert_eq!(repo.last_commit_message().unwrap(), "signed");
    assert!(!repo.files().unwrap().is_empty());
    assert!(!marker.exists(), "the signature program ran");

    repo.set_restricted(false);
    repo.log(5).unwrap();
    assert!(
        marker.exists(),
        "git did not run the planted signature program"
    );
}
