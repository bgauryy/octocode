//! The MCP server and `--version` name the same build: the package version
//! with the tool contract's fingerprint as build metadata.
use super::server::Server;
use crate::support::Workspace;
use octocode_test_support::json_fixture;

#[test]
fn the_server_version_and_the_cli_version_carry_the_contract_fingerprint() {
    let fingerprint = octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT;
    let metadata = format!("+{}", &fingerprint[..8]);
    let workspace = Workspace::new();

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
    let served = init["result"]["serverInfo"]["version"]
        .as_str()
        .expect("serverInfo.version")
        .to_owned();
    assert!(served.ends_with(&metadata), "{served}");
    assert!(server.finish().success());

    let output = workspace
        .cli()
        .arg("--version")
        .output()
        .expect("--version");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("octocode-mcp {served}")
    );
}

/// `--version --json` names the build's profile beside its version: a debug
/// build (`build:dev`) runs unoptimized code, so a benchmark marks its timing
/// as not comparable to a release build's. The text `--version` stays the
/// line every launcher and build script reads.
#[test]
fn the_json_version_names_the_build_profile() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .args(["--version", "--json"])
        .output()
        .expect("--version --json");
    assert!(output.status.success());
    let version: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("--version --json prints JSON");
    let text = workspace
        .cli()
        .arg("--version")
        .output()
        .expect("--version");
    assert_eq!(
        format!(
            "octocode-mcp {}",
            version["version"].as_str().unwrap_or_default()
        ),
        String::from_utf8_lossy(&text.stdout).trim()
    );
    // The binary under test is built with this test's profile.
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    assert_eq!(version["profile"], profile, "{version}");
}
