use super::*;
use crate::config::{ConfigInput, FileInput};
use crate::id::{ToolFamily, ToolSection};
use std::collections::BTreeMap;

#[test]
fn cli_catalog_ignores_mcp_settings_and_follows_only_the_classification_key() {
    for env in [
        vec![],
        vec![("OCTOCODE_ENABLE_LOCAL", "false")],
        vec![
            ("TOOLS_TO_RUN", "localFetch"),
            ("DISABLE_TOOLS", "localFetch,clasify"),
        ],
        vec![
            ("OCTOCODE_STORAGE_MODE", "persistent"),
            ("OCTOCODE_TYPESAFE_KEY", "  "),
            ("OCTOCODE_ENABLE_CLONE", "false"),
        ],
    ] {
        let tools = availability(&env, RuntimeSurface::Cli);
        for id in ToolId::ALL {
            assert_eq!(
                tools.is_available(id.as_str()),
                id != ToolId::Clasify,
                "{id}: {env:?}"
            );
        }
        let clasify = tools.get("clasify").expect("known");
        assert_eq!(clasify.reason_code(), Some("missingConfiguration"));
        assert_eq!(clasify.env_vars(), ["OCTOCODE_TYPESAFE_KEY"]);
    }
    let keyed = availability(
        &[("OCTOCODE_TYPESAFE_KEY", "k"), ("DISABLE_TOOLS", "clasify")],
        RuntimeSurface::Cli,
    );
    for id in ToolId::ALL {
        assert!(keyed.is_available(id.as_str()), "{id}");
    }
}

/// One check decides the key on both surfaces: only the MCP tool lists differ.
#[test]
fn clasify_needs_the_same_key_on_every_surface() {
    for (key, expected) in [(None, false), (Some("  "), false), (Some("k"), true)] {
        let env: Vec<_> = key
            .map(|key| ("OCTOCODE_TYPESAFE_KEY", key))
            .into_iter()
            .collect();
        for surface in [RuntimeSurface::Cli, RuntimeSurface::Mcp] {
            assert_eq!(
                availability(&env, surface).is_available("clasify"),
                expected,
                "{surface:?} {key:?}"
            );
        }
    }
}

#[test]
fn mcp_clone_opt_in_is_independent_of_the_key_with_persistent_storage() {
    for enabled in ["false", "true"] {
        let tools = availability(
            &[
                ("OCTOCODE_ENABLE_LOCAL", "true"),
                ("OCTOCODE_ENABLE_CLONE", enabled),
                ("OCTOCODE_STORAGE_MODE", "persistent"),
                ("OCTOCODE_TYPESAFE_KEY", "fixture-key"),
            ],
            RuntimeSurface::Mcp,
        );
        assert_eq!(tools.is_available("ghCloneRepo"), enabled == "true");
        if enabled == "false" {
            assert_eq!(
                tools.get("ghCloneRepo").unwrap().env_vars(),
                ["OCTOCODE_ENABLE_CLONE"]
            );
        }
    }
}

fn availability(env: &[(&str, &str)], surface: RuntimeSurface) -> ToolAvailability {
    ToolAvailability::resolve(&config_output(env, surface), surface)
}

fn config_output(env: &[(&str, &str)], surface: RuntimeSurface) -> ConfigOutput {
    let home = std::path::PathBuf::from("/synthetic/home");
    let mut vars: BTreeMap<String, String> = env
        .iter()
        .map(|(key, value)| ((*key).into(), (*value).into()))
        .collect();
    vars.insert("OCTOCODE_HOME".into(), "/synthetic/home/.octocode".into());
    let input = ConfigInput {
        env: vars,
        cwd: "/synthetic/cwd".into(),
        os_home: home.clone(),
        global_env: FileInput::Missing {
            path: home.join(".env"),
        },
        project_env: FileInput::Missing {
            path: "/synthetic/cwd/.octocode/.env".into(),
        },
        config_file: FileInput::Missing {
            path: home.join(".octocoderc"),
        },
        project_config_file: FileInput::Missing {
            path: "/synthetic/cwd/.octocode/.octocoderc".into(),
        },
        runtime_surface: surface,
    };
    crate::config::resolve_config(&input)
}

#[test]
fn each_tool_has_one_reason_with_its_variables() {
    let cli = availability(
        &[
            ("OCTOCODE_ENABLE_LOCAL", "false"),
            ("DISABLE_TOOLS", "ghSearchRepo"),
        ],
        RuntimeSurface::Mcp,
    );
    let local = cli.get("localSearch").expect("known");
    assert_eq!(local.reason_code(), Some("missingConfiguration"));
    assert_eq!(local.env_vars(), ["OCTOCODE_ENABLE_LOCAL"]);
    assert_eq!(
        local.reason_text(),
        format!("it needs local.enabled (OCTOCODE_ENABLE_LOCAL). {WHERE_TO_SET}")
    );
    let listed = cli.get("ghSearchRepo").expect("known");
    assert_eq!(listed.reason_code(), Some("toolsList"));
    assert_eq!(
        listed.reason_text(),
        "tools.disabled (DISABLE_TOOLS) lists it."
    );
    assert_eq!(listed.env_vars(), ["DISABLE_TOOLS"]);
    let clasify = cli.get("clasify").expect("known");
    assert_eq!(clasify.env_vars(), ["OCTOCODE_TYPESAFE_KEY"]);
    assert!(cli.get("noSuchTool").is_none());
    assert!(!cli.is_available("noSuchTool"));
}

#[test]
fn the_tool_list_outranks_the_surface_and_settings() {
    let mcp = availability(&[("TOOLS_TO_RUN", "localSearch")], RuntimeSurface::Mcp);
    assert_eq!(
        mcp.get("ghCloneRepo").and_then(Availability::reason_code),
        Some("toolsList")
    );
    assert_eq!(
        mcp.get("ghSearchCode")
            .map(Availability::reason_text)
            .as_deref(),
        Some("tools.enabled (TOOLS_TO_RUN) does not list it.")
    );
    let all = availability(&[], RuntimeSurface::Mcp);
    assert_eq!(
        all.get("ghCloneRepo").unwrap().env_vars(),
        ["OCTOCODE_ENABLE_LOCAL", "OCTOCODE_ENABLE_CLONE"]
    );
    assert!(!all.is_available("ghCloneRepo"));
    let cli = availability(&[], RuntimeSurface::Cli);
    assert!(cli.is_available("ghCloneRepo"));
    let persistent = availability(
        &[("OCTOCODE_STORAGE_MODE", "persistent")],
        RuntimeSurface::Cli,
    );
    assert!(persistent.is_available("ghCloneRepo"));
}

/// Clone writes under the home, so memory storage refuses it on every surface;
/// the reason names the value to set.
#[test]
fn clone_is_unavailable_under_memory_storage_on_every_surface() {
    for surface in [RuntimeSurface::Cli, RuntimeSurface::Mcp] {
        let tools = availability(
            &[
                ("OCTOCODE_STORAGE_MODE", "memory"),
                ("OCTOCODE_ENABLE_LOCAL", "true"),
                ("OCTOCODE_ENABLE_CLONE", "true"),
            ],
            surface,
        );
        let clone = tools.get("ghCloneRepo").expect("known");
        assert!(!clone.is_available(), "{surface:?}");
        assert_eq!(clone.reason_code(), Some("missingConfiguration"));
        assert_eq!(clone.env_vars(), ["OCTOCODE_STORAGE_MODE"]);
        assert_eq!(
            clone.reason_text(),
            format!("it needs storage.mode=persistent (OCTOCODE_STORAGE_MODE). {WHERE_TO_SET}")
        );
        assert!(tools.is_available("ghSearchCode"));
    }
}

#[test]
fn a_blank_classification_key_opts_out() {
    let blank = availability(&[("OCTOCODE_TYPESAFE_KEY", "  ")], RuntimeSurface::Mcp);
    assert!(!blank.is_available("clasify"));
    let set = availability(&[("OCTOCODE_TYPESAFE_KEY", "k")], RuntimeSurface::Mcp);
    assert!(set.is_available("clasify"));
}

/// A beta tool runs through its own CLI: always on the CLI surface, never on
/// MCP, whatever the gates, lists and presets say, and its refusal names no
/// setting to change.
#[test]
fn beta_tools_are_on_the_cli_and_never_on_mcp() {
    let beta: Vec<ToolId> = ToolId::ALL.into_iter().filter(|id| id.is_beta()).collect();
    assert!(!beta.is_empty());
    for env in gate_permutations() {
        for preset in [
            None,
            Some("default"),
            Some("full"),
            Some("local"),
            Some("github"),
        ] {
            let env = preset.map_or_else(|| env.clone(), |preset| with_preset(&env, preset));
            let cli = availability(&env, RuntimeSurface::Cli);
            let mcp = availability(&env, RuntimeSurface::Mcp);
            for id in &beta {
                let name = id.as_str();
                assert!(cli.is_available(name), "{name} {env:?}");
                assert!(!mcp.is_available(name), "{name} {env:?}");
                let reason = mcp.get(name).expect("known beta tool");
                assert_eq!(*reason, Availability::NotOnMcp, "{name} {env:?}");
                assert_eq!(reason.reason_code(), Some("toolsList"));
                assert!(reason.env_vars().is_empty(), "{name}");
                assert_eq!(
                    mcp_restriction(&config_output(&env, RuntimeSurface::Mcp), *id),
                    Some(Availability::NotOnMcp),
                    "{name} {env:?}"
                );
            }
        }
    }
}

/// The CLI always offers securityCheck; an MCP host offers it once the user
/// turns it on, and the refusal names what to set.
#[test]
fn the_security_check_needs_its_setting_on_mcp_only() {
    for env in [vec![], vec![("OCTOCODE_ENABLE_SECURITY", "false")]] {
        assert!(
            availability(&env, RuntimeSurface::Cli).is_available("securityCheck"),
            "{env:?}"
        );
        let off = availability(&env, RuntimeSurface::Mcp);
        assert!(!off.is_available("securityCheck"), "{env:?}");
        let reason = off.get("securityCheck").expect("known").reason_text();
        assert!(reason.contains("tools.enableSecurity"), "{reason}");
        assert_eq!(
            off.get("securityCheck").expect("known").env_vars(),
            ["OCTOCODE_ENABLE_SECURITY"]
        );
    }
    let on = availability(&[("OCTOCODE_ENABLE_SECURITY", "true")], RuntimeSurface::Mcp);
    assert!(on.is_available("securityCheck"));
}

/// With no setting an MCP host lists the external section and nothing else;
/// the CLI lists every section but the one that needs a key.
#[test]
fn an_unconfigured_mcp_host_lists_the_external_section_only() {
    let mcp = availability(&[], RuntimeSurface::Mcp);
    let cli = availability(&[], RuntimeSurface::Cli);
    for id in ToolId::ALL {
        assert_eq!(
            mcp.is_available(id.as_str()),
            id.section() == ToolSection::External,
            "{id}"
        );
        assert_eq!(
            cli.is_available(id.as_str()),
            id.section() != ToolSection::Clasify,
            "{id}"
        );
    }
    assert!(ToolId::ALL.iter().any(|id| mcp.is_available(id.as_str())));
}

/// One setting turns a whole section on: with it set, an MCP host lacks a
/// section's tool only for that tool's own extra (the clone opt-in, its own extra), never for the section.
#[test]
fn one_setting_turns_each_section_on() {
    for (section, env) in [
        (ToolSection::Local, ("OCTOCODE_ENABLE_LOCAL", "true")),
        (ToolSection::Security, ("OCTOCODE_ENABLE_SECURITY", "true")),
        (ToolSection::Clasify, ("OCTOCODE_TYPESAFE_KEY", "k")),
    ] {
        let off = availability(&[], RuntimeSurface::Mcp);
        let on = availability(&[env], RuntimeSurface::Mcp);
        let mut listed = 0;
        for id in ToolId::ALL.into_iter().filter(|id| id.section() == section) {
            assert!(!off.is_available(id.as_str()), "{id}");
            assert!(
                off.get(id.as_str())
                    .expect("known")
                    .env_vars()
                    .contains(&env.0)
                    || id.is_beta(),
                "{id} names {}",
                env.0
            );
            let still = on.get(id.as_str()).expect("known").env_vars();
            assert!(!still.contains(&env.0), "{id}: {still:?}");
            listed += usize::from(on.is_available(id.as_str()));
        }
        assert!(listed > 0, "{section:?}");
        for id in ToolId::ALL.into_iter().filter(|id| id.section() != section) {
            assert_eq!(
                on.is_available(id.as_str()),
                off.is_available(id.as_str()),
                "{id} follows its own section"
            );
        }
    }
}

/// Every tool gate (local, clone, security, key, memory storage) in all
/// 32 combinations, each with no list, an allowlist and a denylist.
fn gate_permutations() -> Vec<Vec<(&'static str, &'static str)>> {
    const GATES: [(&str, &str); 5] = [
        ("OCTOCODE_ENABLE_LOCAL", "true"),
        ("OCTOCODE_ENABLE_CLONE", "true"),
        ("OCTOCODE_ENABLE_SECURITY", "true"),
        ("OCTOCODE_TYPESAFE_KEY", "fixture-key"),
        ("OCTOCODE_STORAGE_MODE", "memory"),
    ];
    const LISTS: [&[(&str, &str)]; 3] = [
        &[],
        &[("TOOLS_TO_RUN", "localFetch")],
        &[("DISABLE_TOOLS", "ghSearchCode,localSearch,clasify")],
    ];
    let mut permutations = Vec::new();
    for bits in 0..1_u32 << GATES.len() {
        for list in LISTS {
            let mut env: Vec<_> = GATES
                .iter()
                .enumerate()
                .filter(|(index, _)| bits & (1 << index) != 0)
                .map(|(_, gate)| *gate)
                .collect();
            env.extend_from_slice(list);
            permutations.push(env);
        }
    }
    permutations
}

fn with_preset<'a>(env: &[(&'a str, &'a str)], preset: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut env = env.to_vec();
    env.push(("OCTOCODE_TOOLS_PRESET", preset));
    env
}

/// Each preset lists exactly its set on MCP under every gate and list
/// permutation; only the two run requirements (the key for clasify,
/// persistent storage for the clone) still apply.
#[test]
fn each_preset_lists_its_set_under_every_permutation() {
    let permutations = gate_permutations();
    assert_eq!(permutations.len(), 32 * 3);
    for env in &permutations {
        let has = |name: &str| env.iter().any(|(key, _)| *key == name);
        let runnable = |id: ToolId| match id {
            ToolId::Clasify => has("OCTOCODE_TYPESAFE_KEY"),
            ToolId::GhCloneRepo => !has("OCTOCODE_STORAGE_MODE"),
            _ => true,
        };
        // The selectors the declaration states, over the tool contract.
        type Selector = fn(ToolId) -> bool;
        let selectors: [(&str, Selector); 5] = [
            ("full", |_| true),
            ("local", |id| id.family() == ToolFamily::Local),
            ("githubcode", |id| {
                matches!(
                    id,
                    ToolId::GhSearchCode | ToolId::GhStructure | ToolId::GhGetFileContent
                )
            }),
            ("githubhistory", |id| {
                matches!(
                    id,
                    ToolId::GhSearchHistory | ToolId::GhGetHistoryItem | ToolId::GhGetFileContent
                )
            }),
            ("github", |id| {
                id.section() == ToolSection::External && id.family() == ToolFamily::GitHub
            }),
        ];
        for (preset, selects) in selectors {
            let tools = availability(&with_preset(env, preset), RuntimeSurface::Mcp);
            for id in ToolId::ALL {
                // A beta tool joins no preset, `full` included.
                let listed = !id.is_beta() && selects(id);
                assert_eq!(
                    tools.is_available(id.as_str()),
                    listed && runnable(id),
                    "{preset} {id}: {env:?}"
                );
                let reason = tools.get(id.as_str()).expect("known");
                if id.is_beta() {
                    assert_eq!(*reason, Availability::NotOnMcp, "{preset} {id}");
                } else if !listed {
                    assert_eq!(reason.reason_code(), Some("toolsList"), "{preset} {id}");
                    assert_eq!(
                        reason.env_vars(),
                        ["OCTOCODE_TOOLS_PRESET"],
                        "{preset} {id}"
                    );
                    assert!(
                        reason.reason_text().contains("tools.preset"),
                        "{preset} {id}"
                    );
                }
            }
        }
    }
}

/// `default` is the absence of a preset: every permutation resolves as it
/// does with no preset, and the CLI ignores every preset.
#[test]
fn the_default_preset_changes_nothing_and_the_cli_ignores_presets() {
    for env in gate_permutations() {
        let unset = availability(&env, RuntimeSurface::Mcp);
        let default = availability(&with_preset(&env, "default"), RuntimeSurface::Mcp);
        let cli = availability(&env, RuntimeSurface::Cli);
        let cli_presets = [
            "default",
            "full",
            "local",
            "github",
            "githubcode",
            "githubhistory",
        ]
        .map(|preset| {
            (
                preset,
                availability(&with_preset(&env, preset), RuntimeSurface::Cli),
            )
        });
        for id in ToolId::ALL {
            assert_eq!(
                default.get(id.as_str()),
                unset.get(id.as_str()),
                "{id}: {env:?}"
            );
            for (preset, tools) in &cli_presets {
                assert_eq!(
                    tools.get(id.as_str()),
                    cli.get(id.as_str()),
                    "{preset} {id}: {env:?}"
                );
            }
        }
    }
}

/// A clone is read by the local tools only, so MCP never lists it without them.
#[test]
fn mcp_lists_the_clone_only_with_the_local_tools() {
    let alone = availability(&[("OCTOCODE_ENABLE_CLONE", "true")], RuntimeSurface::Mcp);
    let clone = alone.get("ghCloneRepo").expect("known");
    assert!(!clone.is_available());
    assert_eq!(clone.env_vars(), ["OCTOCODE_ENABLE_LOCAL"]);
    let both = availability(
        &[
            ("OCTOCODE_ENABLE_CLONE", "true"),
            ("OCTOCODE_ENABLE_LOCAL", "true"),
        ],
        RuntimeSurface::Mcp,
    );
    assert!(both.is_available("ghCloneRepo"));
    assert!(both.is_available("localSearch"));
}
