//! Which credential a CLI's process receives: a subscription sign-in gets no API key, so a
//! key set for other tools cannot move its billing; "API key" passes that CLI's own variable.
use super::*;
use tiny_config::CliAuth;

fn request(provider: Provider, auth: CliAuth) -> Request {
    Request {
        provider,
        program: provider.executable().into(),
        root: std::env::temp_dir(),
        prompt: "hi".into(),
        session: None,
        extra_args: vec![],
        env: vec![],
        launcher: "/tinyeditor".into(),
        socket: None,
        home: std::env::temp_dir(),
        servers: vec![],
        access: tiny_config::CliAccess::Own,
        auth,
        key_ref: None,
    }
}

/// The variables and arguments a launch would set, for a fixed environment.
fn launched(provider: Provider, auth: CliAuth, env: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    let lookup = |name: &str| {
        env.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).into())
    };
    let mut command = std::process::Command::new("cli");
    config::credentials(&request(provider, auth), &mut command, lookup).unwrap();
    let set = command
        .get_envs()
        .filter_map(|(k, v)| v.map(|_| k.to_string_lossy().into_owned()))
        .collect();
    let args = command
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    (set, args)
}

#[test]
fn a_subscription_sign_in_never_receives_an_api_key() {
    let env = [
        ("ANTHROPIC_API_KEY", "a"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "o"),
        ("OPENAI_API_KEY", "b"),
        ("CODEX_API_KEY", "c"),
        ("CURSOR_API_KEY", "d"),
        ("GEMINI_API_KEY", "e"),
        ("GOOGLE_API_KEY", "f"),
    ];
    for provider in Provider::ALL {
        let (set, args) = launched(provider, CliAuth::Subscription, &env);
        assert!(
            !set.iter().any(|name| name.ends_with("_API_KEY")),
            "{provider:?}: {set:?}"
        );
        assert!(args.is_empty(), "{provider:?}: {args:?}");
    }
    let (set, _) = launched(Provider::Claude, CliAuth::Subscription, &env);
    assert_eq!(
        set,
        ["CLAUDE_CODE_OAUTH_TOKEN"],
        "the plan's own token stays"
    );
}

#[test]
fn api_key_mode_passes_each_clis_own_variable() {
    let env = [
        ("ANTHROPIC_API_KEY", "a"),
        ("OPENAI_API_KEY", "b"),
        ("CURSOR_API_KEY", "d"),
        ("GEMINI_API_KEY", "e"),
    ];
    assert_eq!(
        launched(Provider::Claude, CliAuth::ApiKey, &env).0,
        ["ANTHROPIC_API_KEY"]
    );
    // Codex reads `CODEX_API_KEY`, never `OPENAI_API_KEY`: the person's OpenAI key is handed
    // over under the name Codex reads.
    assert_eq!(
        launched(Provider::Codex, CliAuth::ApiKey, &env).0,
        ["CODEX_API_KEY"]
    );
    assert_eq!(
        launched(Provider::Cursor, CliAuth::ApiKey, &env).0,
        ["CURSOR_API_KEY"]
    );
    let (set, args) = launched(Provider::Antigravity, CliAuth::ApiKey, &env);
    assert_eq!(set, ["GEMINI_API_KEY"]);
    assert_eq!(args, ["--settings", "{\"modelProvider\":\"gemini\"}"]);
}

#[test]
fn api_key_mode_without_the_key_says_which_variable_to_set() {
    let lookup = |_: &str| None;
    let mut command = std::process::Command::new("cli");
    let error = config::credentials(
        &request(Provider::Codex, CliAuth::ApiKey),
        &mut command,
        lookup,
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("CODEX_API_KEY") && error.contains("OPENAI_API_KEY"),
        "{error}"
    );
}
