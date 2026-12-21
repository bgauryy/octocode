//! Scratch, not for the tree: one live query from the environment.
use super::*;

#[test]
fn live_query() {
    let Ok(root) = std::env::var("FIX_LSP_ROOT") else {
        return;
    };
    let root = Path::new(&root).canonicalize().expect("root");
    if let Ok(file) = std::env::var("FIX_LSP_FACTS") {
        for file in file.split(',') {
            let text = std::fs::read_to_string(root.join(file)).expect("text");
            let document =
                octocode_tools_shared::declarations::file_document(&text, file).expect("document");
            println!("== {file}");
            for d in &document.declarations {
                println!(
                    "  decl {} id={} parent={:?} kind={} name={} range={}-{} name_line={}",
                    d.name,
                    d.id,
                    d.parent,
                    d.kind,
                    d.name,
                    d.range.start.line,
                    d.range.end.line,
                    d.selection_range.start.line
                );
            }
            for e in &document.edges {
                println!("  edge {} -{}-> {}", e.from, e.relation, e.to);
            }
            for i in &document.imports {
                println!("  import {i:?}");
            }
        }
        return;
    }
    let pool = fake_server_pool();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: std::env::var("OCTOCODE_HOME").ok().map(PathBuf::from),
        env: std::env::vars().collect(),
        ..crate::lsp_search::LspExecutionConfig::default()
    };
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    for line in std::env::var("FIX_LSP_QUERIES").expect("queries").lines() {
        let mut query: serde_json::Value = serde_json::from_str(line).expect("json");
        let path = root.join(query["path"].as_str().unwrap_or("."));
        query["path"] = serde_json::json!(path.to_string_lossy());
        println!("#### {line}");
        let mut next = Some(query);
        while let Some(query) = next.take() {
            let query: LspSearchQuery = serde_json::from_value(query).expect("query");
            let began = Instant::now();
            match runtime.block_on(crate::lsp_search::execute(
                query,
                &octocode_runtime_base::execution::cancel::NeverCancel,
                &pool,
                &paths,
                &execution,
                None,
                crate::lsp_search::test_answers(),
            )) {
                Ok(row) => {
                    println!(
                        "[{} ms] {}",
                        began.elapsed().as_millis(),
                        serde_json::to_string_pretty(&row).expect("row")
                    );
                    if std::env::var("FIX_LSP_WALK").is_ok() {
                        next = row.pointer("/next/nextPage/input/queries/0").cloned();
                    }
                }
                Err(failure) => println!("FAILURE {failure:?}"),
            }
        }
    }
    runtime.block_on(pool.clear_all());
}
