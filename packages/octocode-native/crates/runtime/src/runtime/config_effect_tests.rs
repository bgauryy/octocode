//! Per-setting effect tests: each setting is written to the home
//! `.octocoderc` (the file layer, not the environment spelling other tests
//! use) and changes what a call through the runtime returns. Flipping the
//! value flips the outcome, so a setting that stops reaching its reader
//! fails here.
use crate::runtime::{Channel, ToolRuntime};
use octocode_runtime_base::execution::RuntimeLimits;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::outcome::ToolOutcome;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use octocode_runtime_base::config::{ConfigInput, FileInput, RuntimeSurface};
use octocode_test_support::json_fixture;

/// A runtime whose home `.octocoderc` holds `rc`, run from `cwd`.
fn runtime(home: &Path, cwd: &Path, rc: &Value) -> ToolRuntime {
    runtime_with(home, cwd, rc, RuntimeLimits::DEFAULT)
}

/// [`runtime`] under the internal `limits` instead of the constants.
fn runtime_with(home: &Path, cwd: &Path, rc: &Value, limits: RuntimeLimits) -> ToolRuntime {
    runtime_on(RuntimeSurface::Mcp, home, cwd, rc, limits)
}

/// A runtime for the beta graph tools, which run on the CLI surface only.
fn graph_runtime(home: &Path, cwd: &Path, rc: &Value) -> ToolRuntime {
    runtime_on(RuntimeSurface::Cli, home, cwd, rc, RuntimeLimits::DEFAULT)
}

fn runtime_on(
    surface: RuntimeSurface,
    home: &Path,
    cwd: &Path,
    rc: &Value,
    limits: RuntimeLimits,
) -> ToolRuntime {
    // An MCP host lists the local tools only once it turns them on.
    let env = BTreeMap::from([
        (
            octocode_runtime_base::config::environment::OCTOCODE_HOME.to_owned(),
            home.to_string_lossy().into_owned(),
        ),
        ("OCTOCODE_ENABLE_LOCAL".to_owned(), "true".to_owned()),
    ]);
    ToolRuntime::with_limits(
        ConfigInput {
            env,
            cwd: cwd.to_path_buf(),
            os_home: home.to_path_buf(),
            global_env: FileInput::Missing {
                path: home.join(".env"),
            },
            project_env: FileInput::Missing {
                path: cwd.join(".octocode/.env"),
            },
            config_file: FileInput::Read {
                path: home.join(".octocoderc"),
                text: rc.to_string(),
            },
            project_config_file: FileInput::Missing {
                path: cwd.join(".octocode/.octocoderc"),
            },
            runtime_surface: surface,
        },
        limits,
    )
    .expect("runtime")
}

async fn call(runtime: &ToolRuntime, tool: &str, row: Value) -> ToolOutcome {
    let admission = runtime.admit("effect".into()).expect("admitted");
    // A beta tool has no MCP channel.
    let channel = if ToolId::from_name(tool).is_some_and(ToolId::is_beta) {
        Channel::Cli
    } else {
        Channel::Mcp
    };
    runtime
        .execute(admission, tool.into(), json!({"queries":[row]}), channel)
        .await
        .expect("call")
}

fn data(outcome: &ToolOutcome) -> &Value {
    &outcome.structured_content["results"][0]["data"]
}

/// `local.workspaceRoot` is where a relative path resolves, not the cwd.
#[tokio::test]
async fn workspace_root_anchors_relative_paths() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let root = tempfile::tempdir().expect("root");
    std::fs::write(cwd.path().join("a.txt"), "from-cwd\n").expect("cwd file");
    std::fs::write(root.path().join("a.txt"), "from-root\n").expect("root file");
    let content = |rc: Value| {
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move {
            let outcome = call(&runtime, "localFetch", json_fixture(r#"{"path": "a.txt"}"#)).await;
            data(&outcome)["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        }
    };
    let configured = content(json!({"local":{
        "workspaceRoot":root.path(),
        "allowedPaths":[root.path(), cwd.path()]
    }}))
    .await;
    assert!(configured.contains("from-root"), "{configured}");
    let unset = content(json!({})).await;
    assert!(unset.contains("from-cwd"), "{unset}");
}

/// `output.redactEmails` masks addresses in GitHub rows.
#[tokio::test]
async fn redact_emails_masks_github_rows() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "full_name": "o/r",
                        "name": "r",
                        "owner": {"login": "o"},
                        "stargazers_count": 1,
                        "forks_count": 0,
                        "html_url": "https://github.com/o/r",
                        "default_branch": "main",
                        "private": false,
                        "archived": false,
                        "fork": false,
                        "topics": [],
                        "description": "mail maintainer@example.com",
                        "language": "Rust"
                    }
                ]
            }"#,
        )))
        .mount(&server)
        .await;
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let api = format!("{}/api/v3", server.uri());
    let shown = |redact: bool| {
        let rc = json!({"github":{"apiUrl":api},"output":{"redactEmails":redact}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move {
            let outcome = call(
                &runtime,
                "ghSearchRepo",
                json_fixture(r#"{"operation": "search", "keywords": ["r"]}"#),
            )
            .await;
            outcome.structured_content.to_string()
        }
    };
    let plain = shown(false).await;
    assert!(plain.contains("maintainer@example.com"), "{plain}");
    let redacted = shown(true).await;
    assert!(!redacted.contains("maintainer@example.com"), "{redacted}");
    assert!(redacted.contains("mail "), "the row stays: {redacted}");
}

/// `output.redactUuid` masks UUIDs in a local tool's rows; off, they read.
#[tokio::test]
async fn redact_uuid_masks_uuids_in_local_rows() {
    const ID: &str = "123e4567-e89b-12d3-a456-426614174000";
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    std::fs::write(cwd.path().join("ids.txt"), format!("request {ID} done\n")).expect("file");
    let content = |redact: bool| {
        let rc = json!({"output":{"redactUuid":redact}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move {
            let outcome = call(
                &runtime,
                "localFetch",
                json_fixture(r#"{"path": "ids.txt"}"#),
            )
            .await;
            data(&outcome)["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        }
    };
    let plain = content(false).await;
    assert!(plain.contains(ID), "{plain}");
    let masked = content(true).await;
    assert!(!masked.contains(ID), "{masked}");
    assert!(masked.contains("request [REDACTED-UUID] done"), "{masked}");
}

/// A GitHub read of a credential-named file follows the local rule: refused
/// with `pathPolicyDenied` before any request. No credential text reaches disk.
#[tokio::test]
async fn credential_files_are_denied_before_github_reads() {
    use base64::Engine as _;
    let server = MockServer::builder().start().await;
    let sha = "2222222222222222222222222222222222222222";
    let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
    let text = format!("TOKEN={token}\nDB_PASS=CowSaysMoo\nneedle_line=1\n");
    for file in [".env", ".ssh/id_rsa"] {
        octocode_test_support::mock_http::list_in_trees(&server, "o", "r", file).await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/o/r/contents/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type":"file","encoding":"base64","sha":"3333333333333333333333333333333333333333",
                "content":base64::engine::general_purpose::STANDARD.encode(&text)})))
            .mount(&server)
            .await;
    }
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let api = format!("{}/api/v3", server.uri());
    let read = |file: &'static str| {
        let rc = json!({"github":{"apiUrl":api}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move {
            let outcome = call(
                &runtime,
                "ghGetFileContent",
                json!({"owner":"o","repo":"r","path":file,"ref":sha}),
            )
            .await;
            data(&outcome).clone()
        }
    };
    for file in [".env", ".ssh/id_rsa"] {
        let refused = read(file).await;
        assert_eq!(refused["errorCode"], "pathPolicyDenied", "{refused}");
        assert!(
            refused
                .to_string()
                .contains("withheld by the security path policy"),
            "{refused}"
        );
    }
    assert_eq!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|request| request.url.path().contains("/contents/"))
            .count(),
        0,
        "refused before any request"
    );
    let on_disk = walkdir_text(home.path());
    assert!(
        !on_disk.contains("needle_line="),
        "a denied credential file leaves no content on disk"
    );
}

/// Every regular file's text under `root`, concatenated (lossy).
fn walkdir_text(root: &Path) -> String {
    let mut text = String::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                text.push_str(&String::from_utf8_lossy(
                    &octocode_runtime_base::test_support::stored_bytes(bytes),
                ));
            }
        }
    }
    text
}

/// A provider rate limit that ends inside the call's deadline is waited out
/// (the retry answers); no fixed wait cap turns it into `rateLimited`.
#[tokio::test]
async fn a_rate_limit_inside_the_deadline_is_waited_out() {
    let outcome = || async move {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/search/repositories"))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("retry-after", "1")
                    .set_body_json(json_fixture(
                        r#"{"message": "You have exceeded a secondary rate limit."}"#,
                    )),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/search/repositories"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{"total_count": 0, "incomplete_results": false, "items": []}"#,
            )))
            .mount(&server)
            .await;
        let home = tempfile::tempdir().expect("home");
        let cwd = tempfile::tempdir().expect("cwd");
        let rc = json!({"github":{"apiUrl":format!("{}/api/v3", server.uri())}});
        let runtime = runtime_with(home.path(), cwd.path(), &rc, RuntimeLimits::DEFAULT);
        let outcome = call(
            &runtime,
            "ghSearchRepo",
            json_fixture(r#"{"operation": "search", "keywords": ["r"]}"#),
        )
        .await;
        outcome.structured_content["results"][0].clone()
    };
    let started = std::time::Instant::now();
    let waited = outcome().await;
    assert_eq!(waited["status"], "empty", "waited and answered: {waited}");
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
}

/// `lsp.trustProjectConfig` reaches the language-server settings every
/// lspSearch call and lead discovery reads.
#[test]
fn trust_project_config_reaches_server_discovery() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    for trusted in [true, false] {
        let rc = json!({"lsp":{"trustProjectConfig":trusted}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        let settings = runtime.lsp_execution_config();
        assert_eq!(settings.trust_project_config, trusted);
        assert_eq!(settings.discovery().trust_project_config, trusted);
    }
}

/// `lsp.trustFetchedCode` empties the roots discovery refuses; unset, they are
/// the directories local tools read fetched code from.
#[test]
fn trust_fetched_code_reaches_server_discovery() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let roots = |rc: Value| {
        runtime(home.path(), cwd.path(), &rc)
            .lsp_execution_config()
            .discovery()
            .fetched_code_roots
    };
    let refused = roots(json!({}));
    for root in [
        octocode_tool_github::gh_clone_repo::storage::clones_root(home.path()),
        octocode_tool_github::gh_structure::materialize::materialize_root(home.path()),
    ] {
        assert!(refused.contains(&root), "{root:?} in {refused:?}");
    }
    assert!(roots(json_fixture(r#"{"lsp": {"trustFetchedCode": true}}"#)).is_empty());
}

/// The fetched-code roots stay known when trusted: a server rooted in one
/// loads light. Untrusted, the same roots are refused before any load.
#[test]
fn fetched_code_roots_stay_light_load_roots_when_trusted() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let light = |rc: Value| {
        runtime(home.path(), cwd.path(), &rc)
            .lsp_execution_config()
            .discovery()
            .light_load_roots
    };
    for rc in [json!({}), json!({"lsp": {"trustFetchedCode": true}})] {
        let roots = light(rc);
        for root in [
            octocode_tool_github::gh_clone_repo::storage::clones_root(home.path()),
            octocode_tool_github::gh_structure::materialize::materialize_root(home.path()),
            octocode_tool_clasify::source_capture::url::capture_root(home.path()),
        ] {
            assert!(roots.contains(&root), "{root:?} in {roots:?}");
        }
    }
}

/// Local reads, searches and graph builds all enforce the credential denylist.
#[tokio::test]
async fn credential_files_are_denied_by_local_read_search_and_graph() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
    std::fs::write(
        cwd.path().join(".env"),
        format!("TOKEN={token}\nneedle=1\n"),
    )
    .expect("env");
    std::fs::write(cwd.path().join("a.ts"), "export const a = 1;\n").expect("source");
    let run = |rc: Value| {
        let runtime = graph_runtime(home.path(), cwd.path(), &rc);
        async move {
            let fetched = call(&runtime, "localFetch", json_fixture(r#"{"path": ".env"}"#)).await;
            let found = call(
                &runtime,
                "localSearch",
                json_fixture(r#"{"rgCommand": "rg -i --hidden needle"}"#),
            )
            .await;
            let built = call(&runtime, "graphBuild", json_fixture(r#"{"path": "."}"#)).await;
            (
                fetched.structured_content["results"][0].clone(),
                found.structured_content["results"][0].clone(),
                built.structured_content["results"][0].clone(),
            )
        }
    };
    let (fetched, found, built) = run(json_fixture(r#"{}"#)).await;
    assert_eq!(
        fetched["data"]["errorCode"], "pathPolicyDenied",
        "{fetched}"
    );
    // Withheld unconditionally: an empty row with no files, the credential file
    // disclosed in skippedPaths.
    assert_eq!(found["status"], "empty", "{found}");
    assert_eq!(found["data"]["files"], json!([]), "{found}");
    assert_eq!(
        found["data"]["skippedPaths"]["entries"][0]["cause"], "withheld",
        "{found}"
    );

    assert_eq!(
        built["data"]["diagnostics"]["path-policy-withheld"], 1,
        "a graph never reads them: {built}"
    );
}

mod graph_home;

/// A Rust file with a comment line and spare spaces: minified, the comment
/// and the spaces after commas go, and a match in the comment is served
/// exact.
const MINIFY_SOURCE: &str = "// TODO: tidy\nfn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n";

/// `output.minifyDefault` states the view of a localFetch read that leaves
/// it out: on, the row is minified and says so; off, it is exact. A stated
/// view wins either way, and a matchString read whose match minifying would
/// drop is exact.
#[tokio::test]
async fn minify_default_states_the_view_of_local_reads_that_leave_it_out() {
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    std::fs::write(cwd.path().join("lib.rs"), MINIFY_SOURCE).expect("file");
    let read = |minify: bool, row: Value| {
        let rc = json!({"output":{"minifyDefault":minify}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move { data(&call(&runtime, "localFetch", row).await).clone() }
    };
    let on = read(true, json!({"path": "lib.rs"})).await;
    assert_eq!(on["minified"], json!(true), "{on}");
    assert!(!on.to_string().contains("TODO"), "{on}");
    let off = read(false, json!({"path": "lib.rs"})).await;
    assert!(off.get("minified").is_none(), "{off}");
    assert_eq!(
        off["content"],
        json!(octocode_runtime_base::response::numbered::fixture_rows(
            "1\t// TODO: tidy\n2\tfn add(a: i32, b: i32) -> i32 {\n3\t    a + b\n4\t}\n"
        )),
        "{off}"
    );
    let auto = read(true, json!({"path": "lib.rs", "view": "auto"})).await;
    assert_eq!(auto["content"], off["content"], "{auto}");
    assert!(auto.get("minified").is_none(), "{auto}");
    let stated = read(true, json!({"path": "lib.rs", "view": "content"})).await;
    assert!(stated.get("minified").is_none(), "{stated}");
    let stated = read(false, json!({"path": "lib.rs", "view": "compact"})).await;
    assert_eq!(stated["minified"], json!(true), "{stated}");
    let code = read(true, json!({"path": "lib.rs", "matchString": ["a + b"]})).await;
    assert_eq!(code["minified"], json!(true), "{code}");
    let comment = read(true, json!({"path": "lib.rs", "matchString": ["TODO"]})).await;
    assert!(comment.get("minified").is_none(), "{comment}");
    assert!(comment.to_string().contains("// TODO: tidy"), "{comment}");
}

/// With `output.minifyDefault` off, a ghGetFileContent read that omits view
/// is served `auto` when it loads a file (whole, `ranges` or `block`): spare
/// layout goes and every comment stays. A plain `matchString` quote stays
/// exact, and a localFetch read is never changed.
#[tokio::test]
async fn the_smart_default_serves_auto_to_github_file_loads_and_exact_to_quotes() {
    use base64::Engine as _;
    let source = "// TODO: tidy\nfn add(a: i32, b: i32) -> i32 {\n        let sum   =   a + b;\n        let twice   =   sum * 2;\n        twice // done\n}\n";
    let server = MockServer::builder().start().await;
    let sha = "2222222222222222222222222222222222222222";
    octocode_test_support::mock_http::list_in_trees(&server, "o", "r", "lib.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/contents/lib.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64","sha":"3333333333333333333333333333333333333333",
            "content":base64::engine::general_purpose::STANDARD.encode(source)})))
        .mount(&server)
        .await;
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    std::fs::write(cwd.path().join("lib.rs"), source).expect("file");
    let api = format!("{}/api/v3", server.uri());
    let rc = json!({"github":{"apiUrl":api},"output":{"minifyDefault":false}});
    let runtime = runtime(home.path(), cwd.path(), &rc);
    let read = |extra: Value| {
        let runtime = &runtime;
        async move {
            let mut row = json!({"owner":"o","repo":"r","path":"lib.rs","ref":sha});
            row.as_object_mut()
                .expect("row")
                .extend(extra.as_object().expect("extra").clone());
            data(&call(runtime, "ghGetFileContent", row).await).clone()
        }
    };
    let whole = read(json!({})).await;
    assert_eq!(whole["minified"], json!(true), "{whole}");
    assert!(
        whole.to_string().contains("// TODO: tidy"),
        "comments stay: {whole}"
    );
    assert!(
        whole.to_string().contains("// done"),
        "comments stay: {whole}"
    );
    let quote = read(json!({"matchString": ["sum"]})).await;
    assert!(quote.get("minified").is_none(), "{quote}");
    let exact = read(json!({"view": "content"})).await;
    assert!(exact.get("minified").is_none(), "{exact}");
    let local = data(&call(&runtime, "localFetch", json!({"path": "lib.rs"})).await).clone();
    assert!(local.get("minified").is_none(), "{local}");
}

/// The same setting states the view of a ghGetFileContent read.
#[tokio::test]
async fn minify_default_states_the_view_of_github_reads_that_leave_it_out() {
    use base64::Engine as _;
    let server = MockServer::builder().start().await;
    let sha = "2222222222222222222222222222222222222222";
    octocode_test_support::mock_http::list_in_trees(&server, "o", "r", "lib.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/contents/lib.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64","sha":"3333333333333333333333333333333333333333",
            "content":base64::engine::general_purpose::STANDARD.encode(MINIFY_SOURCE)})))
        .mount(&server)
        .await;
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let api = format!("{}/api/v3", server.uri());
    let read = |minify: bool| {
        let rc = json!({"github":{"apiUrl":api},"output":{"minifyDefault":minify}});
        let runtime = runtime(home.path(), cwd.path(), &rc);
        async move {
            let row = json!({"owner":"o","repo":"r","path":"lib.rs","ref":sha});
            data(&call(&runtime, "ghGetFileContent", row).await).clone()
        }
    };
    let on = read(true).await;
    assert_eq!(on["minified"], json!(true), "{on}");
    assert!(!on.to_string().contains("TODO"), "{on}");
    let off = read(false).await;
    assert!(off.get("minified").is_none(), "{off}");
    assert!(off.to_string().contains("// TODO: tidy"), "{off}");
}
