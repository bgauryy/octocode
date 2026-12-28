//! Clone rows: missing repositories, local exploration, checkout sizes and history.
use super::bench::*;
use super::*;
use octocode_test_support::json_fixture;

#[test]
fn missing_repository_names_the_repository_with_a_recovery_hint() {
    let error = repository_not_found(&query());
    assert_eq!(error.code, ErrorCode::NotFound);
    // The message names the repository and the call's access, as on every
    // GitHub read.
    assert_eq!(
        error.message,
        crate::gh_shared::repository_not_found_message("fixture-owner", "fixture-repo")
    );
    assert!(error.message.contains("private"), "{}", error.message);
    // The shared leads: a search for the name and the owner's listing,
    // with the shared hint that labels the name search's rows.
    assert_eq!(
        error.hints,
        [crate::gh_shared::REPOSITORY_SEARCH_HINT.to_owned()]
    );
    let calls = error.calls.as_deref().expect("recovery leads");
    assert_eq!(
        calls,
        &crate::gh_shared::repository_recovery(Some("fixture-owner"), "fixture-repo")
    );
    assert_eq!(
        calls["findRepository"]["input"]["queries"][0]["keywords"],
        json_fixture(r#"["fixture-repo"]"#),
        "{calls}"
    );
    // Errors without recovery serialize exactly as before.
    let plain = GitError::new(ErrorCode::GitFailed, "failed");
    assert_eq!(
        serde_json::to_value(plain).expect("serialize"),
        json_fixture(r#"{"code": "gitFailed", "message": "failed"}"#)
    );
}

/// A clone row names its checkout and the files it holds (a sparse
/// checkout's scope is the request's when every requested path is held);
/// it adds no related request: its path is the next step the description
/// names. When it was fetched stays internal: `commitSha` pins the content.
#[test]
fn clone_rows_name_their_checkout_scope_and_time() {
    let fixture = Fixture::shared();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let row = |result: &CloneResult| {
        let data = serde_json::to_value(result).expect("serialize");
        octocode_runtime_base::test_support::validate_sealed(
            "ghCloneRepo",
            &serde_json::json!({"results":[{"index":0,"data":data.clone()}]}),
        )
        .expect("clone row satisfies the output contract");
        data
    };
    let fresh = row(&clone_pinned(&fixture, &query(), &context).expect("fresh clone"));
    assert!(fresh.get("paths").is_none(), "{fresh}");
    assert!(fresh.get("related").is_none(), "{fresh}");
    assert!(Path::new(fresh["path"].as_str().expect("path")).is_dir());
    assert!(fresh.get("clonedAt").is_none(), "{fresh}");
    let files_in = |row: &serde_json::Value| {
        let mut count = 0_u64;
        let mut pending = vec![std::path::PathBuf::from(
            row["path"].as_str().expect("path"),
        )];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).expect("dir").flatten() {
                let kind = entry.file_type().expect("kind");
                if entry.file_name() == ".git" {
                    continue;
                }
                if kind.is_dir() {
                    pending.push(entry.path());
                } else if kind.is_file() {
                    count += 1;
                }
            }
        }
        count
    };
    // A consistently incomplete checkout would still match its own file
    // count. Compare the served path and revision with the fixture origin.
    let checkout = Path::new(fresh["path"].as_str().expect("full checkout"));
    assert_eq!(fresh["commitSha"], fixture.first_commit);
    let tree = git_output(
        &fixture.work,
        &["ls-tree", "-r", "-z", "--name-only", &fixture.first_commit],
    );
    let paths = tree.split_terminator('\0');
    assert_eq!(fresh["fileCount"], paths.clone().count(), "{fresh}");
    for path in paths {
        assert_eq!(
            fs::read(checkout.join(path)).expect("checkout file"),
            fs::read(fixture.work.join(path)).expect("fixture file"),
            "{path}"
        );
    }
    assert_eq!(fresh["fileCount"], files_in(&fresh), "{fresh}");
    for absent in ["owner", "repo"] {
        assert!(fresh.get(absent).is_none(), "{fresh}");
    }
    for absent in ["source", "verified", "complete", "cached", "expiresAt"] {
        assert!(fresh.get(absent).is_none(), "{fresh}");
    }

    let replaced = row(&clone_pinned(&fixture, &query(), &context).expect("fresh replacement"));
    assert_eq!(replaced["path"], fresh["path"]);

    let sparse = row(&clone_pinned(
        &fixture,
        &GhCloneRepoQuery {
            paths: one("src"),
            ..query()
        },
        &context,
    )
    .expect("sparse clone"));
    let local = sparse["path"].as_str().expect("path");
    assert!(sparse.get("requestedPaths").is_none(), "{sparse}");
    assert!(Path::new(local).join("src").is_dir(), "{sparse}");
    // Every requested path is held: the request states the scope.
    assert!(sparse.get("paths").is_none(), "{sparse}");
    assert!(sparse.get("related").is_none(), "{sparse}");
    assert_eq!(sparse["fileCount"], files_in(&sparse), "{sparse}");
    assert!(
        sparse["fileCount"].as_u64() < fresh["fileCount"].as_u64(),
        "{sparse}"
    );

    // A single checked-out file: the scope names the file.
    let file = row(&clone_pinned(
        &fixture,
        &GhCloneRepoQuery {
            paths: one("src/lib.rs"),
            ..query()
        },
        &context,
    )
    .expect("sparse file clone"));
    let local = file["path"].as_str().expect("path");
    assert!(file.get("requestedPaths").is_none(), "{file}");
    assert!(Path::new(local).join("src/lib.rs").is_file(), "{file}");
    assert!(file.get("paths").is_none(), "{file}");
    assert!(file.get("related").is_none(), "{file}");
    assert_eq!(file["fileCount"], files_in(&file), "{file}");
}

/// Reusing a checkout probes Git, fetches nothing and reports its size.
#[test]
fn reuse_probes_git_and_reports_the_checked_out_size() {
    let fixture = Fixture::shared();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let fresh = clone_pinned(&fixture, &query(), &context).expect("fresh clone");
    runner
        .seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    let replaced = clone_pinned(&fixture, &query(), &context).expect("replacement clone");
    assert_eq!(replaced.bytes, fresh.bytes);
    assert!(fresh.bytes > 0);
    let seen = runner
        .seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert!(seen.iter().any(|request| request.contains("--version")));
    assert!(
        seen.iter()
            .any(|request| request.contains("check checkout cleanliness"))
    );
    assert!(
        !seen
            .iter()
            .any(|request| request.contains("fetch requested commit"))
    );
}

#[test]
fn clone_timeout_defaults_to_the_runtime_network_limit() {
    assert_eq!(
        GitConfig::persistent("/h").network_timeout,
        octocode_runtime_base::execution::RuntimeLimits::DEFAULT.network_timeout
    );
    assert_eq!(
        GitConfig::persistent("/h")
            .with_network_timeout(Duration::from_secs(9))
            .network_timeout,
        Duration::from_secs(9)
    );
}

/// The clone time is the completion of the fetch that made the checkout:
/// a reuse records the very time the fresh clone did, never the time the
/// stage directory was created while the fetch was still running. Neither
/// it nor the reuse is served: `commitSha` pins what the checkout holds.
#[test]
fn reuse_reports_the_fresh_clones_completion_time() {
    let fixture = Fixture::shared();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let fresh = clone_pinned(&fixture, &query(), &context).expect("fresh clone");
    std::thread::sleep(std::time::Duration::from_millis(20));
    let reused = clone_pinned(&fixture, &query(), &context).expect("reuse");
    assert!(fresh.location.cloned_at.is_some());
    assert_eq!(fresh.location.cloned_at, reused.location.cloned_at);
    assert!(!fresh.location.reused && reused.location.reused);
    let receipt = |result: &CloneResult| serde_json::to_value(result).expect("receipt");
    for row in [receipt(&fresh), receipt(&reused)] {
        for internal in ["reused", "clonedAt"] {
            assert!(row.get(internal).is_none(), "{internal}: {row}");
        }
    }
}

fn at(commit: &str) -> GhCloneRepoQuery {
    GhCloneRepoQuery {
        ref_: Some(reference(commit)),
        ..query()
    }
}

/// Refs requested out of order reuse the full history of the first fetch.
#[test]
fn default_rows_share_the_full_commit_graph() {
    let fixture = Fixture::new();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let commits = [
        fixture.first_commit.clone(),
        fixture.push_commit("two.txt"),
        fixture.push_commit("three.txt"),
    ];
    // Out of order, so a later fetch is an ancestor of an earlier one.
    let rows =
        [2, 0, 1].map(|index| clone_pinned(&fixture, &at(&commits[index]), &context).expect("row"));
    assert_eq!(store_dirs(&home).len(), 1, "{:?}", store_dirs(&home));
    for (row, expected) in rows.iter().zip([3, 1, 2]) {
        assert_eq!(history(&row.location.path), expected, "{row:?}");
    }
}

/// A second tip can traverse the same objects without cutting the first
/// checkout's ancestry. A row fetches only its pinned commit (with its whole
/// ancestry), never the remote's other branches and tags: a commit the store
/// lacks is fetched the first time a row pins it, and once.
#[test]
fn rows_share_one_store_fetch_only_their_pin_and_keep_each_tips_ancestry() {
    let fixture = Fixture::new();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    fixture.push_commit("two.txt");
    let third = fixture.push_commit("three.txt");
    let fourth = fixture.push_commit("four.txt");
    let refs = |checkout: &str| -> Vec<String> {
        git_output(
            Path::new(checkout),
            &["for-each-ref", "--format=%(refname)"],
        )
        .lines()
        .map(str::to_owned)
        .collect()
    };

    let first = clone_pinned(&fixture, &at(&third), &context).expect("C3");
    assert_eq!(history(&first.location.path), 3);
    assert_eq!(
        refs(&first.location.path),
        [format!("refs/octocode/pins/{third}")],
        "the remote's branches and tags were fetched"
    );
    assert_eq!(steps(&runner, "fetch requested commit"), 1);

    let second = clone_pinned(&fixture, &at(&fourth), &context).expect("C4");
    assert_eq!(history(&second.location.path), 4);
    assert_eq!(
        history(&first.location.path),
        3,
        "a descendant's fetch shortened an earlier row"
    );
    assert_eq!(store_dirs(&home).len(), 1, "{:?}", store_dirs(&home));
    assert_eq!(steps(&runner, "fetch requested commit"), 2);
    let mut pins = [
        format!("refs/octocode/pins/{fourth}"),
        format!("refs/octocode/pins/{third}"),
    ];
    pins.sort();
    assert_eq!(refs(&second.location.path), pins);

    // Both pins are held: neither row fetches again.
    clone_pinned(&fixture, &at(&third), &context).expect("C3 again");
    clone_pinned(&fixture, &at(&fourth), &context).expect("C4 again");
    assert_eq!(steps(&runner, "fetch requested commit"), 2);
}

#[test]
fn a_shallow_remote_is_refused_for_incomplete_ancestry() {
    let bench = Bench::committing(api_github_endpoint());
    let tip = bench.fixture.push_commit("second.txt");
    let remote = url::Url::parse(&bench.fixture.bare_url)
        .unwrap()
        .to_file_path()
        .unwrap();
    fs::write(remote.join("shallow"), format!("{tip}\n")).unwrap();
    let error =
        clone_pinned(&bench.fixture, &at(&tip), &bench.context()).expect_err("incomplete ancestry");
    assert_eq!(error.code, ErrorCode::GitFailed, "{error:?}");
    assert!(error.message.contains("shallow"), "{error:?}");
}

/// Every checkout, fresh or reused, holds the pinned commit's whole
/// ancestry, as the origin has it.
#[test]
fn every_checkout_holds_the_whole_ancestry() {
    let bench = Bench::committing(api_github_endpoint());
    let context = bench.context();
    bench.fixture.push_second();
    bench.fixture.push_commit("three.txt");
    let origin: usize = git_output(&bench.fixture.work, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .expect("count");
    for reused in [false, true] {
        let clone = clone_pinned(&bench.fixture, &query(), &context).expect("clone");
        assert_eq!(clone.location.reused, reused, "{clone:?}");
        assert_eq!(history(&clone.location.path), origin, "{clone:?}");
    }
}

/// A clone row is flat, as every tool's row: the checkout `path` the local
/// tools take and its `commitSha`, beside `bytes` and `fileCount`. It
/// states no field a next step does not use: when the checkout was cloned,
/// whether it was reused (`commitSha` pins its content either way), the
/// requested paths when every one exists, or a policy that refuses LSP
/// (stated only when it permits).
#[test]
fn a_clone_row_is_flat_and_states_only_what_a_next_step_uses() {
    let fixture = Fixture::shared();
    let (root, home) = home_root();
    let policy = test_support::workspace_policy(&root.0);
    let endpoint = api_github_endpoint();
    let runner = fixture_runner(&fixture);
    let config = GitConfig::persistent(&home);
    let context = setup(&runner, &config, &endpoint, &policy, &NeverCancel, None);
    let row = |result: &CloneResult| {
        let data = serde_json::to_value(result).expect("serialize");
        octocode_runtime_base::test_support::validate_sealed(
            "ghCloneRepo",
            &serde_json::json!({"results":[{"index":0,"data":data.clone()}]}),
        )
        .expect("clone row satisfies the output contract");
        data
    };
    for asked in [
        query(),
        GhCloneRepoQuery {
            paths: one("src"),
            ..query()
        },
    ] {
        let out = row(&clone_pinned(&fixture, &asked, &context).expect("clone"));
        assert!(out.get("location").is_none(), "{out}");
        assert!(
            Path::new(out["path"].as_str().expect("path")).is_dir(),
            "{out}"
        );
        assert!(
            out["commitSha"]
                .as_str()
                .is_some_and(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())),
            "{out}"
        );
        assert!(out["fileCount"].as_u64().is_some_and(|n| n > 0), "{out}");
        for absent in ["files", "clonedAt", "reused", "paths"] {
            assert!(out.get(absent).is_none(), "{absent}: {out}");
        }
        if let Some(trust) = out.get("lspTrustFetchedCode") {
            assert_eq!(trust, true, "{out}");
        }
    }
}
