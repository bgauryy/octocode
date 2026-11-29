//! Graph tools are CLI commands of the graph distribution, never MCP tools:
//! no MCP server lists or runs them, and a CLI walk follows its own cursors.

use super::server::Server;
use crate::support::Workspace;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

fn next_input(page: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(page).expect("JSON page");
    Some(value["next"]["input"].clone()).filter(Value::is_object)
}

#[test]
fn graph_issues_walk_spans_pages_on_the_cli() {
    let workspace = Workspace::new();
    for file in 0..40 {
        std::fs::write(
            workspace.workspace.join(format!("m{file}.ts")),
            format!("import {{ g }} from './missing{file}';\nexport function f{file}() {{ return g({file}); }}\n"),
        )
        .unwrap();
    }
    let build = workspace
        .cli()
        .args([
            "__graph",
            "graphBuild",
            &json_fixture(r#"{"queries": [{"path": "."}]}"#).to_string(),
        ])
        .output()
        .expect("graphBuild");
    assert!(build.status.success(), "{build:?}");

    // Persistent storage starts a warm server: the fixture owns its socket
    // namespace and stops it when the test ends. Saved work must outlive a
    // CLI call.
    let persistent = workspace.persistent_cli();
    let mut input = json_fixture(
        r#"{
            "queries": [{"operation": "issues"}],
            "responseChars": 1500
        }"#,
    );
    let mut pages = 0;
    loop {
        let output = persistent
            .cli()
            .args(["__graph", "graphQuery", &input.to_string(), "--json"])
            .output()
            .expect("CLI --json");
        assert!(output.status.success(), "{output:?}");
        pages += 1;
        let page = String::from_utf8(output.stdout).expect("UTF-8");
        match next_input(&page) {
            Some(next) if pages < 200 => input = next,
            Some(_) => panic!("the walk never ended"),
            None => break,
        }
    }
    assert!(pages > 1, "the walk must span pages: {pages}");
}

/// The graph distribution's selector has no `mcp` command, whatever the
/// settings: no client can list graphBuild or graphQuery.
#[test]
fn the_graph_selector_serves_no_mcp_server() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .args(["__graph", "mcp"])
        .env("OCTOCODE_ENABLE_LOCAL", "true")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("__graph mcp");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn research_mcp_cannot_enable_graph_by_setting_or_direct_call() {
    for env in [
        &[("OCTOCODE_ENABLE_LOCAL", "true")][..],
        &[("OCTOCODE_TOOLS_PRESET", "full")][..],
        &[("OCTOCODE_TOOLS_PRESET", "local")][..],
        &[
            ("OCTOCODE_ENABLE_LOCAL", "true"),
            ("TOOLS_TO_RUN", "localSearch,graphBuild,graphQuery"),
        ][..],
    ] {
        research_mcp_serves_no_graph_tool(env);
    }
}

fn research_mcp_serves_no_graph_tool(env: &[(&str, &str)]) {
    let workspace = Workspace::new();
    let mut server = Server::start_with(&workspace, env);
    server.request("initialize", json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    server.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let list = server.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("research tools");
    assert!(tools.iter().any(|t| t["name"] == "localSearch"));
    for name in ["graphBuild", "graphQuery"] {
        assert!(!tools.iter().any(|t| t["name"] == name));
        let call = server.request("tools/call", json!({"name":name,"arguments":{}}));
        assert_eq!(call["error"]["code"], -32602);
        let resource = server.request(
            "resources/read",
            json!({"uri": format!("octocode://contract/output/{name}")}),
        );
        assert!(resource.get("error").is_some());
    }
}
