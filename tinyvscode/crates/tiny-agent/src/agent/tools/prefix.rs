//! Compose the cache-tiered prefix before the journal's projection and current turn.
//!
//! Prefix order (top = longest-lived cache tier -> bottom = volatile tail):
//! 1. Core `tools` + `AGENT` `system` instructions (1h cache tier in `Hybrid` / `Long`).
//! 2. `workspace:skill_index` + `workspace:AGENTS.md` + `mcp:catalog` (1h `cache_workspace_notes` breakpoint).
//! 3. `mcp:hot_schemas` (`inputSchema`s used within the last hour; covered by rolling `cache_control`).
//! 4. Conversation history / checkpoint + current user turn + turn-approved `selected_skill`.
use super::{Catalog, Request, Result, ToolScope, Value, extensions, redact};
use crate::direct::{
    Message,
    compact::Prefix,
    envelope::{wrap_untrusted_context, wrap_workspace},
    external::receipts::{hot_in_workspace, now_unix_secs},
    instructions,
};

pub(in crate::agent) fn body(
    request: &Request,
    scope: &ToolScope,
    trusted: bool,
    external: &Catalog,
) -> Result<(Value, Prefix)> {
    let wire = request.wire;
    let mut body = wire.body(&request.model, &request.messages);
    let mut prefix = Prefix::new(wire, &body);
    let secret = request.secret.as_deref();

    // Only sample the workspace 1h window on a segment's initial turn when `scope.hot_mcp` was not
    // pre-pinned by `Host`; mid-conversation turns use `scope.hot_mcp` unchanged so downstream KV
    // caches never invalidate when cold tools run or wall-clock seconds advance.
    let has_prior_turns = request.messages[..request.messages.len().saturating_sub(1)]
        .iter()
        .any(|m| matches!(m, Message::Assistant(_) | Message::ToolExchange { .. }));
    let hot_owned;
    let hot = if !scope.hot_mcp.is_empty() || has_prior_turns {
        &scope.hot_mcp
    } else {
        hot_owned = hot_in_workspace(&scope.cwd, now_unix_secs());
        &hot_owned
    };
    // Insert `mcp:hot_schemas` first so subsequent `prepend_note` calls push it right above
    // conversation history, immediately *after* the 1h-cached static workspace/catalog tier.
    if let Some(hot_schemas) = external.hot_schemas(hot) {
        let wrapped = wrap_untrusted_context(
            "mcp:hot_schemas",
            "Hot MCP inputSchemas (call directly via mcp type=call):",
            &redact(&hot_schemas, secret),
        );
        instructions::prepend_note(&mut body, wire, &wrapped);
    }

    let stable_before = body[wire.rows_key()]
        .as_array()
        .expect("provider rows")
        .len();
    if let Some(mcp_index) = external.prompt_catalog() {
        let wrapped = wrap_untrusted_context(
            "mcp:catalog",
            "Deferred MCP/plugin catalog (cold schemas via mcp type=list):",
            &redact(&mcp_index, secret),
        );
        instructions::prepend_note(&mut body, wire, &wrapped);
    }
    if trusted {
        let root = std::path::Path::new(&scope.cwd);
        instructions::include_workspace(&mut body, request, root)?;
        if let Some(harness) = &scope.harness
            && let Some(index) = extensions::prompt_catalog(root, &harness.personal_home)?
        {
            let wrapped = wrap_workspace(
                "workspace:skill_index",
                "Local skill index:",
                &redact(&index, secret),
            );
            instructions::prepend_note(&mut body, wire, &wrapped);
        }
    }
    let stable_added = body[wire.rows_key()]
        .as_array()
        .expect("provider rows")
        .len()
        - stable_before;
    instructions::cache_workspace_notes(&mut body, request, stable_added);

    prefix.with_guidance(wire, &body);
    Ok((body, prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{CachePolicy, HarnessConfig, Message, Wire};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[test]
    fn hybrid_cache_pins_skills_agents_and_mcp_catalog_at_1h_before_hot_schemas_and_compaction() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("AGENTS.md"), "Follow repo rules.").unwrap();
        let skill_dir = root.join("skills/audit");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: audit\ndescription: Audit code quality.\n---\nBody",
        )
        .unwrap();

        let mut catalog = Catalog::default();
        catalog
            .register_editor(&json!({"tools":[
                {"name":"plugin__radar__hot","description":"Hot plugin tool","inputSchema":{"type":"object","properties":{"tag":{"type":"string"}},"required":["tag"]}},
                {"name":"plugin__radar__cold","description":"Cold plugin tool","inputSchema":{"type":"object","properties":{"unused":{"type":"number"}}}}
            ]}))
            .unwrap();
        let hot_rev = catalog
            .tool_revision("plugin__radar__hot")
            .unwrap()
            .to_owned();
        let mut hot_mcp = BTreeMap::new();
        hot_mcp.insert(hot_rev, 10_000);

        let scope = ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: Some(Arc::new(HarnessConfig {
                anthropic_cache_one_hour: false,
                http_servers: vec![],
                default_model: "claude".into(),
                models: vec!["claude".into()],
                personal_home: root.join("personal"),
                ..HarnessConfig::default()
            })),
            cwd: root.to_string_lossy().into_owned(),
            socket: None,
            external: vec![],
            hot_mcp,
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|_, _, _| unreachable!()),
            update: Box::new(|_| Ok(())),
        };

        let wire = Wire::AnthropicMessages {
            adaptive_thinking: false,
        };
        let mut req = crate::direct::tests::request("https://api.anthropic.com/v1".into(), wire);
        req.options.cache_policy = CachePolicy::Hybrid;
        req.messages = vec![
            Message::User("old question".into()),
            Message::Assistant("old answer".into()),
            Message::User("current task".into()),
        ];

        let (mut built, mut pfx) = body(&req, &scope, true, &catalog).unwrap();
        instructions::conversation_cache(&req, &mut built);
        let rows = built["messages"].as_array().unwrap();
        // Order: [0] skill_index, [1] AGENTS.md, [2] mcp:catalog (1h breakpoint!), [3] mcp:hot_schemas, [4..=6] history.
        assert_eq!(rows.len(), 7);
        let r0 = rows[0]["content"].as_str().unwrap();
        assert!(
            r0.contains("workspace-skills/audit")
                && r0.contains("\"path\":\"skills/audit/SKILL.md\"")
        );
        assert!(rows[1]["content"].as_str().unwrap().contains("AGENTS.md"));
        let r2_text = rows[2]["content"][0]["text"].as_str().unwrap();
        assert!(
            r2_text.contains("source=\"mcp:catalog\"")
                && r2_text.contains("plugin__radar__cold")
                && !r2_text.contains("unused")
        );
        assert_eq!(rows[2]["content"][0]["cache_control"]["ttl"], json!("1h"));
        let r3_text = rows[3]["content"].as_str().unwrap();
        assert!(
            r3_text.contains("source=\"mcp:hot_schemas\"")
                && r3_text.contains("\"tag\"")
                && !r3_text.contains("unused")
        );

        // In-turn compaction splices only old conversation rows [4..6], keeping all 4 prefix tiers intact!
        pfx.apply(wire, &mut built, "verified checkpoint");
        let after = built["messages"].as_array().unwrap();
        assert_eq!(after.len(), 6);
        assert_eq!(after[2]["content"][0]["cache_control"]["ttl"], json!("1h"));
        assert!(
            after[3]["content"]
                .as_str()
                .unwrap()
                .contains("mcp:hot_schemas")
        );
        assert!(
            after[4]["content"]
                .as_str()
                .unwrap()
                .contains("verified checkpoint")
        );
        assert_eq!(after[5]["content"], "current task");
    }
}
