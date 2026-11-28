//! The entry rule over real stdio: run with no arguments and stdin a pipe,
//! as an MCP client starts it, the binary is the MCP server, the same server
//! `mcp` starts by hand.
use super::server::{Server, tool_names};
use crate::support::Workspace;
use octocode_test_support::json_fixture;
use serde_json::json;

#[test]
fn bare_on_a_pipe_serves_mcp_as_the_explicit_command_does() {
    let workspace = Workspace::new();
    for (form, mut server) in [
        ("bare", Server::start_bare(&workspace)),
        ("mcp", Server::start(&workspace)),
    ] {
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
        assert_eq!(
            init["result"]["serverInfo"]["name"], "octocode-mcp",
            "{form}: {init}"
        );
        server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        let list = server.request("tools/list", json!({}));
        assert!(tool_names(&list).contains(&"localSearch"), "{form}: {list}");
        assert!(server.finish().success(), "{form}");
    }
}
