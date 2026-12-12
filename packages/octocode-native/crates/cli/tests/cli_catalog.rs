use crate::support;

use support::Workspace;

/// CLI schemas follow no MCP filter and never ask the provider: only the
/// classification key decides clasify, and its view names the key to set.
#[tokio::test]
async fn schema_availability_is_independent_of_invocation_prerequisites() {
    let server = wiremock::MockServer::start().await;
    let workspace = Workspace::new();
    for key in [false, true] {
        let availability = async |tool: &str| {
            let mut command = workspace.cli();
            if matches!(tool, "graphBuild" | "graphQuery") {
                command.arg("__graph");
            }
            command
                .args(["schema", tool, "--json"])
                .env("OCTOCODE_TYPESAFE_HOST", server.uri())
                .env("OCTOCODE_ENABLE_LOCAL", "false")
                .env("OCTOCODE_ENABLE_CLONE", "false")
                .env("OCTOCODE_STORAGE_MODE", "persistent")
                .env("TOOLS_TO_RUN", "localFetch")
                .env("DISABLE_TOOLS", "localFetch,clasify")
                .env(
                    "OCTOCODE_TYPESAFE_KEY",
                    if key { "fixture-key" } else { "" },
                );
            let output =
                tokio::task::spawn_blocking(move || command.output().expect("schema command"))
                    .await
                    .unwrap();
            assert!(output.status.success(), "{output:?}");
            let view: serde_json::Value =
                serde_json::from_slice(&output.stdout).expect("schema JSON");
            view["availability"].clone()
        };
        for tool in ["localFetch", "graphBuild", "graphQuery", "ghCloneRepo"] {
            let available = availability(tool).await;
            assert_eq!(available["enabled"], true, "{tool}: {available}");
            assert!(available.get("envVar").is_none(), "{tool}: {available}");
            assert!(
                available.get("unavailableReason").is_none(),
                "{tool}: {available}"
            );
        }
        let clasify = availability("clasify").await;
        assert_eq!(clasify["enabled"], key, "{clasify}");
        assert_eq!(
            clasify["envVar"].as_str(),
            (!key).then_some("OCTOCODE_TYPESAFE_KEY"),
            "{clasify}"
        );
    }
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "schema must not probe a configured provider"
    );
}
