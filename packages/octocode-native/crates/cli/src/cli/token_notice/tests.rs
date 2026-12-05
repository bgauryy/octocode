use super::{install_notice, startup_notice};
use octocode_providers::github::GITHUB_TOKEN_GUIDE;

#[test]
fn the_startup_notice_gives_both_ways_and_the_guide() {
    let notice = startup_notice().join("\n");
    assert!(notice.contains("No GitHub token found"), "{notice}");
    assert!(notice.contains("anonymously"), "{notice}");
    assert_eq!(
        startup_notice()[1],
        "  Sign in once:    npx -y @octocodeai/octocode-mcp auth login"
    );
    assert!(
        notice.contains(r#""env": {"GITHUB_TOKEN": "<your token>"}"#),
        "{notice}"
    );
    assert!(notice.contains("plain text"), "{notice}");
    assert!(notice.contains("restart your MCP client"), "{notice}");
    assert!(notice.contains(GITHUB_TOKEN_GUIDE), "{notice}");
}

/// After an install the client is known: the token line is a command that
/// writes the token in that client's own format (env, environment, TOML).
#[test]
fn the_install_notice_writes_the_token_in_the_client_s_format() {
    let notice = install_notice("codex").join("\n");
    assert_eq!(
        install_notice("codex")[1],
        "  Sign in once:    npx -y @octocodeai/octocode-mcp auth login"
    );
    assert!(
        notice.contains(
            "GITHUB_TOKEN=<your token> npx -y @octocodeai/octocode-mcp install --ide codex --pass-env --force"
        ),
        "{notice}"
    );
    assert!(notice.contains("plain text"), "{notice}");
    assert!(notice.contains("restart codex"), "{notice}");
    assert!(notice.contains(GITHUB_TOKEN_GUIDE), "{notice}");
}

#[test]
fn the_notices_name_a_token_variable_the_runtime_reads() {
    assert!(octocode_runtime_base::config::ENV_TOKEN_VARS.contains(&"GITHUB_TOKEN"));
}
