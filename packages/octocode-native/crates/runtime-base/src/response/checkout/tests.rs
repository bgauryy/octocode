use super::*;
use serde_json::json;
use std::fs;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// A work tree at `dir` whose `HEAD` holds `head`, with one source file.
fn work_tree(dir: &Path, head: &str) -> String {
    fs::create_dir_all(dir.join(".git")).expect("git dir");
    fs::write(dir.join(".git/HEAD"), format!("{head}\n")).expect("HEAD");
    fs::create_dir_all(dir.join("src")).expect("src");
    let file = dir.join("src/lib.rs");
    fs::write(&file, "fn main() {}\n").expect("source");
    file.to_string_lossy().into_owned()
}

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path().canonicalize().expect("canonical workspace");
    (dir, root)
}

#[test]
fn a_row_in_one_work_tree_states_its_checked_out_commit() {
    let (_dir, root) = workspace();
    let file = work_tree(&root.join("repo"), SHA);
    let paths = crate::test_support::workspace_policy(&root);
    let row = json!({"files":[{"path":file,"matches":[{"line":1}]}]});
    assert_eq!(
        checkout_commit(&row, &paths, &Value::Null).as_deref(),
        Some(SHA)
    );
    // A row naming no path takes the asked one; an error row states none.
    let asked = json!({"path": root.join("repo/src").to_string_lossy()});
    assert_eq!(
        checkout_commit(&json!({"matchCount":0}), &paths, &asked).as_deref(),
        Some(SHA)
    );
}

/// A branch checkout with an `origin` remote: `HEAD` on `branch`, the ref
/// loose, the remote's `url` as `url` writes it in the config.
fn clone_of(dir: &Path, branch: &str, url: &str) -> String {
    let file = work_tree(dir, &format!("ref: refs/heads/{branch}"));
    let reference = dir.join(".git/refs/heads").join(branch);
    fs::create_dir_all(reference.parent().expect("ref folder")).expect("refs");
    fs::write(reference, format!("{SHA}\n")).expect("ref");
    fs::write(
        dir.join(".git/config"),
        format!(
            "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://example.com/up/stream.git\n[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch \"{branch}\"]\n\tremote = origin\n"
        ),
    )
    .expect("config");
    file
}

fn stated(row: &Value, paths: &PathPolicy, asked: &Value) -> Value {
    let mut fields = Map::new();
    if let Some(checkout) = checkout(row, paths, asked) {
        checkout.state(&mut fields);
    }
    Value::Object(fields)
}

#[test]
fn a_branch_checkout_states_its_commit_branch_and_origin() {
    let (_dir, root) = workspace();
    let file = clone_of(
        &root.join("repo"),
        "feature/x",
        "https://github.com/django/django.git",
    );
    let detached = work_tree(&root.join("detached"), SHA);
    let paths = crate::test_support::workspace_policy(&root);
    assert_eq!(
        stated(&json!({"path":file}), &paths, &Value::Null),
        json!({"commitSha":SHA,"ref":"feature/x","remote":"github.com/django/django","upstream":"no origin/feature/x"})
    );
    // A detached HEAD is on no branch, and no remote is no repository:
    // neither is guessed.
    assert_eq!(
        stated(&json!({"path":detached}), &paths, &Value::Null),
        json!({"commitSha":SHA})
    );
}

/// An error row names no evidence, so the path it was asked decides: a
/// refused read inside `.git` states the checkout it was after.
#[test]
fn an_error_row_states_the_checkout_of_the_asked_path() {
    let (_dir, root) = workspace();
    let file = clone_of(
        &root.join("repo"),
        "main",
        "git@github.com:django/django.git",
    );
    let paths = crate::test_support::workspace_policy(&root);
    let on_file = stated(&json!({"path":file}), &paths, &Value::Null);
    for asked in [
        "repo/.git",
        "repo/.git/config",
        "repo/.git/refs/heads",
        "repo/src/gone.rs",
    ] {
        let asked = json!({"path": root.join(asked).to_string_lossy()});
        // The row's own `path` is a shown name, not evidence.
        let refused = json!({"errorCode":"pathPolicyDenied","path":"elsewhere/.git"});
        assert_eq!(stated(&refused, &paths, &asked), on_file, "{asked}");
    }
    assert!(
        on_file["remote"].is_string() && on_file["ref"].is_string(),
        "{on_file}"
    );
}

/// A row that failed on its own request (`invalidInput`) or on time
/// (`timeout`) read nothing a citation names: it states no checkout, while
/// a refused read still states the one it was after.
#[test]
fn a_row_that_failed_on_its_request_or_its_time_states_no_checkout() {
    let (_dir, root) = workspace();
    let file = clone_of(&root.join("repo"), "main", "git@github.com:o/r.git");
    let paths = crate::test_support::workspace_policy(&root);
    let asked = json!({"path": file});
    for code in ["invalidInput", "timeout"] {
        let failed = json!({"errorCode": code, "error": "x"});
        assert_eq!(stated(&failed, &paths, &asked), json!({}), "{code}");
    }
    let refused = json!({"errorCode": "pathPolicyDenied", "error": "x"});
    assert!(
        stated(&refused, &paths, &asked)["commitSha"].is_string(),
        "a refused read states its checkout"
    );
}

/// Whatever form the remote takes, only its host and path are stated: user
/// information, a scheme, a query or a fragment never leave the config.
#[test]
fn a_remote_is_stated_as_host_and_path_without_user_information() {
    const SECRET: &str = "ghp_tok3nValue";
    let (_dir, root) = workspace();
    let urls = [
        format!("https://user:{SECRET}@GitHub.com/o/r.git"),
        format!("https://{SECRET}@github.com/o/r"),
        format!("https://user:p@ss{SECRET}@github.com/o/r.git/"),
        format!("ssh://git:{SECRET}@github.com/o/r.git"),
        format!("{SECRET}@github.com:o/r.git"),
        format!("https://github.com/o/r.git?token={SECRET}"),
        format!("https://github.com/o/r#{SECRET}"),
        format!("\"https://user:{SECRET}@github.com/o/r.git\" ; {SECRET}"),
        "git://github.com/o/r.git # the mirror".to_owned(),
    ];
    let paths = crate::test_support::workspace_policy(&root);
    for (index, url) in urls.iter().enumerate() {
        let file = clone_of(&root.join(format!("repo{index}")), "main", url);
        let found = checkout(&json!({"path":file}), &paths, &Value::Null).expect("checkout");
        assert_eq!(found.remote.as_deref(), Some("github.com/o/r"), "{url}");
    }
    // A remote on this machine names a path, never a repository; a user
    // name with nothing after it names none either.
    for (index, url) in [
        "/srv/git/r.git",
        "../r",
        "file:///srv/git/r.git",
        "C:\\git\\r",
        "user@host",
    ]
    .iter()
    .enumerate()
    {
        let file = clone_of(&root.join(format!("local{index}")), "main", url);
        let found = checkout(&json!({"path":file}), &paths, &Value::Null).expect("checkout");
        assert_eq!(found.remote, None, "{url}");
        assert_eq!(found.reference.as_deref(), Some("main"), "{url}");
    }
}

/// A row that states its own commit keeps it; a branch and remote read with
/// another commit would describe a different state, so they stay unsaid.
#[test]
fn a_row_with_its_own_commit_takes_no_branch_or_remote_of_another() {
    let found = Checkout {
        commit_sha: SHA.to_owned(),
        reference: Some("main".to_owned()),
        remote: Some("github.com/o/r".to_owned()),
        upstream: Some(format!("origin/main at {OTHER}")),
        file: Some(FileAtCommit {
            repo_path: Some("src/lib.rs".to_owned()),
            worktree: Some(Worktree::Modified),
        }),
        files: Vec::new(),
    };
    let mut other = json!({"commitSha": OTHER});
    found.clone().state(other.as_object_mut().expect("row"));
    assert_eq!(other, json!({"commitSha": OTHER}));
    let mut same = json!({"commitSha": SHA});
    found.state(same.as_object_mut().expect("row"));
    assert_eq!(
        same,
        json!({"commitSha":SHA,"ref":"main","remote":"github.com/o/r","upstream":format!("origin/main at {OTHER}"),"worktree":"modified","repoPath":"src/lib.rs"})
    );
}

#[test]
fn a_branch_resolves_from_its_loose_ref_or_packed_refs() {
    let (_dir, root) = workspace();
    let loose = work_tree(&root.join("loose"), "ref: refs/heads/main");
    fs::create_dir_all(root.join("loose/.git/refs/heads")).expect("refs");
    fs::write(root.join("loose/.git/refs/heads/main"), format!("{SHA}\n")).expect("ref");
    let packed = work_tree(&root.join("packed"), "ref: refs/heads/dev");
    fs::write(
        root.join("packed/.git/packed-refs"),
        format!(
            "# pack-refs with: peeled\n{SHA} refs/heads/main\n{OTHER} refs/heads/dev\n^{SHA}\n"
        ),
    )
    .expect("packed-refs");
    let paths = crate::test_support::workspace_policy(&root);
    let commit = |file: &str| checkout_commit(&json!({"path":file}), &paths, &Value::Null);
    assert_eq!(commit(&loose).as_deref(), Some(SHA));
    assert_eq!(commit(&packed).as_deref(), Some(OTHER));
}

#[test]
fn a_linked_work_tree_reads_its_own_head_and_the_shared_refs() {
    let (_dir, root) = workspace();
    work_tree(&root.join("main"), "ref: refs/heads/main");
    let linked_git = root.join("main/.git/worktrees/feature");
    fs::create_dir_all(&linked_git).expect("linked git dir");
    fs::write(linked_git.join("HEAD"), "ref: refs/heads/feature\n").expect("HEAD");
    fs::write(linked_git.join("commondir"), "../..\n").expect("commondir");
    fs::create_dir_all(root.join("main/.git/refs/heads")).expect("refs");
    fs::write(
        root.join("main/.git/refs/heads/feature"),
        format!("{OTHER}\n"),
    )
    .expect("ref");
    let tree = root.join("feature");
    fs::create_dir_all(tree.join("src")).expect("src");
    fs::write(
        tree.join(".git"),
        format!("gitdir: {}\n", linked_git.display()),
    )
    .expect(".git file");
    fs::write(tree.join("src/lib.rs"), "\n").expect("source");
    let paths = crate::test_support::workspace_policy(&root);
    let row = json!({"path": tree.join("src/lib.rs").to_string_lossy()});
    assert_eq!(
        checkout_commit(&row, &paths, &Value::Null).as_deref(),
        Some(OTHER)
    );
    // Its branch is its own; the remote is the repository's, shared.
    fs::write(
        root.join("main/.git/config"),
        "[remote \"origin\"]\n\turl = https://example.com/o/r.git\n",
    )
    .expect("config");
    let found = checkout(&row, &paths, &Value::Null).expect("checkout");
    assert_eq!(found.reference.as_deref(), Some("feature"));
    assert_eq!(found.remote.as_deref(), Some("example.com/o/r"));
}

#[test]
fn paths_in_several_work_trees_or_none_state_no_commit() {
    let (_dir, root) = workspace();
    let one = work_tree(&root.join("one"), SHA);
    let two = work_tree(&root.join("two"), OTHER);
    let loose = root.join("loose.rs");
    fs::write(&loose, "\n").expect("untracked file");
    let paths = crate::test_support::workspace_policy(&root);
    let row = json!({"files":[{"path":one},{"path":two}]});
    assert_eq!(checkout_commit(&row, &paths, &Value::Null), None);
    let outside = json!({"files":[{"path":one},{"path":loose.to_string_lossy()}]});
    assert_eq!(checkout_commit(&outside, &paths, &Value::Null), None);
    // What a walk skipped elsewhere is not evidence of the row.
    let skipped = json!({"files":[{"path":one}],"skippedPaths":{"entries":[{"path":two}]}});
    assert_eq!(
        checkout_commit(&skipped, &paths, &Value::Null).as_deref(),
        Some(SHA)
    );
}

#[test]
fn a_work_tree_above_the_allowed_roots_is_never_read() {
    let (_dir, outer) = workspace();
    let file = work_tree(&outer, SHA);
    // The workspace is a folder inside the outer work tree, without its own.
    let paths = crate::test_support::workspace_policy(&outer.join("src"));
    assert_eq!(
        checkout_commit(&json!({"path":file}), &paths, &Value::Null),
        None
    );
}

#[test]
fn a_head_that_climbs_out_of_refs_or_holds_no_object_id_states_nothing() {
    let (_dir, root) = workspace();
    let climbs = work_tree(&root.join("climbs"), "ref: refs/../../secret");
    fs::write(root.join("climbs/secret"), format!("{SHA}\n")).expect("file");
    let unborn = work_tree(&root.join("unborn"), "ref: refs/heads/main");
    let garbage = work_tree(&root.join("garbage"), "not an id");
    let paths = crate::test_support::workspace_policy(&root);
    for file in [climbs, unborn, garbage] {
        assert_eq!(
            checkout_commit(&json!({"path":file}), &paths, &Value::Null),
            None,
            "{file}"
        );
    }
}

fn git(dir: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Octocode Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Octocode Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A row naming one file states that file against the commit it names,
/// read from the repository's own objects, loose and then packed (deltas
/// resolved): nothing for a committed file as read, `modified` for an edit
/// (staged or not), `untracked` and `ignored` for a path the commit lacks,
/// and the file's path in its repository, here a repository nested in the
/// workspace.
#[test]
fn a_one_file_row_states_the_file_against_its_commit() {
    let (_dir, root) = workspace();
    let repo = root.join("vendor/lib");
    fs::create_dir_all(repo.join("src")).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    let base: String = (0..400).map(|at| format!("line {at}\n")).collect();
    for name in ["clean.txt", "edited.txt", "staged.txt", "src/deep.txt"] {
        fs::write(repo.join(name), &base).expect("file");
    }
    fs::write(repo.join(".gitignore"), "build/\n").expect("ignore");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    // A second commit of near content: a pack stores it as a delta.
    fs::write(repo.join("src/deep.txt"), format!("{base}more\n")).expect("file");
    git(&repo, &["commit", "-q", "-am", "two"]);
    fs::write(repo.join("edited.txt"), format!("{base}edit\n")).expect("edit");
    fs::write(repo.join("staged.txt"), format!("{base}staged\n")).expect("edit");
    git(&repo, &["add", "staged.txt"]);
    fs::write(repo.join("new.txt"), "new\n").expect("new");
    fs::create_dir_all(repo.join("build")).expect("build");
    fs::write(repo.join("build/out.txt"), "out\n").expect("out");
    let paths = crate::test_support::workspace_policy(&root);
    let state = |name: &str| {
        let file = repo.join(name).to_string_lossy().into_owned();
        let found = file_checkout(&json!({"path": file}), &paths, &json!({"path": file}))
            .and_then(|checkout| checkout.file)
            .expect("file facts");
        (found.repo_path.unwrap_or_default(), found.worktree)
    };
    for packed in [false, true] {
        if packed {
            git(&repo, &["gc", "-q", "--aggressive"]);
            assert!(
                fs::read_dir(repo.join(".git/objects/pack"))
                    .expect("packs")
                    .flatten()
                    .any(|entry| entry.path().extension().is_some_and(|ext| ext == "idx")),
                "gc packed the objects"
            );
        }
        assert_eq!(
            state("clean.txt"),
            ("clean.txt".to_owned(), None),
            "{packed}"
        );
        assert_eq!(
            state("src/deep.txt"),
            ("src/deep.txt".to_owned(), None),
            "{packed}"
        );
        assert_eq!(state("edited.txt").1, Some(Worktree::Modified), "{packed}");
        assert_eq!(state("staged.txt").1, Some(Worktree::Modified), "{packed}");
        assert_eq!(state("new.txt").1, Some(Worktree::Untracked), "{packed}");
        assert_eq!(
            state("build/out.txt").1,
            Some(Worktree::Ignored),
            "{packed}"
        );
    }
    // Stated on the row beside the commit: `repoPath` only where the row's
    // path is not already it.
    let mut fields = Map::new();
    fields.insert("path".to_owned(), json!("vendor/lib/edited.txt"));
    let file = repo.join("edited.txt").to_string_lossy().into_owned();
    file_checkout(&json!({"path": file}), &paths, &json!({"path": file}))
        .expect("checkout")
        .state(&mut fields);
    assert_eq!(fields["worktree"], "modified");
    assert_eq!(fields["repoPath"], "edited.txt");
    // A row naming several files states no file facts, nor a search whose
    // page shows one file of its scope.
    let two = json!({"files": [{"path": repo.join("clean.txt")}, {"path": repo.join("new.txt")}]});
    let scope = json!({"path": repo.to_string_lossy()});
    assert_eq!(
        file_checkout(&two, &paths, &scope).and_then(|checkout| checkout.file),
        None
    );
    let one = json!({"files": [{"path": repo.join("clean.txt")}]});
    assert_eq!(
        file_checkout(&one, &paths, &scope).and_then(|checkout| checkout.file),
        None
    );
}

/// `repoPath` is stated only when the row names the file otherwise: a file
/// of the workspace's own repository is named by its path already.
#[test]
fn repo_path_is_stated_only_when_it_differs_from_the_path() {
    let (_dir, root) = workspace();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("a.txt"), "a\n").expect("file");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "one"]);
    let paths = crate::test_support::workspace_policy(&root);
    let file = root.join("a.txt").to_string_lossy().into_owned();
    let found = file_checkout(&json!({"path": file}), &paths, &json!({"path": file}))
        .and_then(|checkout| checkout.file)
        .expect("file facts");
    assert_eq!(
        found,
        FileAtCommit {
            repo_path: None,
            worktree: None
        }
    );
}

/// A read through a symlink is judged by its target: a tracked, clean
/// target states nothing of its own and names its path in the repository.
#[test]
fn a_symlinked_read_is_judged_by_its_target() {
    let (_dir, root) = workspace();
    let repo = root.join("repo");
    fs::create_dir_all(repo.join("docs")).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("docs/guide.md"), "# Guide\n").expect("file");
    fs::write(repo.join(".gitignore"), "links/\n").expect("ignore");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    fs::create_dir_all(repo.join("links")).expect("links");
    std::os::unix::fs::symlink(repo.join("docs/guide.md"), repo.join("links/guide.md"))
        .expect("symlink");
    let paths = crate::test_support::workspace_policy(&root);
    let link = repo.join("links/guide.md").to_string_lossy().into_owned();
    let found = file_checkout(&json!({"path": link}), &paths, &json!({"path": link}))
        .and_then(|checkout| checkout.file)
        .expect("file facts");
    assert_eq!(
        found,
        FileAtCommit {
            repo_path: Some("docs/guide.md".to_owned()),
            worktree: None
        }
    );
}

/// A branch whose remote-tracking ref is not at the checked-out commit says
/// where it is (a GitHub read at a local commit answers notFound); one never
/// pushed says it has none; one at the commit says nothing. Read from git's
/// own refs.
#[test]
fn a_branch_ahead_of_its_remote_tracking_ref_says_where_that_ref_is() {
    let (_dir, root) = workspace();
    let file = clone_of(&root.join("repo"), "main", "https://github.com/o/r.git");
    let paths = crate::test_support::workspace_policy(&root);
    let upstream =
        || checkout(&json!({"path": file}), &paths, &Value::Null).and_then(|c| c.upstream);
    assert_eq!(upstream().as_deref(), Some("no origin/main"));
    let tracking = root.join("repo/.git/refs/remotes/origin/main");
    fs::create_dir_all(tracking.parent().expect("refs")).expect("refs");
    fs::write(&tracking, format!("{OTHER}\n")).expect("ref");
    assert_eq!(upstream(), Some(format!("origin/main at {OTHER}")));
    fs::write(&tracking, format!("{SHA}\n")).expect("ref");
    assert_eq!(upstream(), None);
}

/// A row of several files states, on each file entry beside the lines read
/// from it, how that file differs from the row's commit, as a read of one
/// file states it on the row: a hit's citation at the commit is never
/// silently wrong. An entry with no lines read states nothing.
#[test]
fn a_row_of_several_files_states_each_files_worktree_on_its_entry() {
    let (_dir, root) = workspace();
    let repo = root.join("repo");
    fs::create_dir_all(repo.join("src")).expect("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    for name in ["clean.txt", "edited.txt", "src/deep.txt"] {
        fs::write(repo.join(name), "needle\n").expect("file");
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    fs::write(repo.join("edited.txt"), "needle edited\n").expect("edit");
    fs::write(repo.join("new.txt"), "needle\n").expect("new");
    fs::write(repo.join("listed.txt"), "needle\n").expect("listed");
    let paths = crate::test_support::workspace_policy(&root);
    let hit = |name: &str| json!({"path": repo.join(name), "matches": ["1:needle"]});
    let mut row = json!({"files": [
        hit("clean.txt"),
        hit("edited.txt"),
        hit("src/deep.txt"),
        hit("new.txt"),
        {"path": repo.join("listed.txt")}
    ]});
    let scope = json!({"path": repo.to_string_lossy()});
    let checkout = file_checkout(&row, &paths, &scope).expect("checkout");
    assert_eq!(checkout.file, None);
    let fields = row.as_object_mut().expect("row");
    checkout.state(fields);
    let states: Vec<Option<&str>> = fields["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|entry| entry.get("worktree").and_then(Value::as_str))
        .collect();
    assert_eq!(
        states,
        [
            None,
            Some(Worktree::Modified.as_str()),
            None,
            Some(Worktree::Untracked.as_str()),
            None
        ]
    );
}
