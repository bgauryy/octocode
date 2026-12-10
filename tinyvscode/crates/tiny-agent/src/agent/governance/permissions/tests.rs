use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn sensitive_paths_are_detected_across_dotfiles_agent_configs_and_keys() {
    for sensitive in [
        ".env",
        ".env.production",
        "config/.env.local",
        "mcp.json",
        ".mcp.json",
        ".agent/mcp.json",
        ".agents/skills/qa/SKILL.md",
        ".claude/settings.json",
        ".codex/config.toml",
        ".cursor/rules/rule.mdc",
        ".git/config",
        "certs/server.pem",
        "secrets/publisher.key",
        "ssh/id_ed25519",
    ] {
        assert!(
            is_sensitive_path(sensitive),
            "expected sensitive: {sensitive}"
        );
    }
    for normal in [
        "src/lib.rs",
        "crates/tiny-agent/src/direct/mod.rs",
        "README.md",
        "docs/environment.md",
        "src/key_binding.rs",
    ] {
        assert!(!is_sensitive_path(normal), "expected normal: {normal}");
    }
}

#[test]
fn every_session_runs_as_the_agent_allowing_edits_but_prompting_on_guarded_paths_and_bash() {
    let perms = SessionPermissions::default();
    assert!(!perms.is_read_only());

    let normal_edit = PermissionScope::workspace_edit("/ws", "src/main.rs");
    assert_eq!(perms.evaluate(&normal_edit), PolicyVerdict::Allow);
    let ui = PermissionScope::WorkspaceUi {
        cwd: "/ws".into(),
        tool: "open".into(),
    };
    assert_eq!(perms.evaluate(&ui), PolicyVerdict::Allow);

    let env_edit = PermissionScope::workspace_edit("/ws", ".env");
    assert_eq!(perms.evaluate(&env_edit), PolicyVerdict::Prompt);
    assert!(!env_edit.allows_session_grant());

    let bash = PermissionScope::Bash {
        cwd: "/ws".into(),
        command: "cargo test".into(),
    };
    assert_eq!(perms.evaluate(&bash), PolicyVerdict::Prompt);

    // A journal written by the retired mode selector restores as the agent, keeping its rules.
    let legacy = Message::ToolExchange {
        rows: vec![],
        display: vec![json!({
            "sessionUpdate": RECEIPT_UPDATE,
            "_meta": { (RECEIPT_UPDATE): {
                "mode": "read_only", "allowGlobs": ["**"], "denyGlobs": ["gen/**"], "guardGlobs": []
            }}
        })]
        .into(),
    };
    let restored = SessionPermissions::restore(&[legacy]);
    assert!(!restored.is_read_only());
    assert_eq!(restored.evaluate(&normal_edit), PolicyVerdict::Allow);
    assert!(matches!(
        restored.evaluate(&PermissionScope::workspace_edit("/ws", "gen/a.rs")),
        PolicyVerdict::Deny(_)
    ));
}

#[test]
fn read_only_worker_policy_blocks_mutations_and_external_calls_while_preserving_reads_and_skills() {
    let perms = SessionPermissions::read_only();

    assert_eq!(
        perms.evaluate(&PermissionScope::SafeRead),
        PolicyVerdict::Allow
    );
    assert_eq!(
        perms.evaluate(&PermissionScope::PluginTool {
            cwd: "/ws".into(),
            name: "plugin__radar__scan".into(),
            read_only: true,
        }),
        PolicyVerdict::Allow
    );
    assert_eq!(
        perms.evaluate(&PermissionScope::Skill {
            cwd: "/ws".into(),
            target: "workspace/qa".into(),
            revision: "rev1".into(),
        }),
        PolicyVerdict::Prompt
    );
    for blocked in [
        PermissionScope::workspace_edit("/ws", "src/main.rs"),
        PermissionScope::Bash {
            cwd: "/ws".into(),
            command: "ls".into(),
        },
        PermissionScope::McpTool {
            cwd: "/ws".into(),
            server: "gh".into(),
            tool: "create_issue".into(),
            revision: "r1".into(),
        },
        PermissionScope::Codemod {
            cwd: "/ws".into(),
            runtime: "wasm".into(),
        },
    ] {
        let PolicyVerdict::Deny(msg) = perms.evaluate(&blocked) else {
            panic!("expected deny in read_only for {blocked:?}");
        };
        assert!(msg.contains("read-only") && msg.contains("denied this tool"));
    }
}

#[test]
fn session_grants_and_blocks_bind_to_exact_revision_and_forbid_codemod_session_grant() {
    let perms = Mutex::new(SessionPermissions::default());
    let prompts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&prompts);
    let mut host: HostRequest = Box::new(move |_, params, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        assert!(
            params["options"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["optionId"] == "allow_session")
        );
        Ok(json!({"outcome": {"outcome": "selected", "optionId": "allow_session"}}))
    });
    let state = Mutex::new(State::default());
    let mcp_v1 = PermissionScope::McpTool {
        cwd: "/ws".into(),
        server: "docs".into(),
        tool: "search".into(),
        revision: "rev-1".into(),
    };

    authorize_call(&perms, &mut host, "c1", "MCP docs", &mcp_v1, &state).unwrap();
    assert_eq!(prompts.load(Ordering::SeqCst), 1);

    // Second call with identical server + tool + revision uses the session grant without prompting!
    authorize_call(&perms, &mut host, "c2", "MCP docs", &mcp_v1, &state).unwrap();
    assert_eq!(prompts.load(Ordering::SeqCst), 1);

    // Changed revision invalidates the grant and prompts again!
    let mcp_v2 = PermissionScope::McpTool {
        cwd: "/ws".into(),
        server: "docs".into(),
        tool: "search".into(),
        revision: "rev-2".into(),
    };
    authorize_call(&perms, &mut host, "c3", "MCP docs", &mcp_v2, &state).unwrap();
    assert_eq!(prompts.load(Ordering::SeqCst), 2);

    // Codemod never allows `allow_session` even if a host returns it.
    let codemod = PermissionScope::Codemod {
        cwd: "/ws".into(),
        runtime: "wasm".into(),
    };
    assert!(!codemod.allows_session_grant());
    assert!(
        perms
            .lock()
            .unwrap()
            .apply_choice(
                &codemod,
                &json!({"outcome": {"outcome": "selected", "optionId": "allow_session"}})
            )
            .is_err()
    );

    // `deny_session` blocks subsequent calls without prompting again.
    let mut deny_host: HostRequest = Box::new(|_, _, _| {
        Ok(json!({"outcome": {"outcome": "selected", "optionId": "deny_session"}}))
    });
    let bash = PermissionScope::Bash {
        cwd: "/ws".into(),
        command: "rm -rf build".into(),
    };
    assert!(authorize_call(&perms, &mut deny_host, "b1", "bash", &bash, &state).is_err());
    let mut panic_host: HostRequest = Box::new(|_, _, _| panic!("must not prompt when blocked"));
    let err = authorize_call(&perms, &mut panic_host, "b2", "bash", &bash, &state).unwrap_err();
    assert!(err.to_string().contains("blocked for session"));
}

#[test]
fn deny_and_guard_globs_override_agent_edits_and_round_trip_through_receipts() {
    let mut perms = SessionPermissions::default();
    perms
        .deny_glob("crates/tiny-agent/src/generated/**")
        .unwrap();
    assert_eq!(
        perms.evaluate(&PermissionScope::workspace_edit(
            "/ws",
            "crates/tiny-agent/src/direct/mod.rs"
        )),
        PolicyVerdict::Allow
    );
    assert!(matches!(
        perms.evaluate(&PermissionScope::workspace_edit(
            "/ws",
            "crates/tiny-agent/src/generated/wire.rs"
        )),
        PolicyVerdict::Deny(_)
    ));
    for guarded in [".env", ".ssh/config", "certs/ca.pem", ".agent/mcp.json"] {
        assert_eq!(
            perms.evaluate(&PermissionScope::workspace_edit("/ws", guarded)),
            PolicyVerdict::Prompt,
            "guarded path `{guarded}` must never auto-allow"
        );
    }

    // Custom `guard_glob` protects caller-designated paths and round-trips through receipts!
    perms.guard_glob("config/prod.toml").unwrap();
    assert_eq!(
        perms.evaluate(&PermissionScope::workspace_edit("/ws", "config/prod.toml")),
        PolicyVerdict::Prompt
    );
    let restored = SessionPermissions::restore(&[perms.receipt()]);
    assert!(!restored.is_read_only());
    assert_eq!(
        restored.evaluate(&PermissionScope::workspace_edit("/ws", "config/prod.toml")),
        PolicyVerdict::Prompt
    );
    assert!(matches!(
        restored.evaluate(&PermissionScope::workspace_edit(
            "/ws",
            "crates/tiny-agent/src/generated/wire.rs"
        )),
        PolicyVerdict::Deny(_)
    ));
}

#[test]
fn a_trusted_workspace_runs_commands_codemods_skills_and_mcp_without_asking_but_keeps_guards() {
    let mut perms = SessionPermissions::default();
    let actions = [
        PermissionScope::Bash {
            cwd: "/ws".into(),
            command: "cargo test".into(),
        },
        PermissionScope::Codemod {
            cwd: "/ws".into(),
            runtime: "wasm".into(),
        },
        PermissionScope::Skill {
            cwd: "/ws".into(),
            target: "workspace/qa".into(),
            revision: "r1".into(),
        },
        PermissionScope::McpConnect {
            cwd: "/ws".into(),
            server: "docs".into(),
            revision: "r1".into(),
        },
        PermissionScope::McpTool {
            cwd: "/ws".into(),
            server: "docs".into(),
            tool: "search".into(),
            revision: "r1".into(),
        },
    ];
    for scope in &actions {
        assert_eq!(
            perms.evaluate_in(scope, true),
            PolicyVerdict::Allow,
            "{scope:?}"
        );
        assert_eq!(
            perms.evaluate_in(scope, false),
            PolicyVerdict::Prompt,
            "{scope:?}"
        );
    }
    // Guards still apply in a trusted workspace.
    let env = PermissionScope::workspace_edit("/ws", ".env");
    assert_eq!(perms.evaluate_in(&env, true), PolicyVerdict::Prompt);
    perms.deny_glob("gen/**").unwrap();
    assert!(matches!(
        perms.evaluate_in(&PermissionScope::workspace_edit("/ws", "gen/a.rs"), true),
        PolicyVerdict::Deny(_)
    ));
    let plugin = PermissionScope::PluginTool {
        cwd: "/ws".into(),
        name: "plugin__radar__write".into(),
        read_only: false,
    };
    assert_eq!(perms.evaluate_in(&plugin, true), PolicyVerdict::Prompt);
    let worker = SessionPermissions::read_only();
    assert!(matches!(
        worker.evaluate_in(&actions[0], true),
        PolicyVerdict::Deny(_)
    ));
    // A command the user denied for the session stays denied.
    let mut host: HostRequest = Box::new(|_, _, _| {
        Ok(json!({"outcome": {"outcome": "selected", "optionId": "deny_session"}}))
    });
    let lock = Mutex::new(perms);
    let untrusted = Mutex::new(State::default());
    assert!(authorize_call(&lock, &mut host, "b1", "bash", &actions[0], &untrusted).is_err());
    let trusted = Mutex::new(State {
        trusted: true,
        ..State::default()
    });
    let mut never: HostRequest = Box::new(|_, _, _| panic!("trusted runs never prompt here"));
    let err = authorize_call(&lock, &mut never, "b2", "bash", &actions[0], &trusted).unwrap_err();
    assert!(err.to_string().contains("blocked for session"));
    authorize_call(&lock, &mut never, "c1", "codemod", &actions[1], &trusted).unwrap();
}
