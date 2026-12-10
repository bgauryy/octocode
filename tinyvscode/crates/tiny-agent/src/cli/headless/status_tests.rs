//! Each CLI's status command, from output captured on 10 Dec 2026 (claude 2.1.332, codex-cli
//! 0.167.1, cursor-agent 2026.06.26, agy 1.5.28, opencode 2.5.1). Accounts, organizations and
//! ids are replaced; signed-out shapes come from the same CLIs under an empty home.
use super::*;

fn signed_in(account: Option<&str>, plan: Option<&str>) -> SignInState {
    SignInState::SignedIn {
        account: account.map(Into::into),
        plan: plan.map(Into::into),
    }
}

fn hint(provider: Provider) -> SignInState {
    SignInState::Unknown(format!(
        "Sign in from a terminal: `{} {}`",
        provider.executable(),
        provider.sign_in().join(" ")
    ))
}

const CLAUDE_IN: &str = r#"{
  "loggedIn": true,
  "authMethod": "claude.ai",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "projectsDirectory": "/home/person/.claude/projects",
  "configDirectory": "/home/person/.claude",
  "loginExpiresAt": "2027-01-04T22:46:53.782Z",
  "consoleProfileSignInOffered": true,
  "email": "person@example.com",
  "orgId": "00000000-0000-0000-0000-000000000000",
  "orgName": "Example Org",
  "subscriptionType": "team",
  "storedClaudeAiLogin": true,
  "planTier": "other"
}"#;

const CLAUDE_OUT: &str = r#"{
  "loggedIn": false,
  "authMethod": "none",
  "apiProvider": "firstParty",
  "analyticsDisabled": false,
  "projectsDirectory": "/home/person/.claude/projects",
  "configDirectory": "/home/person/.claude",
  "loginExpiresAt": null,
  "consoleProfileSignInOffered": true
}"#;

#[test]
fn claude_names_the_email_and_the_plan() {
    let read = sign_in_state(Provider::Claude, CLAUDE_IN, "", Some(0));
    assert_eq!(read, signed_in(Some("person@example.com"), Some("team")));
    let read = sign_in_state(Provider::Claude, CLAUDE_OUT, "", Some(1));
    assert_eq!(read, SignInState::SignedOut);
}

#[test]
fn codex_names_the_login_method_and_never_the_key() {
    let read = sign_in_state(Provider::Codex, "", "Logged in using ChatGPT\n", Some(0));
    assert_eq!(read, signed_in(None, Some("ChatGPT")));
    let masked = "Logged in using an API key - sk-proj-***ABCD\n";
    let read = sign_in_state(Provider::Codex, "", masked, Some(0));
    assert_eq!(read, signed_in(None, Some("API key")));
    let read = sign_in_state(Provider::Codex, "", "Not logged in\n", Some(1));
    assert_eq!(read, SignInState::SignedOut);
}

#[test]
fn cursor_reads_its_json_status() {
    let unnamed = r#"{
  "status": "authenticated",
  "isAuthenticated": true,
  "hasAccessToken": true,
  "hasRefreshToken": true,
  "message": "Logged in (unable to fetch user details)"
}"#;
    let read = sign_in_state(Provider::Cursor, unnamed, "", Some(0));
    assert_eq!(read, signed_in(None, None));
    // The shape its bundle builds when the user details load.
    let named = r#"{"status":"authenticated","isAuthenticated":true,"hasAccessToken":true,
        "hasRefreshToken":true,"userInfo":{"email":"person@example.com","userId":1}}"#;
    let read = sign_in_state(Provider::Cursor, named, "", Some(0));
    assert_eq!(read, signed_in(Some("person@example.com"), None));
    let out = r#"{
  "status": "unauthenticated",
  "isAuthenticated": false,
  "hasAccessToken": false,
  "hasRefreshToken": false,
  "message": "Not logged in"
}"#;
    assert_eq!(
        sign_in_state(Provider::Cursor, out, "", Some(0)),
        SignInState::SignedOut
    );
}

#[test]
fn antigravity_reads_its_line_and_exit_code() {
    let line = "Signed in as person@example.com (Google OAuth).\n";
    let read = sign_in_state(Provider::Antigravity, line, "", Some(0));
    assert_eq!(
        read,
        signed_in(Some("person@example.com"), Some("Google OAuth"))
    );
    let err = "Error: not signed in; run 'agy login' to sign in\n";
    let read = sign_in_state(Provider::Antigravity, "", err, Some(1));
    assert_eq!(read, SignInState::SignedOut);
    // A version whose `login` lacks `--status` fails on the flag.
    let read = sign_in_state(
        Provider::Antigravity,
        "",
        "flag provided but not defined: -status",
        Some(2),
    );
    assert_eq!(read, hint(Provider::Antigravity));
}

#[test]
fn opencode_lists_its_integrations() {
    let env = r#"[
  {
    "id": "google",
    "name": "Gemini API key",
    "connections": [
      {
        "type": "env",
        "name": "GEMINI_API_KEY"
      }
    ]
  }
]"#;
    let read = sign_in_state(Provider::OpenCode, env, "", Some(0));
    assert_eq!(read, signed_in(Some("Gemini API key"), Some("environment")));
    let stored = r#"[{"id":"anthropic","name":"Anthropic","connections":[{"type":"oauth"}]}]"#;
    let read = sign_in_state(Provider::OpenCode, stored, "", Some(0));
    assert_eq!(read, signed_in(Some("Anthropic"), None));
    let read = sign_in_state(Provider::OpenCode, "[]\n", "", Some(0));
    assert_eq!(read, SignInState::SignedOut);
}

/// Output no parser knows, from a CLI version without the command, is never a guess.
#[test]
fn unknown_output_points_at_the_terminal_command() {
    for provider in Provider::ALL {
        let read = sign_in_state(provider, "error: unknown command 'status'", "", Some(1));
        assert_eq!(read, hint(provider), "{provider:?}");
    }
}

/// The commands each CLI's `--help` lists (checked 10 Dec 2026).
#[test]
fn status_and_sign_out_commands() {
    let line = |p: Provider, words: &[&str]| format!("{} {}", p.executable(), words.join(" "));
    let status: Vec<_> = Provider::ALL.map(|p| line(p, p.status())).into();
    assert_eq!(
        status,
        [
            "claude auth status --json",
            "cursor-agent status --format json",
            "agy login --status",
            "codex login status",
            "opencode auth list --format json --standalone",
        ]
    );
    let out: Vec<_> = Provider::ALL.map(|p| line(p, p.sign_out())).into();
    assert_eq!(
        out,
        [
            "claude auth logout",
            "cursor-agent logout",
            "agy logout",
            "codex logout",
            "opencode auth logout",
        ]
    );
}

#[cfg(unix)]
fn script(dir: &std::path::Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("cli");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The check runs the program with the status words and parses what it printed.
#[cfg(unix)]
#[test]
fn check_runs_the_status_command() {
    let dir = tempfile::tempdir().unwrap();
    let program = script(
        dir.path(),
        r#"[ "$1 $2" = "login status" ] && echo "Logged in using ChatGPT" >&2"#,
    );
    let read = check_sign_in(Provider::Codex, &program, STATUS_TIMEOUT);
    assert_eq!(read, signed_in(None, Some("ChatGPT")));
}

/// A status command that does not answer is stopped and reported unknown.
#[cfg(unix)]
#[test]
fn check_stops_a_command_that_does_not_answer() {
    let dir = tempfile::tempdir().unwrap();
    let program = script(dir.path(), "exec sleep 30");
    let timeout = std::time::Duration::from_millis(200);
    let SignInState::Unknown(text) = check_sign_in(Provider::Codex, &program, timeout) else {
        panic!("a command that does not answer is unknown");
    };
    assert!(text.contains("did not answer"), "{text}");
    assert!(text.contains("`codex login`"), "{text}");
}
