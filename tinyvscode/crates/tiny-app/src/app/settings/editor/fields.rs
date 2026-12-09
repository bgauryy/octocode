//! Provider and connector detail fields.
use super::forms::optional;
use egui::Ui;
use tiny_core::config::{AgentKind, AgentProfile, ApiWire, AuthKind, McpServerSpec, McpTransport};

pub(super) fn cli(ui: &mut Ui, spec: &mut AgentProfile, args: &mut String) {
    super::layout::caption(ui, "CLI preset");
    egui::ComboBox::from_id_salt("cli-preset")
        .selected_text("Select executable…")
        .show_ui(ui, |ui| {
            for (label, program, argv, kind) in [
                ("Claude Code", "claude", "", AgentKind::Terminal),
                ("Codex (terminal)", "codex", "", AgentKind::Terminal),
                ("Codex app-server (API key)", "codex", "", AgentKind::Codex),
                ("Antigravity", "agy", "acp", AgentKind::Acp),
                ("Gemini CLI (ACP)", "gemini", "--acp", AgentKind::Acp),
                ("Gemini CLI (terminal)", "gemini", "", AgentKind::Terminal),
                ("FreeHand", "freehand", "acp", AgentKind::Acp),
                ("Cursor (ACP)", "agent", "acp", AgentKind::Acp),
                ("Cursor (terminal)", "agent", "", AgentKind::Terminal),
                ("Grok Build", "grok", "agent\nstdio", AgentKind::Acp),
                ("Custom executable", "", "", AgentKind::Terminal),
            ] {
                if ui
                    .selectable_label(
                        false,
                        tiny_ui::providers::cli_label(label, Some(program)).as_ref(),
                    )
                    .clicked()
                {
                    spec.program = Some(program.into());
                    *args = argv.into();
                    spec.kind = kind;
                    spec.approved_executable = None;
                    spec.auth = if kind == AgentKind::Codex {
                        AuthKind::Keychain
                    } else {
                        AuthKind::External
                    };
                    spec.api_key_env = None;
                    spec.credential_ref = None;
                }
            }
        });
    optional(ui, "Executable", &mut spec.program);
    super::layout::caption(ui, "Arguments (one per line)");
    ui.text_edit_multiline(args);
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_value(&mut spec.kind, AgentKind::Terminal, "Terminal")
            .changed()
            || ui
                .selectable_value(&mut spec.kind, AgentKind::Acp, "ACP")
                .changed()
        {
            spec.approved_executable = None;
            spec.auth = AuthKind::External;
            spec.api_key_env = None;
            spec.credential_ref = None;
            spec.models.clear();
            spec.default_model = None;
            spec.adaptive_thinking = false;
            spec.anthropic_cache_one_hour = false;
        }
        if ui
            .selectable_value(&mut spec.kind, AgentKind::Codex, "Codex app-server")
            .changed()
        {
            spec.auth = AuthKind::Keychain;
            spec.adaptive_thinking = false;
            spec.anthropic_cache_one_hour = false;
        }
    });
    if spec.kind == AgentKind::Codex {
        ui.label("OpenAI API account · tools managed by Codex");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut spec.auth, AuthKind::Keychain, "System keychain");
            ui.selectable_value(&mut spec.auth, AuthKind::Env, "Environment variable");
        });
        if spec.auth == AuthKind::Env {
            optional(ui, "Environment variable name", &mut spec.api_key_env);
            spec.credential_ref = None;
        } else {
            spec.api_key_env = None;
        }
    } else {
        ui.label("Account and tools managed by the installed CLI");
    }
}

pub(super) fn api(
    ui: &mut Ui,
    spec: &mut AgentProfile,
    models: &mut String,
    reveal_host: &mut bool,
) {
    super::layout::caption(ui, "API dialect");
    ui.horizontal_wrapped(|ui| {
        for (value, label) in [
            (ApiWire::OpenAiChat, "OpenAI Chat"),
            (ApiWire::AnthropicMessages, "Anthropic Messages"),
            (ApiWire::GeminiGenerateContent, "Gemini GenerateContent"),
        ] {
            ui.selectable_value(&mut spec.wire, Some(value), label);
        }
    });
    super::layout::caption(ui, "API host / base URL");
    let url = spec.base_url.get_or_insert_default();
    ui.add(
        egui::TextEdit::singleline(url)
            .password(!*reveal_host)
            .hint_text("https://…"),
    );
    ui.checkbox(reveal_host, "Show host");
    if url.trim().is_empty() {
        spec.base_url = None;
    }
    if spec.wire == Some(ApiWire::AnthropicMessages) {
        ui.checkbox(&mut spec.adaptive_thinking, "Adaptive thinking");
    } else {
        spec.adaptive_thinking = false;
    }
    if spec.supports_anthropic_cache() {
        ui.checkbox(
            &mut spec.anthropic_cache_one_hour,
            "Keep prompt cache for one hour",
        )
        .on_hover_text("Anthropic charges more for one-hour cache writes. Default: five minutes.");
    } else {
        spec.anthropic_cache_one_hour = false;
    }
    auth_source(
        ui,
        &mut spec.auth,
        &mut spec.api_key_env,
        &mut spec.credential_ref,
    );
    super::layout::caption(ui, "Model IDs (one per line)");
    ui.text_edit_multiline(models);
    optional(ui, "Default model ID", &mut spec.default_model);
    ui.label("Inference uses the API account and endpoint above.");
}

fn auth_source(
    ui: &mut Ui,
    auth: &mut AuthKind,
    env: &mut Option<String>,
    binding: &mut Option<String>,
) {
    super::layout::caption(ui, "Credential source");
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(auth, AuthKind::None, "Unauthenticated loopback");
        ui.selectable_value(auth, AuthKind::Env, "Environment variable");
        ui.selectable_value(auth, AuthKind::Keychain, "System keychain");
    });
    if *auth == AuthKind::Env {
        optional(ui, "Environment variable name", env);
    } else {
        *env = None;
    }
    if *auth == AuthKind::Keychain {
        ui.label("Store the API key in Credentials after saving.");
    } else if *auth == AuthKind::Oauth {
        ui.label("This server specifies OAuth. Choose a supported credential source to connect.");
    } else {
        *binding = None;
    }
}

pub(super) fn server_form(ui: &mut Ui, spec: &mut McpServerSpec, args: &mut String) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_value(&mut spec.transport, McpTransport::Stdio, "stdio")
            .changed()
        {
            spec.url = None;
            spec.auth = AuthKind::None;
            spec.credential_ref = None;
            spec.api_key_env = None;
            spec.enabled = Some(false);
        }
        if ui
            .selectable_value(
                &mut spec.transport,
                McpTransport::StreamableHttp,
                "Streamable HTTP",
            )
            .changed()
        {
            spec.command.clear();
            spec.approved_executable = None;
            args.clear();
            spec.env.clear();
            spec.env_refs.clear();
            spec.enabled = Some(false);
        }
    });
    if spec.transport == McpTransport::Stdio {
        super::layout::caption(ui, "Executable (absolute path to grant access)");
        ui.text_edit_singleline(&mut spec.command);
        super::layout::caption(ui, "Arguments (one per line)");
        ui.text_edit_multiline(args);
        if !spec.env.is_empty() {
            ui.label(format!(
                "{} legacy environment values (masked)",
                spec.env.len()
            ));
        }
        for (name, reference) in &spec.env_refs {
            ui.label(format!("{name} · {reference}"));
        }
    } else {
        optional(ui, "Server URL", &mut spec.url);
        auth_source(
            ui,
            &mut spec.auth,
            &mut spec.api_key_env,
            &mut spec.credential_ref,
        );
    }
    if spec.enabled.is_none() && !spec.command.is_empty() {
        ui.label("Legacy definition · save to set an explicit grant.");
    }
    let mut enabled = spec.enabled.unwrap_or(false);
    if ui.checkbox(&mut enabled, "Enable for chat").changed() {
        spec.enabled = Some(enabled);
    }
}

pub(super) fn server_grants(
    ui: &mut Ui,
    profile: &mut AgentProfile,
    config: &tiny_core::config::Config,
) {
    ui.collapsing("MCP servers for this profile", |ui| {
        let mut any = false;
        for (id, server) in &config.mcp.servers {
            let mut selected = profile.mcp_servers.contains(id);
            if server.enabled != Some(true) && !selected {
                continue;
            }
            any = true;
            let label = if server.enabled == Some(true) {
                id.clone()
            } else {
                format!("{id} (disabled)")
            };
            if ui.checkbox(&mut selected, label).changed() {
                if selected {
                    profile.mcp_servers.push(id.clone());
                } else {
                    profile.mcp_servers.retain(|item| item != id);
                }
            }
        }
        if !any {
            ui.label("Enable a server in MCP Servers to grant it to this profile.");
        }
    });
}
