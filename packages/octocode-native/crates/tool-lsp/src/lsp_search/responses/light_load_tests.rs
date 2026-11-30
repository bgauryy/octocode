use super::*;
use octocode_test_support::json_fixture;

fn config(light_load: bool) -> octocode_engine::lsp::types::LspLanguageServerConfig {
    octocode_engine::lsp::types::LspLanguageServerConfig {
        command: "rust-analyzer".to_owned(),
        args: None,
        workspace_root: "/home/clones/o/r/main".to_owned(),
        language_id: Some("rust".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load,
    }
}

fn row() -> Value {
    json_fixture(
        r#"{"files": [{"path": "/home/clones/o/r/main/src/lib.rs", "matches": []}], "matchCount": 0}"#,
    )
}

/// Answers from a server that loaded its fetched checkout light say so, once
/// per response; an answer from a server that loaded fully says nothing.
#[test]
fn a_light_load_answer_says_dependencies_were_not_loaded() {
    let rows = [true, true, false]
        .into_iter()
        .map(|light| {
            let mut row = row();
            flag_light_load(&mut row, &config(light));
            row
        })
        .collect::<Vec<_>>();
    let response = octocode_runtime_base::test_support::staged_response(
        octocode_runtime_base::id::ToolId::LspSearch,
        rows,
    );
    assert_eq!(
        response.to_string().matches(LIGHT_LOAD_NOTICE).count(),
        1,
        "{response}"
    );
    let mut full = row();
    flag_light_load(&mut full, &config(false));
    let response = octocode_runtime_base::test_support::staged_response(
        octocode_runtime_base::id::ToolId::LspSearch,
        vec![full],
    );
    assert!(
        !response.to_string().contains(LIGHT_LOAD_NOTICE),
        "{response}"
    );
}
