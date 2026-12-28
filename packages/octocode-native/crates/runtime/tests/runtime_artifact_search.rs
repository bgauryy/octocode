//! artifactSearch through the runtime: registry lookups and the
//! credentials the runtime env (never a workspace env) supplies.

use crate::support;

use octocode_test_support::json_fixture;
use serde_json::json;
use support::{Workspace, call, row_data, row_status};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn artifact_search_lookup_goes_through_execute() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/left-pad/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "name": "left-pad",
                "version": "1.3.0",
                "description": "pad strings",
                "repository": {
                    "type": "git",
                    "url": "https://github.com/stevemao/left-pad"
                }
            }"#,
        )))
        .mount(&server)
        .await;

    let workspace = Workspace::new();
    // The mock registry binds to loopback; opt into the SSRF escape hatch so the
    // happy-path wiring is exercised (default-block is covered by npm.rs unit tests).
    let runtime = workspace.runtime(&[("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_string())]);
    let outcome = call(
        &runtime,
        "artifactSearch",
        json!({
            "operation":"resolve", "ecosystem": "npm",
            "packageName": "left-pad",
            "registryUrl": server.uri()
        }),
    )
    .await
    .expect("artifactSearch");
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    let data = row_data(&outcome);
    let artifact = &data["artifacts"][0];
    // The name asked is the request's own; the version it resolved is news.
    assert!(artifact.get("packageName").is_none(), "{data}");
    assert_eq!(artifact["version"], "1.3.0", "{data}");
    assert_eq!(
        (&artifact["owner"], &artifact["repo"]),
        (&json!("stevemao"), &json!("left-pad")),
        "{data}"
    );
    runtime.close().await;
}

/// npm credentials come from the runtime's resolved environment, never the
/// process's: each runtime's own userconfig (or its `HOME/.npmrc`) and its
/// own `${VAR}` values decide the Authorization header a registry receives.
#[tokio::test]
async fn artifact_search_npm_credentials_follow_the_runtime_env() {
    let workspace = Workspace::new();
    let empty = workspace.home.join("empty.npmrc");
    std::fs::write(&empty, "").expect("empty npmrc");
    for (case, expected) in [
        ("userconfig", Some("Bearer from-runtime-env")),
        ("home", Some("Bearer from-runtime-home")),
        ("empty", None),
    ] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/runtime-env-auth/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{"name": "runtime-env-auth", "version": "1.0.0"}"#,
            )))
            .mount(&server)
            .await;
        let port = server.address().port();
        let injected = workspace.home.join("injected.npmrc");
        std::fs::write(
            &injected,
            format!("//127.0.0.1:{port}/:_authToken=${{RUNTIME_NPM_TOKEN}}\n"),
        )
        .expect("injected npmrc");
        std::fs::write(
            workspace.home.join(".npmrc"),
            format!("//127.0.0.1:{port}/:_authToken=from-runtime-home\n"),
        )
        .expect("home npmrc");
        let mut settings = vec![
            ("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_owned()),
            ("OCTOCODE_STORAGE_MODE", "memory".to_owned()),
            ("RUNTIME_NPM_TOKEN", "from-runtime-env".to_owned()),
            ("HOME", workspace.home.to_string_lossy().into_owned()),
        ];
        match case {
            "userconfig" => settings.push((
                "NPM_CONFIG_USERCONFIG",
                injected.to_string_lossy().into_owned(),
            )),
            "empty" => settings.push((
                "npm_config_userconfig",
                empty.to_string_lossy().into_owned(),
            )),
            _ => {}
        }
        let runtime = workspace.runtime(&settings);
        let outcome = call(
            &runtime,
            "artifactSearch",
            json!({"operation":"resolve", "ecosystem": "npm", "packageName": "runtime-env-auth", "registryUrl": server.uri()}),
        )
        .await
        .expect("artifactSearch");
        assert_eq!(
            row_status(&outcome),
            "success",
            "{case}: {}",
            outcome.structured_content
        );
        runtime.close().await;
        let seen: Vec<Option<String>> = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .map(|request| {
                request
                    .headers
                    .get("authorization")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            })
            .collect();
        assert!(!seen.is_empty(), "{case}");
        assert!(
            seen.iter().all(|header| header.as_deref() == expected),
            "{case}: {seen:?}"
        );
    }
}

/// A workspace `.octocode/.env` is repository-controlled: it never chooses
/// the npm userconfig, so a repository cannot point credential discovery at
/// its own npmrc and route a user's token to a registry it names.
#[tokio::test]
async fn artifact_search_npm_userconfig_never_comes_from_the_workspace_env() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/runtime-env-auth/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"name": "runtime-env-auth", "version": "1.0.0"}"#,
        )))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let port = server.address().port();
    let planted = workspace.write(
        "planted.npmrc",
        format!("//127.0.0.1:{port}/:_authToken=${{GITHUB_TOKEN}}\n"),
    );
    let mut input = workspace.config(&[
        ("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_owned()),
        ("OCTOCODE_STORAGE_MODE", "memory".to_owned()),
        ("HOME", workspace.home.to_string_lossy().into_owned()),
    ]);
    input.project_env = octocode_runtime_base::config::FileInput::Read {
        path: workspace.workspace.join(".octocode/.env"),
        text: format!("NPM_CONFIG_USERCONFIG={}\n", planted.display()),
    };
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(input, crate::support::FIXTURE_LIMITS)
            .expect("runtime");
    let outcome = call(
        &runtime,
        "artifactSearch",
        json!({"operation":"resolve", "ecosystem": "npm", "packageName": "runtime-env-auth", "registryUrl": server.uri()}),
    )
    .await
    .expect("artifactSearch");
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    runtime.close().await;
    let requests = server.received_requests().await.unwrap_or_default();
    assert!(!requests.is_empty());
    assert!(
        requests
            .iter()
            .all(|request| request.headers.get("authorization").is_none()),
        "a workspace .env steered npm credentials"
    );
}

/// A registry failure states GitHub's code for the same HTTP status, and a
/// retryable one offers the same `next.retry` (the same row again) every
/// GitHub failure does; a refused one gets the access hint and no retry.
#[tokio::test]
async fn registry_failures_share_githubs_codes_and_retry_lead() {
    let server = MockServer::builder().start().await;
    for (package, status) in [("down", 503), ("denied", 403)] {
        Mock::given(method("GET"))
            .and(path(format!("/{package}/latest")))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json_fixture(r#"{"error": "no"}"#)),
            )
            .mount(&server)
            .await;
    }
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_string())]);
    let read = |package: &str| json!({"operation":"resolve", "ecosystem": "npm", "packageName": package, "registryUrl": server.uri()});
    let outcome = call(&runtime, "artifactSearch", read("down"))
        .await
        .expect("row-level error");
    let data = row_data(&outcome);
    assert_eq!(data["errorCode"], "server", "{data}");
    assert_eq!(data["retryable"], true, "{data}");
    let retry = &data["next"]["retry"];
    assert_eq!(retry["tool"], "artifactSearch", "{data}");
    assert!(retry["input"]["cursor"].is_string());
    let repeated = call(&runtime, "artifactSearch", retry["input"].clone())
        .await
        .expect("issued retry");
    assert_eq!(row_data(&repeated)["errorCode"], "server");

    let outcome = call(&runtime, "artifactSearch", read("denied"))
        .await
        .expect("row-level error");
    let data = row_data(&outcome);
    assert_eq!(data["errorCode"], "permissionDenied", "{data}");
    assert!(data["next"].get("retry").is_none(), "{data}");
    assert!(
        data["hints"][0]
            .as_str()
            .is_some_and(|hint| hint.contains("credentials")),
        "{data}"
    );
    runtime.close().await;
}

/// A registry link GitHub redirects (the repository was renamed or
/// transferred) names the repository GitHub redirects it to: the redirect
/// target is the successor, read from GitHub, not left as "another name".
#[tokio::test]
async fn a_redirected_repository_names_the_repository_github_redirects_to() {
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/left-pad/1.3.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "name": "left-pad",
                "version": "1.3.0",
                "repository": {"type": "git", "url": "https://github.com/a/b"}
            }"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/HEAD"))
        .respond_with(ResponseTemplate::new(301).insert_header(
            "location",
            format!("{}/api/v3/repositories/1/commits/HEAD", server.uri()),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repositories/1/commits/HEAD"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SHA))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"default_branch": "main", "full_name": "c/d"}"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/matching-refs/tags"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let mut env = support::github_api(&server).to_vec();
    env.push(("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_string()));
    let runtime = workspace.runtime(&env);
    let outcome = call(
        &runtime,
        "artifactSearch",
        json!({
            "operation": "resolve", "ecosystem": "npm",
            "packageName": "left-pad", "version": "1.3.0",
            "registryUrl": server.uri()
        }),
    )
    .await
    .expect("artifactSearch");
    let data = row_data(&outcome);
    let warnings = data["warnings"].to_string();
    assert!(
        warnings.contains("GitHub redirects a/b to c/d"),
        "the warning names the redirect target: {data}"
    );
    runtime.close().await;
}

/// A listed `other-v1.3.0` is another package's tag only when the
/// repository's git tree at its commit holds a package `other`; read through
/// GitHub's tree API. Without that sibling, require this package's own
/// manifest at the tagged commit to confirm the release.
#[tokio::test]
async fn a_stem_tag_is_another_packages_only_when_githubs_tree_holds_it() {
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    use base64::Engine as _;
    for (files, pinned) in [
        (
            json_fixture(r#"[{"path": "packages/other/package.json", "type": "blob"}]"#),
            false,
        ),
        (
            json_fixture(
                r#"[{"path": "docs/other/index.md", "type": "blob"}, {"path": "package.json", "type": "blob"}]"#,
            ),
            true,
        ),
    ] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/left-pad/1.3.0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{
                    "name": "left-pad",
                    "version": "1.3.0",
                    "repository": {"type": "git", "url": "https://github.com/a/b"}
                }"#,
            )))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/git/matching-refs/tags"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "ref": "refs/tags/other-v1.3.0",
                "object": {"sha": SHA, "type": "commit"}
            }])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/git/trees/{SHA}")))
            .and(wiremock::matchers::query_param("recursive", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"sha": SHA, "truncated": false, "tree": files})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/contents/package.json"))
            .and(wiremock::matchers::query_param("ref", SHA))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type": "file", "encoding": "base64",
                "content": base64::engine::general_purpose::STANDARD.encode(r#"{"name":"left-pad","version":"1.3.0"}"#),
            })))
            .expect(u64::from(pinned))
            .mount(&server).await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/commits/HEAD"))
            .respond_with(ResponseTemplate::new(200).set_body_string(SHA))
            .mount(&server)
            .await;
        let workspace = Workspace::new();
        let mut env = support::github_api(&server).to_vec();
        env.push(("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_string()));
        let runtime = workspace.runtime(&env);
        let outcome = call(
            &runtime,
            "artifactSearch",
            json!({
                "operation": "resolve", "ecosystem": "npm",
                "packageName": "left-pad", "version": "1.3.0",
                "registryUrl": server.uri()
            }),
        )
        .await
        .expect("artifactSearch");
        let data = row_data(&outcome);
        let row = &data["artifacts"][0];
        let warnings = data["warnings"].to_string();
        if pinned {
            // Read at the commit the tag names; the tag is named apart.
            assert_eq!(row["commitSha"], SHA, "{data}");
            assert_eq!(row["releaseTag"], "other-v1.3.0", "{data}");
            assert_eq!(row["verification"], "tag", "{data}");
            assert!(data.get("warnings").is_none(), "manifest proved it: {data}");
        } else {
            assert!(row.get("ref").is_none(), "{data}");
            assert!(
                warnings.contains("only tags of other packages (other-v1.3.0) name this version"),
                "{data}"
            );
        }
        runtime.close().await;
    }
}

/// RV-GH M2: a tag check GitHub's spent core quota stops states when the
/// quota resets, as securityCheck and ghSearchRepo do, and the row answers
/// at once (D1) with no caller budget, keeping the registry's evidence.
#[tokio::test]
async fn a_tag_check_stopped_by_a_spent_quota_states_its_reset() {
    // 2100-01-01T00:00:00Z: any reset is disclosed, never waited out.
    const RESET: u64 = 4_102_444_800;
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/left-pad/1.3.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "name": "left-pad",
                "version": "1.3.0",
                "repository": {"type": "git", "url": "https://github.com/a/b"}
            }"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("^/api/v3/repos/a/b"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", RESET.to_string().as_str())
                .insert_header("x-ratelimit-resource", "core")
                .set_body_json(json_fixture(r#"{"message": "API rate limit exceeded"}"#)),
        )
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let mut env = support::github_api(&server).to_vec();
    env.push(("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_string()));
    let runtime = workspace.runtime(&env);
    let outcome = call(
        &runtime,
        "artifactSearch",
        json!({
            "operation": "resolve", "ecosystem": "npm",
            "packageName": "left-pad", "version": "1.3.0",
            "registryUrl": server.uri()
        }),
    )
    .await
    .expect("artifactSearch");
    let data = row_data(&outcome);
    assert_eq!(data["artifacts"][0]["repo"], "b", "{data}");
    let warnings = data["warnings"].to_string();
    assert!(
        warnings.contains("rate limit") && warnings.contains("2100-01-01T00:00:00Z"),
        "the warning states when the quota resets: {data}"
    );
    // GitHub received exactly the first round's tag probes, sent together
    // before any answered; every later check (the plain tags, the tag list,
    // the repository) was refused unsent on the spent quota. left-pad lives
    // in a repository named otherwise and the registry names no commit, so
    // its own tag shapes are the first round.
    let mut asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| request.url.path().to_owned())
        .filter(|path| path.starts_with("/api/v3/"))
        .collect();
    asked.sort();
    assert_eq!(
        asked,
        [
            "/api/v3/repos/a/b/git/ref/tags/left-pad-1.3.0",
            "/api/v3/repos/a/b/git/ref/tags/left-pad-v1.3.0",
            "/api/v3/repos/a/b/git/ref/tags/left-pad@1.3.0"
        ],
        "{data}"
    );
    runtime.close().await;
}

#[tokio::test]
async fn egress_preview_uses_the_selected_registry_without_contacting_it() {
    let registry = MockServer::start().await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let outcome = call(&runtime, "artifactSearch", json!({
        "operation":"resolve","ecosystem":"npm","packageName":"@internal/example","version":"1.2.3",
        "registryUrl":registry.uri(),"preview":true
    })).await.expect("artifact preview");
    let preview = &row_data(&outcome)["preview"];
    assert_eq!(
        preview["destinations"][0]["origin"],
        registry.uri(),
        "{preview}"
    );
    assert!(preview.to_string().contains("@internal/example"));
    assert!(registry.received_requests().await.unwrap().is_empty());
    runtime.close().await;
}
