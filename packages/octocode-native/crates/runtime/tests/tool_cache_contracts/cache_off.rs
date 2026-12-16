//! `storage.cache = false` (`OCTOCODE_CACHE=false`): a call reuses nothing an
//! earlier call computed and keeps nothing for a later one, in memory or on
//! disk, while a cursor it issues still serves the next page and
//! `ghCloneRepo` still follows `storage.mode` alone.
use super::*;
use crate::support::Run as _;

fn cache_off() -> (&'static str, String) {
    ("OCTOCODE_CACHE", "false".into())
}

/// Every file under the home's reuse directories (`cache/`).
fn reuse_files(workspace: &Workspace) -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.file_name().is_some_and(|name| name != ".cache-epoch") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&workspace.home.join("cache"), &mut out);
    out
}

/// Walk a paged `localFetch` of `file` through every cursor: the lines read.
async fn paged_lines(
    runtime: &octocode_native::runtime::ToolRuntime,
    file: &std::path::Path,
) -> (Vec<String>, usize) {
    let mut pending =
        vec![json!({"queries":[{"path":file,"view":"content"}],"responseChars":1200})];
    let (mut lines, mut calls) = (Vec::new(), 0);
    while let Some(input) = pending.pop() {
        calls += 1;
        assert!(calls < 100, "continuations terminate");
        let output = runtime
            .run(format!("page-{calls}"), "localFetch".into(), input)
            .await
            .expect("page")
            .structured_content;
        for row in output["results"].as_array().expect("results") {
            assert!(row["data"].get("errorCode").is_none(), "{row}");
            lines.extend(
                row["data"]["content"]
                    .as_str()
                    .expect("content")
                    .lines()
                    .map(|line| {
                        octocode_runtime_base::response::numbered::numbered_row(line)
                            .expect("numbered")
                            .text
                            .to_owned()
                    }),
            );
            pending.extend(
                row["data"]["next"]
                    .as_object()
                    .into_iter()
                    .flat_map(|next| next.values())
                    .map(|call| call["input"].clone()),
            );
        }
        pending.extend(output.pointer("/next/input").cloned());
    }
    (lines, calls)
}

#[tokio::test]
async fn cache_off_pages_through_cursors_in_either_storage_mode() {
    for mode in ["persistent", "memory"] {
        let workspace = Workspace::new();
        let body = (1..=36)
            .map(|line| format!("line-{line:02} {}\n", "evidence ".repeat(12)))
            .collect::<String>();
        let file = workspace.write("evidence.txt", &body);
        let runtime = workspace.runtime(&[cache_off(), ("OCTOCODE_STORAGE_MODE", mode.into())]);
        let (lines, calls) = paged_lines(&runtime, &file).await;
        assert!(calls > 1, "{mode}: the read spans pages");
        assert_eq!(
            lines,
            body.lines().collect::<Vec<_>>(),
            "{mode}: every line once"
        );
        runtime.close().await;
    }
}

#[tokio::test]
async fn cache_off_keeps_no_reuse_files_where_caching_on_does() {
    let mut kept = Vec::new();
    for cache in [true, false] {
        let workspace = Workspace::new();
        for dir in 0..8 {
            workspace.write(
                &format!("src/m{dir}/lib.rs"),
                format!("pub fn probe_{dir}() -> usize {{ {dir} }}\n// cache_off_probe_token\n"),
            );
        }
        let mut settings = vec![("OCTOCODE_STORAGE_MODE", "persistent".to_owned())];
        if !cache {
            settings.push(cache_off());
        }
        let runtime = workspace.runtime(&settings);
        for _ in 0..2 {
            let outcome = call(
                &runtime,
                "localSearch",
                json!({"rgCommand": format!("rg -i cache_off_probe_token '{}'", workspace.workspace.display())}),
            )
            .await
            .unwrap();
            assert_eq!(
                row_status(&outcome),
                "success",
                "{}",
                outcome.structured_content
            );
        }
        let outcome = call(&runtime, "graphBuild", json!({"path": workspace.workspace}))
            .await
            .unwrap();
        assert_eq!(
            row_status(&outcome),
            "success",
            "{}",
            outcome.structured_content
        );
        runtime.close().await;
        let graph = workspace.workspace.join(".octocode/graph");
        assert!(
            graph.join("latest").exists(),
            "the requested snapshot is an output"
        );
        kept.push((reuse_files(&workspace), graph.join(".facts").exists()));
    }
    let [(on_files, on_facts), (off_files, off_facts)] =
        <[_; 2]>::try_from(kept).expect("two runs");
    assert!(
        !on_files.is_empty() || on_facts,
        "caching on keeps something for reuse, so the contrast is real"
    );
    assert_eq!(
        off_files,
        Vec::<std::path::PathBuf>::new(),
        "caching off writes no reuse file"
    );
    assert!(
        !off_facts,
        "caching off keeps no graph extraction checkpoint"
    );
}

/// A commit-pinned body is fetched again by each call: no provider answer
/// is reused.
#[tokio::test]
async fn cache_off_reads_a_pinned_body_on_every_call() {
    let server = MockServer::builder().start().await;
    let sha = sha('b');
    octocode_test_support::mock_http::list_in_trees(&server, "o", "r", "file.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/contents/file.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file", "encoding":"base64", "content":STANDARD.encode("hello cache\n")
        })))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let mut settings = support::github_api(&server).to_vec();
    settings.push(cache_off());
    let runtime = workspace.runtime(&settings);
    let query = json!({"owner":"o","repo":"r","path":"file.rs","ref":sha});
    for _ in 0..2 {
        let outcome = call(&runtime, "ghGetFileContent", query.clone())
            .await
            .unwrap();
        assert_eq!(row_status(&outcome), "success");
        assert_eq!(
            row_data(&outcome)["content"],
            octocode_runtime_base::response::numbered::fixture_rows("1\thello cache\n")
        );
    }
    let requests = server.received_requests().await.unwrap_or_default();
    let body_reads = requests
        .iter()
        .filter(|request| request.url.path() == "/api/v3/repos/o/r/contents/file.rs")
        .count();
    assert_eq!(body_reads, 2, "{requests:?}");
    runtime.close().await;
    assert_eq!(reuse_files(&workspace), Vec::<std::path::PathBuf>::new());
}

/// `ghCloneRepo` needs persistent storage, not caching.
#[tokio::test]
async fn clone_admission_follows_storage_mode_not_cache() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
        .mount(&server)
        .await;
    for (mode, admitted) in [("persistent", true), ("memory", false)] {
        let workspace = Workspace::new();
        let mut settings = support::github_api(&server).to_vec();
        settings.extend([
            ("OCTOCODE_ENABLE_CLONE", "true".to_owned()),
            ("OCTOCODE_STORAGE_MODE", mode.to_owned()),
            cache_off(),
        ]);
        let runtime = workspace.runtime(&settings);
        let outcome = call(
            &runtime,
            "ghCloneRepo",
            json!({"owner": "a", "repo": "one"}),
        )
        .await;
        match outcome {
            Ok(outcome) => {
                assert!(admitted, "{mode}: {}", outcome.structured_content);
                assert_eq!(
                    row_status(&outcome),
                    "error",
                    "the mock refuses the clone itself"
                );
                assert_ne!(
                    row_data(&outcome)["errorCode"],
                    "persistentStorageDisabled",
                    "{mode}"
                );
            }
            Err(error) => {
                assert!(!admitted, "{mode}: {error:?}");
                // Memory storage leaves the tool unavailable for lack of
                // persistent storage, before any row runs.
                assert!(
                    matches!(
                        error.code,
                        octocode_contract_types::ErrorCode::MissingConfiguration
                            | octocode_contract_types::ErrorCode::PersistentStorageDisabled
                    ),
                    "{error:?}"
                );
                assert!(error.message.contains("storage"), "{error:?}");
            }
        }
        runtime.close().await;
    }
}
