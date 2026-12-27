//! The key is resolved once at startup. The session's catalog governs
//! everything it advertises, including advice served only on demand.
use super::{Server, Workspace, tool_names};
use octocode_test_support::json_fixture;
use serde_json::json;

const KEY: &str = "OCTOCODE_TYPESAFE_KEY";
const VALUE: &str = "synthetic-scout-credential";

#[test]
fn clasify_discovery_and_admission_follow_the_resolved_configuration() {
    let workspace = Workspace::new();
    let config = json!({"classification":{"api":VALUE}}).to_string();
    check_session(&workspace, &[], false);
    workspace.write(".octocode/.octocoderc", &config);
    workspace.write(".octocode/.env", format!("{KEY}={VALUE}"));
    check_session(&workspace, &[("OCTOCODE_TOOLS_PRESET", "full")], false);
    check_session(
        &workspace,
        &[("TOOLS_TO_RUN", "localSearch,clasify")],
        false,
    );
    check_session(&workspace, &[(KEY, VALUE)], true);
    std::fs::write(workspace.home.join(".octocoderc"), config).unwrap();
    check_session(&workspace, &[], true);
    check_session(&workspace, &[(KEY, "  ")], false);
    check_session(&workspace, &[("DISABLE_TOOLS", "clasify")], false);
    check_session(&workspace, &[("OCTOCODE_TOOLS_PRESET", "local")], false);
}

fn check_session(workspace: &Workspace, env: &[(&str, &str)], enabled: bool) {
    let mut server = Server::start_with(workspace, env);
    let init = server.request(
        "initialize",
        json_fixture(
            r#"{
        "protocolVersion":"2025-11-25","capabilities":{},
        "clientInfo":{"name":"test","version":"1"}
    }"#,
        ),
    );
    server.send(&json_fixture(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    ));
    let listed = server.request("tools/list", json!({}));
    let names = tool_names(&listed);
    assert!(names.contains(&"localSearch"));
    assert_eq!(names.contains(&"clasify"), enabled);
    let instructions = init["result"]["instructions"].as_str().unwrap();
    let tools = listed["result"]["tools"].as_array().unwrap();
    let search = tools.iter().find(|t| t["name"] == "localSearch").unwrap();
    let guide = server.request(
        "resources/read",
        json!({"uri":"octocode://research/tool-flow"}),
    );
    let flow = guide["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(flow.contains("localSearch") && flow.contains("## Recover"));
    if names == ["localSearch"] {
        assert!(!flow.contains("## Carry"), "no handoff is available");
    } else {
        assert!(flow.contains("## Carry"));
    }
    let resources = server.request("resources/list", json!({}));
    let names_clasify = |text: &str| text.to_ascii_lowercase().contains("clasify");
    for (what, text) in [
        ("instructions", instructions),
        ("tool-flow", flow),
        ("resources/list", &resources.to_string()),
        ("tools/list", &listed.to_string()),
    ] {
        assert_eq!(names_clasify(text), enabled, "{what} {env:?}");
        assert!(!text.contains(VALUE), "{what} {env:?}");
    }
    // The instructions own the route to clasify, so no reader repeats it.
    let search = search["description"].as_str().unwrap();
    assert!(!names_clasify(search), "{env:?}: {search}");
    assert_eq!(instructions.contains("next.readUnsettled"), enabled);
    assert_eq!(flow.contains("hitsWithoutContext"), enabled);
    let output = server.request(
        "resources/read",
        json!({"uri":"octocode://contract/output/clasify"}),
    );
    assert_eq!(output.get("result").is_some(), enabled);
    // A caller can guess a hidden tool's name. Even an offline preview must
    // go through the same gate, with no live provider request in either case.
    let reply = server.request("tools/call",json!({"name":"clasify","arguments":{"queries":[{
        "operation":"evaluate","preview":true,"maxRequests":1,"content":"hello","predicates":["A greeting."]
    }]}}));
    let result = &reply["result"];
    assert_eq!(result["isError"], !enabled, "{env:?}");
    let body = result["content"][0]["text"].as_str().unwrap();
    assert!(body.contains(if enabled {
        "requestsCeiling"
    } else {
        "toolUnavailable"
    }));
    assert!(!body.contains(VALUE));
    assert!(server.finish().success());
}
