use std::collections::BTreeMap;
use std::time::SystemTime;

use super::{AgentProtocol, Config, ConfigFile, McpConfig, McpServerSpec, MenuBarMode};

#[test]
fn parses_every_key_and_reports_unknown_ones() {
    let text = r#"
        theme = "Dracula"
        font_size = 15.5
        shell = "/bin/zsh"
        scrollback = 500
        refresh_min_secs = 5
        autosave_ms = 250
        colour = "blue"

        [tasks]
        test = "cargo test"

        [lsp]
        rs = "rust-analyzer"

        [agent]
        mcp = false
        command = "claude"
        protocol = "acp"
    "#;
    let (config, unknown) = Config::parse(text).unwrap();
    assert_eq!(config.theme.as_deref(), Some("Dracula"));
    assert!((config.font_size - 15.5).abs() < f32::EPSILON);
    assert_eq!(config.shell.as_deref(), Some("/bin/zsh"));
    assert_eq!(config.scrollback, 500);
    assert_eq!(config.refresh_min_secs, 5);
    assert_eq!(config.autosave_ms, 250);
    assert_eq!(config.tasks["test"], "cargo test");
    assert_eq!(config.lsp["rs"], "rust-analyzer");
    assert!(!config.agent.mcp);
    assert_eq!(config.agent.command.as_deref(), Some("claude"));
    assert_eq!(config.agent.protocol, AgentProtocol::Acp);
    assert_eq!(unknown, ["colour"]);
}

#[test]
fn empty_file_is_the_defaults_and_sizes_are_clamped() {
    assert_eq!(Config::parse("").unwrap().0, Config::default());
    let (config, _) = Config::parse("font_size = 500\nrefresh_min_secs = 0").unwrap();
    assert!((config.font_size - *Config::FONT_SIZES.end()).abs() < f32::EPSILON);
    assert_eq!(config.refresh_min_secs, 1);
}

#[test]
fn the_agent_runs_in_a_terminal_unless_told_otherwise() {
    let (config, _) = Config::parse("[agent]\ncommand = \"codex\"").unwrap();
    assert_eq!(config.agent.protocol, AgentProtocol::Terminal);
    assert!(config.agent.mcp);
    assert_eq!(Config::default().agent.command, None);
    assert!(Config::default().agent.mcp);
    let (config, _) = Config::parse("[agent]\nmcp = false").unwrap();
    assert!(!config.agent.mcp);
    let err = Config::parse("[agent]\nprotocol = \"telepathy\"")
        .unwrap_err()
        .to_string();
    assert!(err.contains("protocol"), "{err}");
}

#[test]
fn a_broken_file_says_where() {
    let err = Config::parse("font_size = ").unwrap_err().to_string();
    assert!(err.contains("line 1"), "{err}");
    let err = Config::parse("font_size = \"big\"")
        .unwrap_err()
        .to_string();
    assert!(err.contains("font_size"), "{err}");
}

#[test]
fn file_is_read_once_per_change() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut file = ConfigFile::new(dir.path());
    assert_eq!(
        file.poll().unwrap().unwrap().0.theme,
        Config::default().theme
    );
    assert!(file.poll().is_none());

    std::fs::write(file.path(), "font_size = 16").unwrap();
    assert!((file.poll().unwrap().unwrap().0.font_size - 16.0).abs() < f32::EPSILON);
    assert!(file.poll().is_none());

    std::fs::write(file.path(), "font_size = [").unwrap();
    let later = SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(file.path())
        .unwrap()
        .set_modified(later)
        .unwrap();
    let err = format!("{:#}", file.poll().unwrap().unwrap_err());
    assert!(err.contains("config.toml was not loaded"), "{err}");
}

#[test]
fn parses_plugins_and_keys_tables() {
    let text = r#"
        [plugins]
        registry_url = "https://example.com/index.toml"
        trusted_keys = ["abc="]

        [plugins.gh-issues]
        api_base = "https://api.github.com"
        per_page = 30

        [keys]
        "gh-issues.sync" = "Mod+Alt+I"
    "#;
    let (config, unknown) = Config::parse(text).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert_eq!(
        config.plugins.registry_url.as_deref(),
        Some("https://example.com/index.toml")
    );
    assert_eq!(config.plugins.trusted_keys, ["abc="]);
    assert_eq!(
        config.plugins.plugin_setting("gh-issues", "api_base"),
        Some(serde_json::json!("https://api.github.com"))
    );
    assert_eq!(
        config.plugins.plugin_setting("gh-issues", "per_page"),
        Some(serde_json::json!(30))
    );
    assert_eq!(config.keys["gh-issues.sync"], "Mod+Alt+I");
}

#[test]
fn parses_menu_welcome_and_workspace_pool_settings() {
    let text = r#"
        menu_bar = "compact"
        startup_welcome = false
        inlay_hints = false
        workspace_warm_lsp = 99
        workspace_lsp_idle_secs = 5
    "#;
    let (config, unknown) = Config::parse(text).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert_eq!(config.menu_bar, MenuBarMode::Compact);
    assert!(!config.startup_welcome);
    assert!(!config.inlay_hints);
    assert_eq!(config.workspace_warm_lsp, Config::MAX_WARM_LSP_SLOTS);
    assert_eq!(config.workspace_lsp_idle_secs, 30);
}

#[test]
fn v7_parses_mcp_servers_github_and_sentry() {
    let text = r#"
        [mcp.servers.github]
        command = "npx"
        args = ["-y", "@modelcontextprotocol/server-github"]
        env = { GITHUB_PERSONAL_ACCESS_TOKEN = "ghp_test", LOG_LEVEL = "info" }

        [mcp.servers.sentry]
        command = "uvx"
        args = ["mcp-server-sentry", "--auth-token", "tok"]
        [mcp.servers.sentry.env]
        SENTRY_ORG = "acme"
    "#;
    let (config, unknown) = Config::parse(text).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert_eq!(config.mcp.servers.len(), 2);

    let github = &config.mcp.servers["github"];
    assert_eq!(github.command, "npx");
    assert_eq!(github.args, ["-y", "@modelcontextprotocol/server-github"]);
    assert_eq!(
        github.env,
        BTreeMap::from([
            (
                "GITHUB_PERSONAL_ACCESS_TOKEN".to_owned(),
                "ghp_test".to_owned()
            ),
            ("LOG_LEVEL".to_owned(), "info".to_owned()),
        ])
    );

    let sentry = &config.mcp.servers["sentry"];
    assert_eq!(sentry.command, "uvx");
    assert_eq!(sentry.args, ["mcp-server-sentry", "--auth-token", "tok"]);
    assert_eq!(
        sentry.env,
        BTreeMap::from([("SENTRY_ORG".to_owned(), "acme".to_owned())])
    );
}

#[test]
fn v7_rejects_reserved_tinyeditor_mcp_server() {
    let text = r#"
        [mcp.servers.tinyeditor]
        command = "tinyeditor"
        args = ["--mcp"]
    "#;
    let err = Config::parse(text).unwrap_err().to_string();
    assert_eq!(
        err,
        "`[mcp.servers.tinyeditor]` is reserved for the built-in workspace MCP server"
    );

    let mut direct = McpConfig::default();
    direct.servers.insert(
        "tinyeditor".to_owned(),
        McpServerSpec {
            command: "echo".to_owned(),
            ..McpServerSpec::default()
        },
    );
    assert!(direct.validate().is_err());
}

#[test]
fn v7_rejects_mcp_server_with_empty_command() {
    let empty_text = r#"
        [mcp.servers.github]
        command = "   "
        args = ["-y"]
    "#;
    let err = Config::parse(empty_text).unwrap_err().to_string();
    assert!(err.contains("github"), "{err}");

    let missing_text = r#"
        [mcp.servers.sentry]
        args = ["--help"]
    "#;
    let err = Config::parse(missing_text).unwrap_err().to_string();
    assert!(err.contains("sentry"), "{err}");
}

#[cfg(unix)]
#[test]
fn ensure_home_and_store_enforce_private_directory_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("dot-tinyeditor");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();

    super::ensure_home(&home).unwrap();
    let mode = std::fs::metadata(&home).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o700,
        "home directory must be locked down to 0700, got {mode:o}"
    );
}

/// The CLI side runs with full access unless `[cli_chat]` says otherwise, and keeps each
/// CLI's extra arguments in order.
#[test]
fn cli_chat_defaults_to_full_access_and_reads_its_table() {
    let (config, unknown) = Config::parse("").unwrap();
    assert!(unknown.is_empty());
    assert_eq!(config.cli_chat.access, crate::CliAccess::Full);
    assert!(config.cli_chat.mcp_servers);
    let text = "[cli_chat]\naccess = \"edit\"\nmcp_servers = false\n\n[cli_chat.args]\nclaude = [\"--model\", \"opus\"]\n";
    let (config, unknown) = Config::parse(text).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert_eq!(config.cli_chat.access, crate::CliAccess::Edit);
    assert!(!config.cli_chat.mcp_servers);
    assert_eq!(config.cli_chat.args["claude"], ["--model", "opus"]);
}
