use super::{GITHUB_LOGIN_COMMAND, GITHUB_TOKEN_GUIDE};
use octocode_runtime_base::response::rows::{ANONYMOUS_RATE_LIMIT_HINT, GITHUB_AUTH_RECOVERY_HINT};

/// The repository's configuration guide, which the link opens on GitHub.
const CONFIGURATION: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../../docs/CONFIGURATION.md"
));

/// GitHub's anchor for a Markdown heading: lowercase, spaces to hyphens,
/// other punctuation dropped.
fn anchor(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

#[test]
fn the_token_guide_opens_a_heading_of_the_configuration_guide() {
    let (page, fragment) = GITHUB_TOKEN_GUIDE
        .split_once('#')
        .expect("the guide links a section");
    assert_eq!(
        page,
        "https://github.com/bgauryy/octocode/blob/main/docs/CONFIGURATION.md"
    );
    let headings: Vec<String> = CONFIGURATION
        .lines()
        .filter_map(|line| line.strip_prefix('#'))
        .map(|line| anchor(line.trim_start_matches('#')))
        .collect();
    assert!(
        headings.iter().any(|heading| heading == fragment),
        "docs/CONFIGURATION.md has no heading #{fragment}: {headings:?}"
    );
}

/// The auth recovery and the anonymous rate-limit hint each name the one
/// sign-in command, word for word and no other form, and link the guide.
#[test]
fn the_authentication_hints_give_the_login_command_and_the_token_guide() {
    assert_eq!(
        GITHUB_LOGIN_COMMAND,
        "npx -y @octocodeai/octocode-mcp auth login"
    );
    assert!(
        GITHUB_AUTH_RECOVERY_HINT.starts_with(
            "Run npx -y @octocodeai/octocode-mcp auth login or set GH_TOKEN/GITHUB_TOKEN (for MCP, in the server's env);"
        ),
        "{GITHUB_AUTH_RECOVERY_HINT}"
    );
    assert!(
        ANONYMOUS_RATE_LIMIT_HINT.starts_with(
            "Wait for the rate-limit reset, or run npx -y @octocodeai/octocode-mcp auth login for a higher quota."
        ),
        "{ANONYMOUS_RATE_LIMIT_HINT}"
    );
    for hint in [GITHUB_AUTH_RECOVERY_HINT, ANONYMOUS_RATE_LIMIT_HINT] {
        assert_eq!(hint.matches("auth login").count(), 1, "{hint}");
        assert!(hint.ends_with(GITHUB_TOKEN_GUIDE), "{hint}");
    }
}
