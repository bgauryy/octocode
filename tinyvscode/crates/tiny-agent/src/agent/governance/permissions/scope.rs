//! Typed capability scopes and structural + `globset` path guards for [`super::SessionPermissions`].

use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde_json::{Value, json};

const CRYPTO_KEY_PATTERNS: &[&str] = &[
    "**/*.{pem,key,p12,pfx,jks,keystore}",
    "**/*id_{rsa,dsa,ecdsa,ed25519}*",
];

static CRYPTO_KEY_GLOBS: LazyLock<GlobSet> = LazyLock::new(|| {
    compile_globs(CRYPTO_KEY_PATTERNS).expect("valid static cryptographic key globs")
});

/// Compiles cross-platform case-insensitive glob patterns with literal `/` separators.
pub(super) fn compile_globs<S: AsRef<str>>(patterns: &[S]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let normalized = raw.as_ref().trim().replace('\\', "/");
        anyhow::ensure!(!normalized.is_empty(), "Glob pattern cannot be empty");
        let glob = GlobBuilder::new(&normalized)
            .case_insensitive(true)
            .literal_separator(true)
            .build()
            .with_context(|| format!("Invalid glob pattern `{normalized}`"))?;
        builder.add(glob);
        if let Some(root_rel) = normalized.strip_prefix("**/") {
            let root_glob = GlobBuilder::new(root_rel)
                .case_insensitive(true)
                .literal_separator(true)
                .build()
                .with_context(|| format!("Invalid glob pattern `{root_rel}`"))?;
            builder.add(root_glob);
        }
    }
    builder.build().context("Could not compile glob set")
}

/// Structural path guard: flags non-normal traversal components, any hidden dot-component
/// (`.*` dotfiles and dot-directories across all tools/agents/credentials), workspace MCP
/// execution manifests (`mcp.json`), and cryptographic private-key artifacts.
#[must_use]
pub fn is_sensitive_path(raw: &str) -> bool {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return true;
    }
    for comp in Path::new(trimmed).components() {
        let std::path::Component::Normal(seg) = comp else {
            return true;
        };
        let s = seg.to_string_lossy();
        if s.starts_with('.') || s.eq_ignore_ascii_case("mcp.json") {
            return true;
        }
    }
    CRYPTO_KEY_GLOBS.is_match(trimmed)
}

/// Typed capability and target scope for a single tool invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PermissionScope {
    SafeRead,
    WorkspaceEdit {
        cwd: String,
        path: String,
        sensitive: bool,
    },
    WorkspaceUi {
        cwd: String,
        tool: String,
    },
    Bash {
        cwd: String,
        command: String,
    },
    Codemod {
        cwd: String,
        runtime: String,
    },
    Skill {
        cwd: String,
        target: String,
        revision: String,
    },
    McpConnect {
        cwd: String,
        server: String,
        revision: String,
    },
    McpTool {
        cwd: String,
        server: String,
        tool: String,
        revision: String,
    },
    PluginTool {
        cwd: String,
        name: String,
        read_only: bool,
    },
}

impl PermissionScope {
    #[must_use]
    pub fn workspace_edit(cwd: &str, path: &str) -> Self {
        // `./src/a.rs` and `<cwd>/src/a.rs` are `src/a.rs`; a path the tools would refuse stays
        // as given (sensitive).
        let inside = Path::new(path)
            .strip_prefix(cwd)
            .ok()
            .map(|rest| rest.to_string_lossy().into_owned());
        let path = crate::paths::normalize_relative(inside.as_deref().unwrap_or(path))
            .ok()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| path.replace('\\', "/"));
        Self::WorkspaceEdit {
            cwd: cwd.to_owned(),
            sensitive: is_sensitive_path(&path),
            path,
        }
    }

    #[must_use]
    pub fn rule_key(&self) -> Option<String> {
        match self {
            Self::SafeRead
            | Self::PluginTool {
                read_only: true, ..
            } => None,
            Self::WorkspaceEdit { cwd, path, .. } => Some(format!("edit:{cwd}:{path}")),
            Self::WorkspaceUi { cwd, tool } => Some(format!("ui:{cwd}:{tool}")),
            Self::Bash { cwd, command } => Some(format!("bash:{cwd}:{}", command.trim())),
            Self::Codemod { cwd, runtime } => Some(format!("codemod:{cwd}:{runtime}")),
            Self::Skill {
                cwd,
                target,
                revision,
            } => Some(format!("skill:{cwd}:{target}:{revision}")),
            Self::McpConnect {
                cwd,
                server,
                revision,
            } => Some(format!("mcp_connect:{cwd}:{server}:{revision}")),
            Self::McpTool {
                cwd,
                server,
                tool,
                revision,
            } => Some(format!("mcp_tool:{cwd}:{server}:{tool}:{revision}")),
            Self::PluginTool { cwd, name, .. } => Some(format!("plugin:{cwd}:{name}")),
        }
    }

    #[must_use]
    pub const fn allows_session_grant(&self) -> bool {
        match self {
            Self::WorkspaceEdit { sensitive, .. } => !*sensitive,
            Self::Codemod { .. }
            | Self::SafeRead
            | Self::PluginTool {
                read_only: true, ..
            } => false,
            Self::WorkspaceUi { .. }
            | Self::Bash { .. }
            | Self::Skill { .. }
            | Self::McpConnect { .. }
            | Self::McpTool { .. }
            | Self::PluginTool { .. } => true,
        }
    }

    #[must_use]
    pub fn session_allow_label(&self) -> &'static str {
        match self {
            Self::WorkspaceEdit { .. } => "Allow file in session",
            Self::Bash { .. } => "Allow exact command in session",
            Self::Skill { .. } => "Allow skill in session",
            Self::McpConnect { .. } => "Allow server in session",
            Self::McpTool { .. } | Self::PluginTool { .. } => "Allow tool in session",
            Self::WorkspaceUi { .. } | Self::SafeRead | Self::Codemod { .. } => "Allow in session",
        }
    }

    /// Actions an agent runs without asking once the workspace is trusted.
    pub(super) const fn auto_allowed_when_trusted(&self) -> bool {
        matches!(
            self,
            Self::Bash { .. }
                | Self::Codemod { .. }
                | Self::Skill { .. }
                | Self::McpConnect { .. }
                | Self::McpTool { .. }
        )
    }

    pub(super) const fn blocked_in_read_only(&self) -> bool {
        match self {
            Self::SafeRead | Self::Skill { .. } => false,
            Self::PluginTool { read_only, .. } => !*read_only,
            Self::WorkspaceEdit { .. }
            | Self::WorkspaceUi { .. }
            | Self::Bash { .. }
            | Self::Codemod { .. }
            | Self::McpConnect { .. }
            | Self::McpTool { .. } => true,
        }
    }

    pub fn prompt_options(&self) -> Vec<Value> {
        let mut opts = vec![json!({
            "optionId": "allow",
            "kind": "allow_once",
            "name": "Allow once"
        })];
        if self.allows_session_grant() {
            opts.push(json!({
                "optionId": "allow_session",
                "kind": "allow_always",
                "name": self.session_allow_label()
            }));
        }
        opts.push(json!({
            "optionId": "deny",
            "kind": "reject_once",
            "name": "Deny"
        }));
        opts.push(json!({
            "optionId": "deny_session",
            "kind": "reject_always",
            "name": "Deny for session"
        }));
        opts
    }
}
