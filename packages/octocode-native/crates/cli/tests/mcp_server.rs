//! `octocode-mcp mcp` over real stdio, one process per protocol era: the
//! handshake, the listing, a tool call, the protocol error of an unlisted
//! tool, and the exit on stdin close; `prewarm` covers the language-server
//! prewarm after `initialize`, `progress` a rate-limit wait's progress
//! notifications.

use crate::support;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use server::{Server, assert_cli_json_parity, local_search, tool_names};
use support::Workspace;

mod cancel;
mod clasify;
mod entry;
mod graph_tools;
mod identity;
#[cfg(unix)]
mod prewarm;
mod progress;
mod server;
mod span_lines;
#[cfg(unix)]
mod warm;

#[test]
fn serves_the_2025_era_over_stdio() {
    let workspace = Workspace::new();
    std::fs::write(workspace.workspace.join("a.txt"), "alpha\nbeta needle\n").unwrap();
    let mut server = Server::start(&workspace);

    let init = server.request(
        "initialize",
        json_fixture(
            r#"{
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }"#,
        ),
    );
    let result = &init["result"];
    assert_eq!(result["serverInfo"]["name"], "octocode-mcp");
    assert_eq!(result["capabilities"]["tools"]["listChanged"], false);
    let instructions = result["instructions"].as_str().expect("instructions");
    assert!(!instructions.is_empty());
    server.send(&json_fixture(
        r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
    ));

    let list = server.request("tools/list", json!({}));
    let names = tool_names(&list);
    assert!(names.contains(&"localSearch"), "{names:?}");
    assert!(!names.contains(&"run"), "only canonical tools are listed");
    // The brief shares the enabled names and safety rules. Full guidance
    // respects storage and tool gates even when read separately.
    assert!(names.iter().all(|name| instructions.contains(name)));
    let presentation =
        octocode_runtime_base::contracts::cli_presentation().expect("embedded presentation");
    assert_eq!(
        Some(instructions),
        octocode_runtime_base::contracts::compose_discovery(presentation, &names).as_deref()
    );
    let uri = "octocode://research/instructions";
    let resources = server.request("resources/list", json!({}));
    assert_eq!(
        resources["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["uri"] == uri)
            .count(),
        1
    );
    let guide = server.request("resources/read", json!({"uri": uri}));
    let full = guide["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(instructions.len() < full.len());
    assert_eq!(
        full,
        octocode_runtime_base::contracts::compose_for_storage(
            presentation,
            |name| names.contains(&name),
            false,
        )
    );
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "localSearch")
        .unwrap();
    assert!(
        tool["inputSchema"].is_object(),
        "MCP declares its input schema"
    );
    assert!(list["result"].get("_meta").is_none());

    let call = server.request("tools/call", local_search("."));
    assert_eq!(call["result"]["isError"], false, "{call}");
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("a.txt") && text.contains("beta needle"),
        "{text}"
    );
    assert!(call["result"].get("structuredContent").is_none(), "{call}");
    assert!(serde_json::from_str::<Value>(text).unwrap().is_object());

    let invalid = server.request(
        "tools/call",
        json_fixture(
            r#"{
                "name": "localSearch",
                "arguments": {"queries": [{"rgCommand": "rg needle", "needle": "needle"}]}
            }"#,
        ),
    );
    assert_eq!(
        invalid["result"]["isError"], true,
        "an unknown field stays rejected: {invalid}"
    );
    let unlisted = server.request(
        "tools/call",
        json_fixture(r#"{"name": "noSuchTool", "arguments": {}}"#),
    );
    assert_eq!(unlisted["error"]["code"], -32602);
    assert_eq!(unlisted["error"]["message"], "Tool noSuchTool not found");
    // A tool the server knows but leaves unlisted is refused by admission
    // with the setting that would list it, as a tool error rather than a
    // protocol "not found".
    assert!(!names.contains(&"ghCloneRepo"), "{names:?}");
    let gated = server.request(
        "tools/call",
        json_fixture(
            r#"{
                "name": "ghCloneRepo",
                "arguments": {"queries": [{"owner": "o", "repo": "r"}]}
            }"#,
        ),
    );
    assert!(gated.get("error").is_none(), "{gated}");
    assert_eq!(gated["result"]["isError"], true, "{gated}");
    let text = gated["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("OCTOCODE_ENABLE_CLONE"), "{text}");

    assert!(server.finish().success());
}

#[test]
fn every_result_shape_sends_json_once_and_matches_cli() {
    let workspace = Workspace::new();
    std::fs::write(
        workspace.workspace.join("a.txt"),
        (0..200)
            .map(|line| format!("needle {line}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let mut server = Server::start(&workspace);
    server.request(
        "initialize",
        json_fixture(
            r#"{
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }"#,
        ),
    );
    server.send(&json_fixture(
        r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
    ));

    for (tool, input) in [
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.txt"}]}"#),
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.txt"}, {"path": "missing.txt"}]}"#),
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "missing.txt"}]}"#),
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.txt", "matchstring": "x"}]}"#),
        ),
    ] {
        assert_cli_json_parity(&workspace, &mut server, tool, input);
    }
    // A separate paged execution has a fresh opaque cursor and expiry. The
    // same-fixture projection test in cli/output.rs pins its exact bytes.
    let paged = server.request(
        "tools/call",
        json_fixture(
            r#"{
                "name": "localSearch",
                "arguments": {
                    "queries": [{"rgCommand": "rg -i needle a.txt"}],
                    "responseChars": 900
                }
            }"#,
        ),
    );
    assert!(
        paged["result"].get("structuredContent").is_none(),
        "{paged}"
    );
    assert_eq!(paged["result"]["content"].as_array().map(Vec::len), Some(1));
    assert!(
        paged["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("\"next\":{\"tool\""))
    );
    assert!(server.finish().success());
}

#[test]
fn serves_the_2026_era_over_stdio() {
    let workspace = Workspace::new();
    std::fs::write(workspace.workspace.join("a.txt"), "beta needle\n").unwrap();
    let mut server = Server::start(&workspace);
    let meta = json_fixture(
        r#"{
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"}
        }"#,
    );

    let discover = server.request("server/discover", json!({"_meta": meta}));
    let result = &discover["result"];
    assert!(
        result["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!("2026-07-28")),
        "{result}"
    );
    assert_eq!(
        result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "octocode-mcp"
    );

    let list = server.request("tools/list", json!({"_meta": meta.clone()}));
    assert!(tool_names(&list).contains(&"localSearch"));
    assert_eq!(list["result"]["resultType"], "complete");
    assert_eq!(
        list["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["title"],
        "Octocode MCP"
    );

    let resources = server.request("resources/list", json!({"_meta": meta.clone()}));
    assert!(resources["result"]["resources"].is_array(), "{resources}");
    assert!(
        resources["result"]["_meta"]
            .get("io.modelcontextprotocol/serverInfo")
            .is_some(),
        "{resources}"
    );

    let templates = server.request("resources/templates/list", json!({"_meta": meta.clone()}));
    assert!(
        templates["result"]["resourceTemplates"].is_array(),
        "{templates}"
    );
    assert!(
        templates["result"]["_meta"]
            .get("io.modelcontextprotocol/serverInfo")
            .is_some(),
        "{templates}"
    );

    let read = server.request(
        "resources/read",
        json!({"uri": "octocode://research/tool-flow", "_meta": meta.clone()}),
    );
    assert!(
        read["result"]["contents"][0]["text"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "{read}"
    );
    assert!(
        read["result"]["_meta"]
            .get("io.modelcontextprotocol/serverInfo")
            .is_some(),
        "{read}"
    );

    for method in ["tools/list", "resources/list", "resources/templates/list"] {
        let invalid_cursor = server.request(
            method,
            json!({"cursor": "bogus-page", "_meta": meta.clone()}),
        );
        assert_eq!(
            invalid_cursor["error"]["code"], -32602,
            "{method}: {invalid_cursor}"
        );
        assert_eq!(
            invalid_cursor["error"]["message"], "Unknown cursor",
            "{method}: {invalid_cursor}"
        );
    }

    let draft_meta = json_fixture(
        r#"{
            "io.modelcontextprotocol/protocolVersion": "draft-2026-08-01",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"}
        }"#,
    );
    let draft_read = server.request(
        "resources/read",
        json!({"uri": "octocode://research/tool-flow", "_meta": draft_meta}),
    );
    assert!(
        draft_read["result"].get("_meta").is_none(),
        "non-YYYY-MM-DD draft protocol string must not attach 2026-07-28 _meta: {draft_read}"
    );

    let mut params = local_search(".");
    params["_meta"] = meta;
    let call = server.request("tools/call", params);
    assert_eq!(call["result"]["resultType"], "complete", "{call}");
    assert!(
        call["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("beta needle")
    );
    assert!(
        call["result"]["_meta"]
            .get("io.modelcontextprotocol/serverInfo")
            .is_some()
    );

    assert!(server.finish().success());
}

/// The research launcher cannot serve graph tools, even on its full preset.
/// All other instructions must survive in the order the skill gives them.
fn research_guide() -> String {
    let guide = support::tool_flow_guide();
    let mut graph = false;
    let mut lines = Vec::new();
    for line in guide.lines() {
        if line.starts_with("## ") {
            graph = line == "## Graph";
        }
        if !graph && !line.contains("graphBuild") && !line.contains("graphQuery") {
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// With all research tools enabled the guide matches its skill sources.
/// Clone needs a persistent workspace even with the full preset.
#[test]
fn the_tool_flow_is_readable_as_a_resource() {
    let workspace = Workspace::new();
    let persistent = workspace.persistent_cli();
    let mut server = Server::start_persistent(
        &persistent,
        &[
            ("OCTOCODE_TOOLS_PRESET", "full"),
            ("OCTOCODE_TYPESAFE_KEY", "fixture-key"),
            ("OCTOCODE_ENABLE_CLONE", "true"),
            ("OCTOCODE_ENABLE_SECURITY", "true"),
        ],
    );
    let init = server.request(
        "initialize",
        json_fixture(
            r#"{
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }"#,
        ),
    );
    assert!(
        init["result"]["capabilities"]["resources"].is_object(),
        "{init}"
    );
    let uri = "octocode://research/tool-flow";
    server.send(&json_fixture(
        r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
    ));
    let listed = server.request("resources/list", json!({}));
    let templates = server.request("resources/templates/list", json!({}));
    let templates = templates["result"]["resourceTemplates"]
        .as_array()
        .expect("templates");
    let ast_uri = "octocode://contract/input/structureSearch/{operation}";
    assert!(
        templates
            .iter()
            .any(|entry| entry["uriTemplate"] == ast_uri)
    );
    let read = server.request(
        "resources/read",
        json!({"uri":ast_uri.replace("{operation}", "match")}),
    );
    // The operation's row as an agent reads it: the stored compact
    // signature after its legend, as text.
    let content = &read["result"]["contents"][0];
    let details = content["text"].as_str().expect("operation resource");
    assert_eq!(content["mimeType"], "text/plain", "{read}");
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let lean = &presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["name"] == "structureSearch")
        .expect("structureSearch")["lean"]["selections"]["operation=match"];
    assert!(
        details.ends_with(&format!(
            "\nLegend: {}\n{}",
            lean["legend"].as_str().expect("legend"),
            lean["signature"].as_str().expect("signature")
        )),
        "{details}"
    );
    assert!(serde_json::from_str::<serde_json::Value>(details).is_err());
    assert!(
        templates.iter().all(|entry| entry["mimeType"]
            == if entry["uriTemplate"] == "octocode://contract/tools/{names}" {
                "application/json"
            } else {
                "text/plain"
            }),
        "{templates:?}"
    );
    for uri in [
        "octocode://contract/input/structureSearch/unknown",
        "octocode://contract/input/graphQuery/deps",
    ] {
        let read = server.request("resources/read", json!({"uri": uri}));
        assert!(read.get("error").is_some(), "{read}");
    }
    let listed_uris: Vec<&str> = listed["result"]["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .filter_map(|resource| resource["uri"].as_str())
        .collect();
    assert!(listed_uris.contains(&uri), "{listed}");
    // An output view follows its listed tool.
    assert!(
        listed_uris.contains(&"octocode://contract/output/localSearch"),
        "{listed}"
    );
    assert!(
        listed_uris.contains(&"octocode://contract/output/clasify"),
        "{listed}"
    );
    // The output resource is the text `schema <tool> --view output` prints.
    let read = server.request(
        "resources/read",
        json!({"uri": "octocode://contract/output/localSearch"}),
    );
    let content = &read["result"]["contents"][0];
    assert_eq!(content["mimeType"], "text/plain", "{read}");
    let printed = workspace
        .cli()
        .args(["schema", "localSearch", "--view", "output"])
        .output()
        .expect("output view");
    assert!(printed.status.success());
    assert_eq!(
        content["text"].as_str().expect("output resource"),
        std::str::from_utf8(&printed.stdout)
            .expect("UTF-8")
            .trim_end()
    );
    let references = support::research_references();
    // Follow every sibling link from the tool flow: each must be listed and
    // read back as its research guidance (the tool flow as its research
    // sections, any other as its file). A link with a path segment points into the
    // installed skill, outside the served references.
    let mut pending = vec![uri.to_string()];
    let mut read_uris = Vec::new();
    while let Some(current) = pending.pop() {
        if read_uris.contains(&current) {
            continue;
        }
        let read = server.request("resources/read", json!({"uri": current}));
        let text = read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{current} is not readable: {read}"));
        let source = if current == uri {
            research_guide()
        } else {
            let file = current.rsplit('/').next().expect("file");
            std::fs::read_to_string(references.join(file)).expect("skill file")
        };
        assert_eq!(text.trim_end(), source.trim_end(), "{current}");
        assert!(
            listed_uris.contains(&current.as_str()),
            "{current} unlisted"
        );
        for target in markdown_links(text) {
            let path = target.split('#').next().unwrap_or_default();
            if !path.is_empty() && !path.contains('/') {
                pending.push(format!("octocode://research/{path}"));
            }
        }
        read_uris.push(current);
    }
    assert!(read_uris.len() > 1, "the tool flow links no reference");
    let unknown = server.request(
        "resources/read",
        json_fixture(r#"{"uri": "octocode://nope"}"#),
    );
    assert!(unknown["error"].is_object(), "{unknown}");
    assert!(server.finish().success());
}

/// The target of every inline `[text](target)` link in a markdown text.
fn markdown_links(text: &str) -> Vec<&str> {
    text.split("](")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .collect()
}

#[test]
fn a_rejected_call_leaves_the_server_serving() {
    let workspace = Workspace::new();
    let mut server = Server::start(&workspace);
    server.request(
        "initialize",
        json_fixture(
            r#"{
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }"#,
        ),
    );
    server.send(&json_fixture(
        r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
    ));

    let empty = server.request(
        "tools/call",
        json_fixture(r#"{"name": "localSearch", "arguments": {"queries": []}}"#),
    );
    assert_eq!(empty["result"]["isError"], true, "{empty}");
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));

    // `tools/call` arguments that are no object are a call we know, not an
    // unknown method: the error says what to send.
    let listed = server.request(
        "tools/call",
        json_fixture(
            r#"{
                "name": "localSearch",
                "arguments": [{"rgCommand": "rg x"}]
            }"#,
        ),
    );
    assert_eq!(listed["error"]["code"], -32602, "{listed}");
    let message = listed["error"]["message"].as_str().expect("message");
    assert!(message.contains("{\"queries\":[...]}"), "{listed}");
    assert_eq!(
        server.request("no/such/method", json!({}))["error"]["code"],
        -32601,
    );
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));

    assert!(server.finish().success());
}

#[test]
fn schema_resources_share_the_session_catalog_and_reject_mixed_access() {
    let workspace = Workspace::new();
    let mut server = Server::start_with(&workspace, &[("TOOLS_TO_RUN", "localSearch,localFetch")]);
    server.request("initialize", json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    server.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let root = "octocode://contract/tools";
    let read = |server: &mut Server, uri: &str| -> Value {
        let reply = server.request("resources/read", json!({"uri":uri}));
        let item = &reply["result"]["contents"][0];
        assert_eq!(item["mimeType"], "application/json", "{reply}");
        serde_json::from_str(item["text"].as_str().unwrap()).unwrap()
    };
    let index = read(&mut server, root);
    let group = read(&mut server, &format!("{root}/localFetch%2ClocalSearch"));
    let all = server.request("tools/list", json!({}));
    let tools = all["result"]["tools"].as_array().unwrap();
    // The index lists the enabled tool names, sorted; the listing carries no
    // title (catalog tokens every request re-reads).
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(index, json!(names));
    for tool in tools {
        assert!(tool.get("title").is_none(), "{tool}");
    }
    let tool_named = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} in the listing"))
            .clone()
    };
    for (index, name) in ["localFetch", "localSearch"].iter().enumerate() {
        let listed = tool_named(name);
        let full = &group[index];
        for field in ["name", "description", "annotations"] {
            assert_eq!(full[field], listed[field]);
        }
        assert_eq!(read(&mut server, &format!("{root}/{name}")), json!([full]));
        let fields = |value: &Value| {
            value["inputSchema"]["properties"]["queries"]["items"]["properties"]
                .as_object()
                .expect("row properties")
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        let all = fields(full);
        assert!(fields(&listed).iter().all(|key| all.contains(key)));
        assert!(all.len() > fields(&listed).len());
        assert!(full["outputSchema"]["$defs"].is_object());
    }
    for bad in [
        "",
        "localSearch,",
        "localSearch,localSearch",
        "ghSearchCode",
        "localSearch,ghSearchCode",
        "../localSearch",
    ] {
        let reply = server.request("resources/read", json!({"uri":format!("{root}/{bad}")}));
        assert_eq!(reply["error"]["code"], -32002, "{reply}");
    }
}
