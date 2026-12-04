//! Fail-closed setup: home authorization, path-policy denials, and missing branch, endpoint or git.
use super::*;

/// A runner for paths that must refuse before git runs: invoking it fails
/// the test instead of reaching the network.
struct UnreachableGit;

impl GitRunner for UnreachableGit {
    fn run(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
    ) -> Result<GitOutput, GitError> {
        panic!("git must not run here: {request:?}")
    }

    fn run_nul_records(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        _record: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        panic!("git must not run here: {request:?}")
    }

    fn run_stream(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        _sink: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        panic!("git must not run here: {request:?}")
    }
}

/// A runner whose `git --version` prints `banner`; any other step fails the
/// test: a refused version must stop before git does real work.
struct VersionGit(&'static str);

impl GitRunner for VersionGit {
    fn run(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
    ) -> Result<GitOutput, GitError> {
        assert!(
            request.args.iter().any(|argument| argument == "--version"),
            "only the version check may run: {request:?}"
        );
        Ok(GitOutput {
            stdout: self.0.to_owned(),
            stderr: String::new(),
        })
    }

    fn run_nul_records(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        _record: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        panic!("git must not run here: {request:?}")
    }

    fn run_stream(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        _sink: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        panic!("git must not run here: {request:?}")
    }
}

/// The shared store needs per-worktree sparse checkout (git 2.36): an older
/// or unreadable git is refused, naming the floor, before any step runs.
#[test]
fn git_below_the_worktree_floor_is_unavailable() {
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let config = GitConfig::persistent(&home);
    let pinned = GhCloneRepoQuery {
        ref_: Some(reference(&"a".repeat(40))),
        ..query()
    };
    for banner in [
        "git version 2.35.1\n",
        "git version 1.9.5\n",
        "git version 2.0.windows.1\n",
        "not git\n",
    ] {
        let runner = VersionGit(banner);
        let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
        let error = execute_clone(&pinned, &context).expect_err(banner);
        assert_eq!(error.code, ErrorCode::GitUnavailable, "{banner}");
        assert!(
            error.message.contains("2.36"),
            "{banner}: {}",
            error.message
        );
    }
}

#[test]
fn git_at_or_above_the_worktree_floor_is_available() {
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let config = GitConfig::persistent(&home);
    for banner in [
        "git version 2.36.0\n",
        "git version 2.55.0 (Apple Git-155)\n",
        "git version 2.43.0.windows.1\n",
        "git version 3.0.0\n",
        "git version 2.36.0-rc1\n",
    ] {
        let runner = VersionGit(banner);
        let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
        prepare_clone(&context).expect(banner);
    }
}

#[test]
fn creates_a_new_configured_home_before_authorizing_the_clone_target() {
    let fixture = Fixture::shared();
    let root = test_support::Fixture::new();
    let home = root.0.join("new").join("home");
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(fixture.work.clone()),
        additional_roots: vec![home.clone()],
        ..Default::default()
    })
    .expect("policy");
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);

    assert!(!home.exists());
    let result = clone_pinned(&fixture, &query(), &context).expect("new home clone");
    assert!(home.is_dir());
    assert_eq!(result.location.commit_sha, fixture.first_commit);
    assert!(Path::new(&result.location.path).starts_with(home));
}

/// The runtime allows only the checkout trees under the Octocode home
/// (`<home>/tmp/clone`), never the home itself (credentials, logs): a clone
/// must authorize its clones root, not the whole home.
#[test]
fn clones_with_only_the_clones_root_allowed_under_an_existing_home() {
    let fixture = Fixture::shared();
    let (_root, home) = home_root();
    let policy = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(fixture.work.clone()),
        additional_roots: vec![storage::clones_root(&home)],
        ..Default::default()
    })
    .expect("policy");
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);

    let result = clone_pinned(&fixture, &query(), &context).expect("clone under the clones root");
    assert_eq!(result.location.commit_sha, fixture.first_commit);
    assert!(
        Path::new(&result.location.path).starts_with(storage::clones_root(&home)),
        "{}",
        result.location.path
    );
}

#[test]
fn denied_home_is_not_created() {
    let root = test_support::Fixture::new();
    let outside = test_support::Fixture::new();
    let home = outside.0.join("home");
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = UnreachableGit;
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);

    let error = execute_clone(&query(), &context).expect_err("deny home");
    // The policy's own flat code, as the local tools report it.
    assert_eq!(error.code, ErrorCode::OutsideAllowedRoots);
    assert!(!home.exists(), "denied home must not be created");
}

#[test]
fn policy_denials_use_the_codes_the_local_tools_share() {
    use octocode_runtime_base::policy::PolicyErrorCode;
    for (code, expected) in [
        (PolicyErrorCode::IgnoredPath, ErrorCode::PathPolicyDenied),
        (PolicyErrorCode::NotFound, ErrorCode::NotFound),
        (PolicyErrorCode::InputTooLarge, ErrorCode::FileTooLarge),
        (
            PolicyErrorCode::OutsideAllowedRoots,
            ErrorCode::OutsideAllowedRoots,
        ),
        (
            PolicyErrorCode::SymlinkLoop,
            ErrorCode::PathValidationFailed,
        ),
    ] {
        let error = policy_denied(PolicyError::new(code, "denied"));
        assert_eq!(error.code, expected, "{code:?}");
        assert_eq!(error.message, "denied");
    }
}

#[test]
fn withheld_home_is_denied_as_path_policy() {
    let root = test_support::Fixture::new();
    let home = root.0.join(".ssh").join("home");
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = UnreachableGit;
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);

    let error = execute_clone(&query(), &context).expect_err("withheld home");
    assert_eq!(error.code, ErrorCode::PathPolicyDenied, "{error:?}");
    assert!(!home.exists(), "a withheld home must not be created");
}

#[test]
fn missing_branch_endpoint_git_and_portable_paths_fail_closed() {
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let config = GitConfig::persistent(&home);
    let missing_git = SystemGit::new(root.0.join("does-not-exist/git"));
    let context = setup(
        &missing_git,
        &config,
        &endpoint,
        &policy,
        &NeverCancel,
        None,
    );
    let pinned = GhCloneRepoQuery {
        ref_: Some(reference(&"a".repeat(40))),
        ..query()
    };
    let error = execute_clone(&pinned, &context).expect_err("missing git");
    assert_eq!(error.code, ErrorCode::GitUnavailable);

    // Plain http is a valid API base, and clone source, on loopback only.
    let loopback = GitHubEndpoint::new(url::Url::parse("http://127.0.0.1/api/v3").expect("URL"))
        .expect("provider endpoint");
    assert_eq!(
        repository_url(&web_root(&loopback).expect("root"), "owner", "repo")
            .expect("loopback clone URL"),
        "http://127.0.0.1/owner/repo.git"
    );
    assert!(
        GitHubEndpoint::new(url::Url::parse("http://ghe.example.com/api/v3").expect("URL"))
            .is_err(),
        "non-loopback http is rejected before any clone URL exists"
    );
    let encoded =
        GitHubEndpoint::new(url::Url::parse("https://example.test/prefix/api/v3").expect("URL"))
            .expect("GHES endpoint");
    assert_eq!(
        repository_url(
            &web_root(&encoded).expect("root"),
            "owner name",
            "repo#name"
        )
        .expect("encoded URL"),
        "https://example.test/prefix/owner%20name/repo%23name.git"
    );
    for sparse_path in [r"..\escape", r"src\portable"] {
        let row = GhCloneRepoQuery {
            paths: vec![sparse_path.parse().expect("path")],
            ..query()
        };
        assert!(
            super::super::validate::validate_query(&row).is_err(),
            "a portable sparse path is refused on its row: {sparse_path}"
        );
    }
}

/// Directories a clone creates under the home (the clones root, owner and
/// repository folders, staging) are owner-only, however open the home is.
#[cfg(unix)]
#[test]
fn directories_a_clone_creates_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::shared();
    let (root, home) = home_root();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).expect("open home");
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let clone = clone_pinned(&fixture, &query(), &context).expect("clone");
    let mut directory = Path::new(&clone.location.path).parent().expect("parent");
    while directory != home {
        let mode = fs::metadata(directory)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{} is {mode:o}", directory.display());
        directory = directory.parent().expect("inside home");
    }
}
