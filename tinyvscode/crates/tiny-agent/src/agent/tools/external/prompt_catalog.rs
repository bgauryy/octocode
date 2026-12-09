//! Cache-aligned deferred MCP catalog (`mcp:catalog`) and 1-hour hot schema promotion (`mcp:hot_schemas`).
//!
//! Layout strategy:
//! 1. `mcp:catalog` sits in the 1h-stable workspace prefix (`server` + `instructions` + deferred tool
//!    `name` & `description`, zero bulky `inputSchema`s). It changes only when servers/tools change.
//! 2. `mcp:hot_schemas` sits immediately after the 1h static breakpoint and before conversation history.
//!    It includes `inputSchema`s for MCP/plugin tools used within the last hour (or in the active chat),
//!    selected by recency within `32 KiB` and rendered in canonical `(server, tool)` order so repeated
//!    calls hit the rolling prompt cache without order churn.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::Catalog;
use crate::acp::mcp_catalog::EDITOR;

const CATALOG_BYTES: usize = 32 * 1024;
const HOT_SCHEMA_BYTES: usize = 32 * 1024;

struct CatalogRow<'a> {
    tool: &'a str,
    description: &'a str,
    read_only: bool,
}

struct HotCandidate<'a> {
    rank: u64,
    server: &'a str,
    tool: &'a str,
    schema: &'a Value,
}

impl Catalog {
    /// Deterministic deferred MCP & plugin catalog (`server`, `instructions`, and tool `name` + `description`).
    #[must_use]
    pub(in crate::agent) fn prompt_catalog(&self) -> Option<String> {
        let mut servers: BTreeSet<&str> =
            self.connected_servers.iter().map(String::as_str).collect();
        if self.tools.values().any(|t| t.peer.is_none()) {
            servers.insert(EDITOR);
        }
        let disconnected: Vec<&str> = self.workspace.disconnected().map(String::as_str).collect();
        if servers.is_empty() && disconnected.is_empty() {
            return None;
        }

        let mut by_server: BTreeMap<&str, BTreeMap<&str, CatalogRow<'_>>> = BTreeMap::new();
        for tool in self.tools.values() {
            by_server.entry(tool.server.as_str()).or_default().insert(
                tool.name.as_str(),
                CatalogRow {
                    tool: tool.name.as_str(),
                    description: tool.raw_description.as_str(),
                    read_only: tool.read_only,
                },
            );
        }
        for (server, mcp_name, desc, _, _) in self.skills.prompt_entries() {
            by_server
                .entry(server)
                .or_default()
                .entry(mcp_name)
                .or_insert(CatalogRow {
                    tool: mcp_name,
                    description: desc,
                    read_only: true,
                });
        }

        let mut out = String::new();
        let footer = "More MCP tools: call mcp(type=list, server, query, offset).";
        let max_bytes = CATALOG_BYTES - footer.len() - 4;
        let mut truncated = false;

        'outer: for server in servers {
            let tools = by_server.get(server);
            let inst = self.server_instructions.get(server);
            if inst.is_some() || tools.is_none_or(BTreeMap::is_empty) {
                let mut header = json!({"server": server, "connected": true});
                if let Some(text) = inst {
                    header["instructions"] = json!(text);
                }
                if !push_catalog_row(&mut out, &mut truncated, &header.to_string(), max_bytes) {
                    break;
                }
            }
            if let Some(tools) = tools {
                for row in tools.values() {
                    let mut entry = json!({"server": server, "tool": row.tool});
                    if !row.description.is_empty() {
                        entry["description"] = json!(row.description);
                    }
                    if row.read_only {
                        entry["readOnly"] = json!(true);
                    }
                    if !push_catalog_row(&mut out, &mut truncated, &entry.to_string(), max_bytes) {
                        break 'outer;
                    }
                }
            }
        }

        if !truncated {
            for id in disconnected {
                let row = json!({"server": format!("workspace/{id}"), "connected": false});
                if !push_catalog_row(&mut out, &mut truncated, &row.to_string(), max_bytes) {
                    break;
                }
            }
        }
        if truncated {
            out.push_str(footer);
        } else if out.ends_with('\n') {
            out.pop();
        }
        (!out.is_empty()).then_some(out)
    }

    /// Promoted `inputSchema`s for deferred MCP/plugin tools in the segment-frozen 1-hour hot set
    /// (`hot_revisions`). Selected by recency within `32 KiB`, emitted in canonical `(server, tool)` order.
    #[must_use]
    pub(in crate::agent) fn hot_schemas(
        &self,
        hot_revisions: &BTreeMap<String, u64>,
    ) -> Option<String> {
        if hot_revisions.is_empty() {
            return None;
        }

        let mut candidates: BTreeMap<(&str, &str), HotCandidate<'_>> = BTreeMap::new();
        for tool in self.tools.values() {
            if let Some(&rank) = hot_revisions.get(&tool.revision) {
                candidates.insert(
                    (tool.server.as_str(), tool.name.as_str()),
                    HotCandidate {
                        rank,
                        server: tool.server.as_str(),
                        tool: tool.name.as_str(),
                        schema: &tool.definition["function"]["parameters"],
                    },
                );
            }
        }
        for (server, mcp_name, _, rev, schema) in self.skills.prompt_entries() {
            if let Some(&rank) = hot_revisions.get(rev) {
                candidates
                    .entry((server, mcp_name))
                    .or_insert(HotCandidate {
                        rank,
                        server,
                        tool: mcp_name,
                        schema,
                    });
            }
        }
        if candidates.is_empty() {
            return None;
        }

        let mut by_recency: Vec<HotCandidate<'_>> = candidates.into_values().collect();
        by_recency.sort_by(|a, b| {
            Reverse(a.rank)
                .cmp(&Reverse(b.rank))
                .then_with(|| a.server.cmp(b.server))
                .then_with(|| a.tool.cmp(b.tool))
        });

        let mut selected: Vec<((&str, &str), String)> = Vec::new();
        let mut used = 0usize;
        for item in by_recency {
            let line = json!({
                "server": item.server,
                "tool": item.tool,
                "inputSchema": item.schema,
            })
            .to_string();
            if used + line.len() + 1 > HOT_SCHEMA_BYTES {
                continue;
            }
            used += line.len() + 1;
            selected.push(((item.server, item.tool), line));
        }
        if selected.is_empty() {
            return None;
        }
        selected.sort_by(|a, b| a.0.cmp(&b.0));
        let rendered = selected
            .into_iter()
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n");
        Some(rendered)
    }
}

fn push_catalog_row(out: &mut String, truncated: &mut bool, line: &str, max_bytes: usize) -> bool {
    if out.len() + line.len() + 1 > max_bytes {
        *truncated = true;
        return false;
    }
    out.push_str(line);
    out.push('\n');
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{
        Message,
        external::receipts::{HOT_TTL_SECS, RECEIPT, hot_from_history},
    };

    #[test]
    fn deferred_catalog_includes_instructions_and_promotes_only_recent_hot_schemas_canonically() {
        let mut catalog = Catalog::default();
        catalog.connected_servers.insert("docs".into());
        catalog
            .server_instructions
            .insert("docs".into(), "Pass exact crate names.".into());
        for (name, desc, prop) in [
            ("alpha", "Search crate docs", "crateName"),
            ("beta", "Fetch symbol page", "symbolPath"),
            ("gamma", "Cold unused tool", "coldParam"),
        ] {
            catalog
                .insert(
                    "docs",
                    &json!({
                        "name": name,
                        "description": desc,
                        "annotations": {"readOnlyHint": true},
                        "inputSchema": {"type": "object", "properties": {(prop): {"type": "string"}}, "required": [prop]}
                    }),
                    Some(0),
                    "rev-v1",
                )
                .unwrap();
        }

        // 1. Deferred catalog lists instructions + all 3 tool names/descriptions, ZERO inputSchemas!
        let deferred = catalog.prompt_catalog().unwrap();
        assert!(deferred.contains("Pass exact crate names."));
        assert!(deferred.contains("\"tool\":\"alpha\"") && deferred.contains("Search crate docs"));
        assert!(deferred.contains("\"tool\":\"gamma\"") && deferred.contains("Cold unused tool"));
        assert!(!deferred.contains("inputSchema") && !deferred.contains("coldParam"));

        // 2. Cold session -> zero hot schemas emitted.
        assert!(catalog.hot_schemas(&BTreeMap::new()).is_none());

        // 3. Simulate history with `beta` used at t=2_000, `alpha` at t=2_500, and `gamma` expired at t=100
        //    before a checkpoint, evaluated at frozen clock `now = 4_000` (within 3_600s for alpha & beta, > 3_600s for gamma).
        let rev_of = |tool_name: &str| -> String {
            let key = catalog
                .resolve_mcp(&json!({"server": "docs", "tool": tool_name}))
                .unwrap();
            catalog.tool_revision(key).unwrap().to_owned()
        };
        let history = vec![
            Message::ToolExchange {
                rows: vec![],
                display: vec![
                    json!({"sessionUpdate": RECEIPT, "usedAt": 100, "_meta": {(RECEIPT): {"name": "g", "revision": rev_of("gamma")}}}),
                    json!({"sessionUpdate": RECEIPT, "usedAt": 2_000, "_meta": {(RECEIPT): {"name": "b", "revision": rev_of("beta")}}}),
                    json!({"sessionUpdate": RECEIPT, "usedAt": 2_500, "_meta": {(RECEIPT): {"name": "a", "revision": rev_of("alpha")}}}),
                ]
                .into(),
            },
            Message::User("earlier".into()),
            Message::Checkpoint {
                covered: 2,
                summary: "checkpointed".into(),
                bytes: None,
            },
            Message::User("next turn".into()),
        ];

        let hot_t4000 = hot_from_history(&history, 100 + HOT_TTL_SECS + 300);
        let rendered_1 = catalog.hot_schemas(&hot_t4000).unwrap();
        assert!(rendered_1.contains("crateName") && rendered_1.contains("symbolPath"));
        assert!(!rendered_1.contains("coldParam"));

        // Canonical order (`alpha` before `beta`) stays 100% byte-identical even if `beta` is called more recently!
        let mut flipped = hot_t4000.clone();
        flipped.insert(rev_of("beta"), 9_999);
        let rendered_2 = catalog.hot_schemas(&flipped).unwrap();
        assert_eq!(rendered_1, rendered_2);
        assert!(rendered_1.find("\"alpha\"").unwrap() < rendered_1.find("\"beta\"").unwrap());

        // Past 1 hour after checkpoint (`now = 2_500 + HOT_TTL_SECS + 1`), all pre-checkpoint tools cleanly expire!
        let expired = hot_from_history(&history, 2_500 + HOT_TTL_SECS + 1);
        assert!(catalog.hot_schemas(&expired).is_none());
    }
}
