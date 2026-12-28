//! An exact row never leaves its reader at a dead end: a version with no
//! release ref leads to the commits that may hold it, and a source off GitHub
//! is named as the URL git clones.
use super::*;
use crate::artifact::test_http::KnownTags;

/// A registry answering every read with `manifest`.
async fn registry(manifest: Value) -> wiremock::MockServer {
    let server = wiremock::MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(manifest))
        .mount(&server)
        .await;
    server
}

async fn lookup(server: &wiremock::MockServer, tags: &KnownTags) -> Value {
    let query = typed(&json!({"operation":"resolve", "ecosystem": "npm",
        "packageName": "pkg", "version": "1.2.1", "view": "summary",
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())}));
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let mut data = execute(
        query,
        ArtifactCall {
            tags: Some(tags),
            ..call(deadline, true)
        },
    )
    .await
    .expect("lookup");
    octocode_runtime_base::response::result::finish_calls(&mut data);
    data
}

/// `pkg` 1.2.1 of `packages/pkg` in `o/r`, published 2023-05-05 (its upload
/// record's time), naming no release commit.
fn manifest(repository: &str) -> Value {
    json!({
        "name": "pkg",
        "version": "1.2.1",
        "repository": {"url": repository, "directory": "packages/pkg"},
        "_npmOperationalInternal": {"tmp": "tmp/pkg_1.2.1_1683269557000_0.5"}
    })
}

/// No tag or registry ref names the version: the row reads the default
/// branch, says that may be a newer version, and carries the call that lists
/// the commits of its directory up to the end of its publish day, newest
/// first, where the release commit is.
#[tokio::test]
async fn a_default_branch_row_leads_to_its_directorys_commits_up_to_its_publish_day() {
    let server = registry(manifest("git+https://github.com/o/r.git")).await;
    let data = lookup(&server, &KnownTags::new(vec!["o/r@HEAD"])).await;
    let row = &data["artifacts"][0];
    assert_eq!(row["verification"], "defaultBranch", "{data}");
    // The upload record's time, whole seconds in UTC (concept 12).
    assert_eq!(
        row["publishedAt"],
        octocode_runtime_base::civil_date::iso8601_secs(1_683_269_557),
        "{data}"
    );
    let lead = data["related"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|call| call["tool"] == "ghSearchHistory")
        .unwrap_or_else(|| panic!("a history lead: {data}"));
    assert_eq!(
        lead["input"]["queries"][0],
        json!({
            "operation": "commit",
            "owner": "o",
            "repo": "r",
            "path": "packages/pkg",
            "filters": {"committedAt": {"to": "2023-05-05T23:59:59Z"}}
        }),
        "{data}"
    );
    let warnings = data["warnings"].to_string();
    assert!(warnings.contains("may be a newer version"), "{data}");
    assert!(
        warnings.contains("Check commits for packages/pkg up to 2023-05-05")
            && !warnings.contains("ghSearchHistory"),
        "{data}"
    );
}

/// A source off GitHub is the URL git clones, and the row says GitHub tools
/// cannot open it, instead of leaving a browse page to guess from.
#[tokio::test]
async fn a_source_off_github_names_its_clone_url_and_that_github_tools_cannot_open_it() {
    let server = registry(manifest("git+https://gitlab.com/o/r.git")).await;
    let data = lookup(&server, &KnownTags::new(vec!["o/r@HEAD"])).await;
    let row = &data["artifacts"][0];
    assert!(row.get("owner").is_none(), "{data}");
    let url = row["repository"].as_str().expect("repository");
    assert!(url.starts_with("https://gitlab.com/o/r"), "{data}");
    let warnings = data["warnings"].to_string();
    assert!(warnings.contains(url), "{data}");
    assert!(warnings.contains("not on GitHub"), "{data}");
    assert!(
        !data.to_string().contains("ghSearchHistory"),
        "no GitHub lead: {data}"
    );
}

/// npm's takedown placeholder resolves like any release; the reply says it is
/// a placeholder, since its repository is npm's holding repository.
#[tokio::test]
async fn npms_security_placeholder_is_named_as_one() {
    let server = registry(json!({"name": "pkg", "version": "0.0.1-security"})).await;
    let query = typed(&json!({"operation":"resolve", "ecosystem": "npm",
        "packageName": "pkg", "version": "0.0.1-security", "view": "summary",
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())}));
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let data = execute(query, call(deadline, true)).await.expect("lookup");
    let warnings = data["warnings"].to_string();
    assert!(warnings.contains("placeholder"), "{data}");
    let other = registry(manifest("git+https://github.com/o/r.git")).await;
    let ordinary = lookup(&other, &KnownTags::new(vec!["o/r@HEAD"])).await;
    assert!(!ordinary["warnings"].to_string().contains("placeholder"));
}

#[tokio::test]
async fn pinned_npm_source_reads_manifest_and_distinct_executables_in_one_call() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let mut release = manifest("git+https://github.com/o/r.git");
    release["gitHead"] = json!(sha);
    release["bin"] = json!({"cli": "./bin/run.js", "alias": "bin/run.js", "other": "bin/start",
        "unsafe": "dir/.GiT/config"});
    let server = registry(release).await;
    let data = lookup(
        &server,
        &KnownTags::new(vec!["o/r@0123456789abcdef0123456789abcdef01234567"]),
    )
    .await;
    assert_eq!(
        data["artifacts"][0]["verification"], "registryRef",
        "{data}"
    );
    let call = &data["related"][0];
    assert_eq!(call["tool"], "ghGetFileContent", "{data}");
    let expected = ["package.json", "bin/run.js", "bin/start"].map(|file| {
        json!({"owner": "o", "repo": "r", "ref": sha, "path": format!("packages/pkg/{file}")})
    });
    assert_eq!(call["input"]["queries"], json!(expected));
}

#[tokio::test]
async fn pinned_npm_source_accepts_a_string_bin_but_never_escapes_the_package() {
    for (path, safe) in [
        ("./bin/run", true),
        ("../other", false),
        ("bin/../other", false),
        ("/absolute", false),
        ("bin/%2e%2e/file", false),
        ("https://example.org/path", false),
        ("bin\\file", false),
    ] {
        let mut release = manifest("git+https://github.com/o/r.git");
        release["gitHead"] = json!("0123456789abcdef0123456789abcdef01234567");
        release["bin"] = json!(path);
        let server = registry(release).await;
        let data = lookup(&server, &KnownTags::always(Some(true))).await;
        if safe {
            assert_eq!(
                data["related"][0]["input"]["queries"][1]["path"], "packages/pkg/bin/run",
                "{data}"
            );
        } else {
            assert!(data.get("related").is_none(), "{data}");
        }
    }
}

#[tokio::test]
async fn pinned_npm_source_never_converts_an_absolute_directory_into_a_read() {
    let mut release = manifest("git+https://github.com/o/r.git");
    release["gitHead"] = json!("0123456789abcdef0123456789abcdef01234567");
    release["repository"]["directory"] = json!("/abs/path");
    release["bin"] = json!("bin/run");
    let server = registry(release).await;
    let data = lookup(&server, &KnownTags::always(Some(true))).await;
    assert!(data.get("related").is_none(), "{data}");
}
