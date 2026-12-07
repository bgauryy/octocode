//! A fresh `tinyeditor --mcp` proxy, with no window, lists exactly the plugin tools of what the
//! CLI left installed; discovery finishes an update a crash interrupted.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::json;
use tiny_agent::plugin_tools::AGENT_TOOLS_INDEX_REL;
use tiny_agent::proxy::Proxy;

use super::super::cli::run_plugin_cli;
use super::super::triggers::discover_plugins;

const RADAR_TOOL: &str = "plugin__radar__scan_markers";

fn radar_example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-radar")
}

fn cli(home: &Path, args: &[&str]) {
    run_plugin_cli(home, args.iter().map(OsString::from)).unwrap();
}

/// The tool names a new proxy (no window anywhere) lists for `home`.
fn fresh_proxy_tools(home: &Path, cwd: &Path) -> Vec<String> {
    let mut proxy = Proxy::new(home, cwd, None);
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    proxy.answer(&list.to_string()).unwrap()["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

fn index_text(home: &Path) -> String {
    std::fs::read_to_string(home.join(AGENT_TOOLS_INDEX_REL)).unwrap_or_default()
}

#[test]
fn cli_install_and_uninstall_keep_the_mcp_tool_index_current() {
    let home = tempfile::TempDir::new().unwrap();
    let cwd = tempfile::TempDir::new().unwrap();
    let (home, cwd) = (home.path(), cwd.path());
    assert!(!fresh_proxy_tools(home, cwd).contains(&RADAR_TOOL.to_owned()));

    let radar = radar_example();
    cli(home, &["install", "--yes", radar.to_str().unwrap()]);
    assert!(
        index_text(home).contains("scan_markers"),
        "{}",
        index_text(home)
    );
    assert!(fresh_proxy_tools(home, cwd).contains(&RADAR_TOOL.to_owned()));

    cli(home, &["uninstall", "radar"]);
    assert!(
        !index_text(home).contains("scan_markers"),
        "{}",
        index_text(home)
    );
    assert!(!fresh_proxy_tools(home, cwd).contains(&RADAR_TOOL.to_owned()));

    // Installed without `--yes`, the plugin waits for approval: no tool until it is approved.
    cli(home, &["install", radar.to_str().unwrap()]);
    assert!(!fresh_proxy_tools(home, cwd).contains(&RADAR_TOOL.to_owned()));
}

#[test]
fn discovery_restores_a_plugin_whose_update_was_interrupted() {
    let home = tempfile::TempDir::new().unwrap();
    let home = home.path();
    cli(
        home,
        &["install", "--yes", radar_example().to_str().unwrap()],
    );
    let plugins = home.join("plugins");
    // A crash right after the installed version was set aside for its replacement.
    std::fs::rename(plugins.join("radar"), plugins.join(".radar.old")).unwrap();
    std::fs::create_dir_all(plugins.join(".radar.new")).unwrap();

    let (found, errors) = discover_plugins(&plugins, &[], None);
    assert_eq!(errors, Vec::new());
    assert_eq!(
        found
            .iter()
            .map(|p| p.manifest.id.as_str())
            .collect::<Vec<_>>(),
        ["radar"]
    );
    assert!(!plugins.join(".radar.old").exists() && !plugins.join(".radar.new").exists());
}
