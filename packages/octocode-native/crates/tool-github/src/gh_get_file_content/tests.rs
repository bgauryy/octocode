use super::*;
use crate::gh_shared::test_support::{default_context, fixture_context, mock_provider};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_contract_types::ErrorCode;
use octocode_github::RetryPolicy;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_test_support::mock_http::mount_json;
use octocode_tools_shared::source_view::{ReadStatus, process_fetched_content};
use serde_json::json;
use std::{path::Path, time::Duration};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

mod blocks;
mod continuations;
mod lfs;
mod long_reads;
mod misses;
mod missing_repository;
pub mod paths;
mod redaction;
mod renamed;
mod reply_keys;
mod rows;
mod windows;
mod worker;

/// A call context that ends in ten seconds.
fn test_context() -> octocode_runtime_base::execution::ExecutionContext {
    octocode_runtime_base::execution::ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(std::time::Instant::now() + Duration::from_secs(10)),
        response_window: None,
        github_credential: None,
    }
}

/// Shaping over the test scanner [`Safe`].
fn shaping() -> Shaping<Safe> {
    Shaping {
        security: Safe,
        context: test_context(),
    }
}

async fn execute_default_regex(
    provider: &GitHubProvider,
    query: &GhGetFileContentQuery,
    request_context: &RequestContext,
    window: Option<usize>,
) -> Result<GhGetFileContentResult, ProviderError> {
    execute(
        provider,
        query,
        request_context,
        window,
        shaping(),
        &|_| false,
        &mut None,
    )
    .await
    .map(|read| read.expect("no target is withheld"))
}

#[derive(Clone)]
struct Safe;
impl ContentScan for Safe {
    fn sanitize(&self, text: &str, _: &Path) -> Result<(String, Vec<String>), (ErrorCode, String)> {
        Ok((text.replace("TOKEN", "[REDACTED]"), vec![]))
    }
}

/// The row window [`read`] reads with.
const READ_WINDOW: usize = 50_000;

async fn read(provider: &GitHubProvider, query: Value) -> GhGetFileContentResult {
    let query = query;
    let query: GhGetFileContentQuery = serde_json::from_value(query).expect("query");
    execute_default_regex(provider, &query, &default_context(), Some(READ_WINDOW))
        .await
        .expect("result")
}

async fn run_default(
    provider: &GitHubProvider,
    query: Value,
) -> Result<ToolData, crate::gh_shared::GhFailure> {
    let query = query;
    let query: GhGetFileContentQuery = serde_json::from_value(query).expect("query");
    run(
        provider,
        &query,
        Ok(&default_context()),
        None,
        shaping(),
        &|_| false,
    )
    .await
    .map(|read| read.expect("no target is withheld"))
}

/// A file larger than one GitHub response is no caller mistake: no range or
/// pattern shrinks what GitHub serves whole. The row says the tool cannot
/// serve it (`unservable`), names the limit, and offers the clone that can,
/// pinned at the commit the read resolved.
#[test]
fn a_file_past_the_response_limit_is_unservable_and_offers_a_clone() {
    let query: octocode_contract_types::GhGetFileContentQuery = serde_json::from_value(json!({
        "owner": "o", "repo": "r", "path": "data/huge.json",
        "ranges": [{"startLine": 1, "endLine": 20}]
    }))
    .expect("query");
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let failed = errors::failure(
        octocode_github::ProviderError::new(
            octocode_github::ProviderErrorKind::ResponseTooLarge,
            "GitHub response exceeded configured byte limit",
        ),
        &query,
        Some(sha),
        None,
    );
    assert_eq!(failed.error.code(), ErrorCode::Unavailable);
    assert!(
        failed
            .message
            .contains(&octocode_io::budget::PROVIDER_BODY_BYTES.to_string()),
        "{}",
        failed.message
    );
    // A restricted catalog may drop the clone call and all local tools.
    let hint = failed.hints.join(" ");
    assert!(hint.contains("local checkout"), "{hint}");
    for unavailable in ["related", "ghCloneRepo", "localFetch"] {
        assert!(!hint.contains(unavailable), "{hint}");
    }
    let calls = failed.calls.as_deref().expect("a route");
    let clone = &calls["clone"];
    assert_eq!(clone["tool"], "ghCloneRepo", "{calls}");
    assert_eq!(
        clone["input"]["queries"][0]["paths"],
        json!(["data/huge.json"]),
        "{calls}"
    );
    assert_eq!(clone["input"]["queries"][0]["ref"], sha, "{calls}");
}

#[test]
fn binary_files_attach_parent_tree_recovery_and_images_also_attach_clasify() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let binary_error = || {
        octocode_github::ProviderError::new(
            octocode_github::ProviderErrorKind::Validation,
            "Binary file (512 bytes, blob abc); ghGetFileContent returns text only.",
        )
        .with_reason(octocode_github::ProviderErrorReason::BinaryFile)
    };

    for (path, expected_parent) in [("dist/module.wasm", "dist"), ("blob.bin", ".")] {
        let query: octocode_contract_types::GhGetFileContentQuery =
            serde_json::from_value(json!({"owner": "o", "repo": "r", "path": path}))
                .expect("query");
        let failed = errors::failure(binary_error(), &query, Some(sha), None);
        let calls = failed.calls.as_deref().expect("binary recovery leads");
        assert_eq!(calls["viewTree"]["tool"], "ghStructure", "{calls}");
        assert_eq!(
            calls["viewTree"]["input"]["queries"][0]["path"], expected_parent,
            "{calls}"
        );
        assert_eq!(
            calls["viewTree"]["input"]["queries"][0]["ref"], sha,
            "{calls}"
        );
        assert!(
            calls.get("clasify").is_none(),
            "non-image binary must not offer clasify: {calls}"
        );
    }

    for path in [
        "assets/logo.png",
        "assets/photo.JPG",
        "assets/hero.jpeg",
        "assets/anim.gif",
        "assets/banner.WEBP",
    ] {
        let query: octocode_contract_types::GhGetFileContentQuery =
            serde_json::from_value(json!({"owner": "o", "repo": "r", "path": path}))
                .expect("query");
        let failed = errors::failure(binary_error(), &query, Some(sha), None);
        let calls = failed.calls.as_deref().expect("image recovery leads");
        assert_eq!(calls["viewTree"]["tool"], "ghStructure", "{calls}");
        assert_eq!(
            calls["viewTree"]["input"]["queries"][0]["path"], "assets",
            "{calls}"
        );
        assert_eq!(
            calls["viewTree"]["input"]["queries"][0]["ref"], sha,
            "{calls}"
        );
        let clasify = &calls["clasify"];
        assert_eq!(clasify["tool"], "clasify", "{calls}");
        let row = &clasify["input"]["queries"][0];
        assert_eq!(row["operation"], "evaluate", "{calls}");
        assert_eq!(row["preview"], true, "{calls}");
        assert_eq!(row["source"]["tool"], "ghGetFileContent", "{calls}");
        assert_eq!(
            row["source"]["query"],
            json!({"owner": "o", "repo": "r", "path": path, "ref": sha}),
            "{calls}"
        );
    }
}

/// A page that holds only the repeat of a secret the file names elsewhere
/// hides it, judged by the real scanner.
#[tokio::test]
async fn a_read_hides_a_secret_the_file_repeats() {
    const VALUE: &str = "Zk82Lmq9Rt5Xw3Bn";
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    mount_json(
        &server,
        "/api/v3/repos/a/b/commits/main",
        200,
        json!({"sha": sha}),
    )
    .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "src/a.ts").await;
    let text = format!("const apiKey = \"{VALUE}\";\n\n\n\n\n\nsend(\"{VALUE}\", \"password\");\n");
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/src%2Fa.ts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file", "encoding": "base64", "content": STANDARD.encode(text)
        })))
        .mount(&server)
        .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query: GhGetFileContentQuery = serde_json::from_value(json!({
        "owner": "a", "repo": "b", "path": "src/a.ts", "ref": "main",
        "ranges": [{"startLine": 7, "endLine": 7}]
    }))
    .expect("ghGetFileContent query");
    let result = execute(
        &provider,
        &query,
        &fixture_context(Duration::from_secs(2), 4096),
        None,
        Shaping {
            security: octocode_runtime_base::security::ContentSecurity::new(),
            context: test_context(),
        },
        &|_| false,
        &mut None,
    )
    .await
    .expect("result")
    .expect("no target is withheld");
    assert_eq!(
        result.file.content.content.as_deref(),
        Some("send(\"[REDACTED-TOKENASSIGNMENT]\", \"password\");\n")
    );
}
