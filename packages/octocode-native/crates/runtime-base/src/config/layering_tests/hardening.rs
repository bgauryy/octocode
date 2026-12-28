use super::*;

mod workspace_narrowing;

#[test]
fn clone_exposure_requires_trusted_opt_in_and_workspace_can_only_narrow_it() {
    for layers in [
        Layers {
            project_env: Some("OCTOCODE_ENABLE_CLONE=true"),
            ..NONE
        },
        Layers {
            project_rc: Some(r#"{"tools":{"enableClone":true}}"#),
            ..NONE
        },
    ] {
        let out = resolve(layers);
        assert_eq!(
            value_of(&out, "tools.enableClone"),
            serde_json::json!(false)
        );
        assert!(
            out.dotenv
                .skipped_protected
                .iter()
                .any(|key| key == "OCTOCODE_ENABLE_CLONE")
                || out
                    .diagnostics
                    .iter()
                    .any(|d| d.field_path.as_deref() == Some("tools.enableClone")
                        || d.message.contains("OCTOCODE_ENABLE_CLONE"))
        );
    }
    for layers in [
        Layers {
            env: &[("OCTOCODE_ENABLE_CLONE", "true")],
            ..NONE
        },
        Layers {
            global_env: Some("OCTOCODE_ENABLE_CLONE=true"),
            ..NONE
        },
        Layers {
            global_rc: Some(r#"{"tools":{"enableClone":true}}"#),
            ..NONE
        },
    ] {
        assert_eq!(
            value_of(&resolve(layers), "tools.enableClone"),
            serde_json::json!(true)
        );
    }
    for layers in [
        Layers {
            global_env: Some("OCTOCODE_ENABLE_CLONE=true"),
            project_env: Some("OCTOCODE_ENABLE_CLONE=false"),
            ..NONE
        },
        Layers {
            global_rc: Some(r#"{"tools":{"enableClone":true}}"#),
            project_rc: Some(r#"{"tools":{"enableClone":false}}"#),
            ..NONE
        },
    ] {
        assert_eq!(
            value_of(&resolve(layers), "tools.enableClone"),
            serde_json::json!(false)
        );
    }
}

/// The preset turns on what only the home may turn on, so a workspace layer
/// cannot choose one: every home layer can.
#[test]
fn only_home_layers_choose_the_tool_preset() {
    for layers in [
        Layers {
            project_env: Some("OCTOCODE_TOOLS_PRESET=full"),
            ..NONE
        },
        Layers {
            project_rc: Some(r#"{"tools":{"preset":"full"}}"#),
            ..NONE
        },
    ] {
        assert_eq!(
            value_of(&resolve(layers), "tools.preset"),
            serde_json::json!("default")
        );
    }
    for layers in [
        Layers {
            env: &[("OCTOCODE_TOOLS_PRESET", "GitHub")],
            ..NONE
        },
        Layers {
            global_env: Some("OCTOCODE_TOOLS_PRESET=github"),
            ..NONE
        },
        Layers {
            global_rc: Some(r#"{"tools":{"preset":"github"}}"#),
            ..NONE
        },
    ] {
        assert_eq!(
            value_of(&resolve(layers), "tools.preset"),
            serde_json::json!("github")
        );
    }
}

/// A preset other than `default` warns once per tool setting it overrides
/// that some layer sets, naming the setting; `default` and unset settings
/// warn about nothing.
#[test]
fn a_preset_warns_for_each_tool_setting_it_overrides() {
    let overridden = [
        ("TOOLS_TO_RUN", "localFetch", "tools.enabled"),
        ("DISABLE_TOOLS", "ghSearchCode", "tools.disabled"),
        ("OCTOCODE_ENABLE_LOCAL", "true", "local.enabled"),
        ("OCTOCODE_ENABLE_CLONE", "true", "tools.enableClone"),
        ("OCTOCODE_ENABLE_SECURITY", "false", "tools.enableSecurity"),
    ];
    let settings: Vec<_> = overridden
        .iter()
        .map(|(env, value, _)| (*env, *value))
        .collect();
    let warned = |preset: &str, env: &[(&str, &str)]| -> Vec<String> {
        let mut env = env.to_vec();
        env.push(("OCTOCODE_TOOLS_PRESET", preset));
        resolve(Layers { env: &env, ..NONE })
            .diagnostics
            .into_iter()
            .filter(|d| d.code == PRESET_OVERRIDE_CODE)
            .filter_map(|d| d.field_path)
            .collect()
    };
    for preset in ["full", "local", "github"] {
        let mut paths = warned(preset, &settings);
        paths.sort();
        let mut expected: Vec<_> = overridden
            .iter()
            .map(|(_, _, path)| (*path).to_owned())
            .collect();
        expected.sort();
        assert_eq!(paths, expected, "{preset}");
        assert!(warned(preset, &[]).is_empty(), "{preset}");
    }
    assert!(warned("default", &settings).is_empty());
    let rc = resolve(Layers {
        env: &[("OCTOCODE_TOOLS_PRESET", "local")],
        global_rc: Some(r#"{"tools":{"enableSecurity":true}}"#),
        ..NONE
    });
    let warning = rc
        .diagnostics
        .iter()
        .find(|d| d.code == PRESET_OVERRIDE_CODE)
        .expect("a home-file setting is overridden too");
    assert_eq!(warning.field_path.as_deref(), Some("tools.enableSecurity"));
    assert!(
        warning.message.contains("tools.preset=local"),
        "{}",
        warning.message
    );
    assert!(warning.source_path.is_some());
}

/// A tool name no tool has is reported (non-fatal), naming the entry and the
/// nearest valid name; known names report nothing.
#[test]
fn unknown_tool_names_warn_with_the_nearest_valid_name() {
    let out = resolve(Layers {
        env: &[("TOOLS_TO_RUN", "localSerch,localFetch")],
        global_rc: Some(r#"{"tools":{"disabled":["ghSearchCod","zzzzzzzz"]}}"#),
        ..NONE
    });
    let warning = |path: &str| {
        out.diagnostics
            .iter()
            .find(|d| d.code == "unknown_tool_name" && d.field_path.as_deref() == Some(path))
            .unwrap_or_else(|| panic!("{path}: {:?}", out.diagnostics))
    };
    let enabled = warning("tools.enabled");
    assert_eq!(enabled.severity, Severity::Warning);
    assert!(
        enabled.message.contains("\"localSerch\""),
        "{}",
        enabled.message
    );
    assert!(
        enabled.message.contains("did you mean \"localSearch\""),
        "{}",
        enabled.message
    );
    assert!(
        !enabled.message.contains("localFetch"),
        "{}",
        enabled.message
    );
    assert!(
        warning("tools.disabled")
            .message
            .contains("did you mean \"ghSearchCode\"")
    );
    assert!(warning("tools.disabled").message.contains("\"zzzzzzzz\""));
    let clean = resolve(Layers {
        env: &[("TOOLS_TO_RUN", "localSearch,ghSearchCode")],
        ..NONE
    });
    assert!(clean.diagnostics.is_empty(), "{:?}", clean.diagnostics);
}

/// A v19 tool name stays unknown (no alias: ignored and never listed), but its
/// warning names the v20 tools that took its work instead of the nearest
/// spelling (`ghSearch` and `npmSearch` used to get `structureSearch`), in either
/// tool list.
#[test]
fn a_v19_tool_name_warns_with_its_v20_successors() {
    use crate::config::resolver::V19_SUCCESSORS;
    use crate::id::ToolId;
    for (name, successors) in V19_SUCCESSORS {
        assert!(ToolId::from_name(name).is_none(), "{name} is no alias");
        for (env, path) in [
            ("TOOLS_TO_RUN", "tools.enabled"),
            ("DISABLE_TOOLS", "tools.disabled"),
        ] {
            let out = resolve(Layers {
                env: &[(env, name)],
                ..NONE
            });
            let warning = out
                .diagnostics
                .iter()
                .find(|d| d.code == "unknown_tool_name" && d.field_path.as_deref() == Some(path))
                .unwrap_or_else(|| panic!("{name} in {env}: {:?}", out.diagnostics));
            let message = &warning.message;
            assert!(message.contains(&format!("\"{name}\"")), "{message}");
            assert!(!message.contains("did you mean"), "{message}");
            for id in ToolId::ALL {
                assert_eq!(
                    message.contains(&format!("\"{}\"", id.as_str())),
                    successors.contains(&id),
                    "{name} names exactly its successors: {message}"
                );
            }
        }
    }
}

/// The classification API root from the environment is validated with the
/// configuration: an invalid value is reported and ignored (the file value,
/// if any, applies), never left for the first provider call to discover.
#[test]
fn an_invalid_classification_api_host_env_value_is_reported_and_skipped() {
    let out = resolve(Layers {
        env: &[("OCTOCODE_TYPESAFE_HOST", "not-a-url")],
        global_rc: Some(r#"{"classification":{"apiHost":"https://jev.example"}}"#),
        ..NONE
    });
    assert!(has_diagnostic(
        &out,
        "invalid_env_value",
        "classification.apiHost"
    ));
    assert_eq!(
        value_of(&out, "classification.apiHost"),
        serde_json::json!("https://jev.example")
    );
    for d in &out.diagnostics {
        assert!(!d.to_string().contains("not-a-url"), "{d}");
    }
    let valid = resolve(Layers {
        env: &[("OCTOCODE_TYPESAFE_HOST", "https://ok.example")],
        ..NONE
    });
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);
}

/// A workspace `.env` value for a protected key is reported as skipped even
/// when the home `.env` sets the same key.
#[test]
fn a_dropped_workspace_protected_key_is_reported_when_home_also_sets_it() {
    let out = resolve(Layers {
        global_env: Some("OCTOCODE_STORAGE_MODE=memory"),
        project_env: Some("OCTOCODE_STORAGE_MODE=persistent"),
        ..NONE
    });
    assert_eq!(
        out.dotenv.skipped_workspace_protected,
        vec!["OCTOCODE_STORAGE_MODE"],
        "{:?}",
        out.dotenv
    );
    assert_eq!(value_of(&out, "storage.mode"), serde_json::json!("memory"));
    let view = inspector_data(
        &input(Layers {
            global_env: Some("OCTOCODE_STORAGE_MODE=memory"),
            project_env: Some("OCTOCODE_STORAGE_MODE=persistent"),
            ..NONE
        }),
        &out,
    );
    assert!(
        view.skipped_protected
            .iter()
            .any(|skip| skip.key == "OCTOCODE_STORAGE_MODE"
                && skip.source_path == std::path::Path::new("/synthetic/cwd/.octocode/.env"))
    );
}

/// A blank or invalid enum environment value falls through to the files
/// like every other setting; it never resets a file's value to the default.
#[test]
fn an_invalid_enum_env_value_falls_through_to_the_file() {
    for raw in ["", "xml"] {
        let out = resolve(Layers {
            env: &[("OCTOCODE_LSP_PREWARM", raw)],
            global_rc: Some(r#"{"lsp":{"prewarm":"all"}}"#),
            ..NONE
        });
        assert_eq!(
            value_of(&out, "lsp.prewarm"),
            serde_json::json!("all"),
            "{raw:?}"
        );
    }
}

#[test]
fn unknown_settings_warn_without_exposing_values_or_overriding_valid_fields() {
    let out = resolve(Layers {
        global_rc: Some(
            r#"{"version":"private-marker","unknownSection":{"secret":"private-marker"},"lsp":{"prewarm":"off","unknownKey":"private-marker"}}"#,
        ),
        project_rc: Some(r#"{"lsp":{"prewarm":"all"}}"#),
        ..NONE
    });
    assert_eq!(value_of(&out, "lsp.prewarm"), serde_json::json!("all"));
    assert_eq!(out.diagnostics.len(), 3, "{:?}", out.diagnostics);
    for diagnostic in &out.diagnostics {
        assert_eq!(diagnostic.code, UNKNOWN_CONFIG_CODE);
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert!(!diagnostic.to_string().contains("private-marker"));
        assert_eq!(
            diagnostic.source_path.as_deref(),
            Some(std::path::Path::new(GLOBAL_RC))
        );
    }
    for path in ["version", "unknownSection", "lsp.unknownKey"] {
        assert_eq!(value_of(&out, path), serde_json::Value::Null);
    }
}

#[test]
fn unbound_environment_variables_preserve_values_without_becoming_settings() {
    let baseline = resolve(NONE);
    let out = resolve(Layers {
        env: &[("UNBOUND_CUSTOM_SETTING", "process-marker")],
        global_env: Some("UNBOUND_CUSTOM_SETTING=home-marker\nANOTHER_CUSTOM_KEY=home-marker"),
        project_env: Some("ANOTHER_CUSTOM_KEY=workspace-marker"),
        ..NONE
    });
    assert_eq!(
        serde_json::to_value(&out.resolved).unwrap(),
        serde_json::to_value(&baseline.resolved).unwrap()
    );
    assert_eq!(
        out.env_value("UNBOUND_CUSTOM_SETTING"),
        Some("process-marker")
    );
    assert_eq!(
        out.env_value("ANOTHER_CUSTOM_KEY"),
        Some("workspace-marker")
    );
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
}
