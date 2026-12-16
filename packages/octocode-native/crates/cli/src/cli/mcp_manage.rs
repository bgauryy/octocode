//! Sanitized discovery and revision-checked edits of Octocode entries only.
mod continue_main;
mod document;
mod update;
use super::config::ManageError;
use super::mcp_clients::{self, CLIENTS, ClientSpec, ConfigFormat, EnableFlag, EntryShape};
use super::tool_package::ToolPackage;
use continue_main::continue_main_rows;
pub(super) use document::render_document;
use octocode_runtime_base::config::{config_revision, read_private_config};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use update::update;

/// One client's config file at one scope, and the keys of the Octocode
/// entry inside it.
pub(super) struct Target {
    pub(super) client: &'static ClientSpec,
    pub(super) scope: String,
    pub(super) path: PathBuf,
    pub(super) keys: Vec<String>,
}

/// Why an MCP client target path could not be resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TargetError {
    UnsupportedClient,
    CustomClaudeConfigDir,
    UnresolvedHome,
    UnsupportedScope,
}

impl TargetError {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedClient => "Unsupported agent client.",
            Self::CustomClaudeConfigDir => {
                "Claude uses a custom config directory; its user/local config path cannot be established safely. Use Claude's configuration command."
            }
            Self::UnresolvedHome => "Cannot resolve home directory.",
            Self::UnsupportedScope => "This agent does not support the requested scope.",
        }
    }
}

impl std::fmt::Display for TargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for TargetError {}

impl From<TargetError> for String {
    fn from(error: TargetError) -> Self {
        error.as_str().to_owned()
    }
}

impl From<TargetError> for ManageError {
    fn from(error: TargetError) -> Self {
        Self::InvalidInput(error.as_str().to_owned())
    }
}

/// Why an agent's MCP configuration file could not be parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DocumentError {
    Json(octocode_runtime_base::config::JsonEditError),
    InvalidToml,
    NotObject,
}

impl DocumentError {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Json(err) => err.as_str(),
            Self::InvalidToml => "Agent config is not valid TOML.",
            Self::NotObject => "Agent config must contain an object or mapping.",
        }
    }
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for DocumentError {}

impl From<DocumentError> for String {
    fn from(error: DocumentError) -> Self {
        error.as_str().to_owned()
    }
}

impl From<DocumentError> for ManageError {
    fn from(error: DocumentError) -> Self {
        Self::InvalidInput(error.as_str().to_owned())
    }
}

/// The config `client` reads at `scope`: `home` (user config), `workspace`
/// (the project file under `cwd`) or `local` (Claude Code's per-project
/// section of its user config).
pub(super) fn target(client: &str, scope: &str, cwd: &Path) -> Result<Target, TargetError> {
    let client = mcp_clients::client(client).ok_or(TargetError::UnsupportedClient)?;
    if scope != "workspace" && client.config_dir_overridden() {
        return Err(TargetError::CustomClaudeConfigDir);
    }
    let mut keys = client.server_keys();
    let path = match (scope, client.workspace) {
        ("home", _) => client.home_path().ok_or(TargetError::UnresolvedHome)?,
        ("workspace", Some(relative)) => cwd.join(relative),
        ("local", _) if client.local => {
            keys.splice(
                0..0,
                ["projects".to_owned(), cwd.to_string_lossy().into_owned()],
            );
            client.home_path().ok_or(TargetError::UnresolvedHome)?
        }
        _ => return Err(TargetError::UnsupportedScope),
    };
    Ok(Target {
        client,
        scope: scope.to_owned(),
        path,
        keys,
    })
}

pub(super) fn manage(request: &Value, cwd: &Path) -> Result<Value, ManageError> {
    let operation = request
        .get("operation")
        .and_then(Value::as_str)
        .ok_or("Missing operation.")?;
    if operation == "agents" {
        let mut agents = Vec::new();
        for client in &CLIENTS {
            for scope in client.scopes() {
                match target(client.id, scope, cwd) {
                    Ok(target) => agents.push(inspect(&target)),
                    Err(error) => agents.push(
                        json!({"client":client.id,"scope":scope,"status":"invalid","writable":false,"error":error.as_str()}),
                    ),
                }
            }
        }
        if let Some(client) = mcp_clients::client("vscode-continue")
            && let Some(path) = client.home_path()
            && let Some(directory) = path.parent().and_then(Path::parent)
        {
            agents.extend(continue_main_rows(client, directory));
        }
        return Ok(json!({"agents":agents}));
    }
    if !matches!(operation, "setAgent" | "removeAgent") {
        return Err("Unsupported agent operation.".into());
    }
    let client = request
        .get("client")
        .and_then(Value::as_str)
        .ok_or("Missing client.")?;
    let scope = request
        .get("scope")
        .and_then(Value::as_str)
        .ok_or("Missing scope.")?;
    let target = target(client, scope, cwd)?;
    update(&target, request, operation == "removeAgent")
}

fn pointer(keys: &[String]) -> String {
    keys.iter()
        .map(|key| format!("/{}", key.replace('~', "~0").replace('/', "~1")))
        .collect()
}

pub(super) fn parse_document(format: ConfigFormat, text: &str) -> Result<Value, DocumentError> {
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    let value = match format {
        ConfigFormat::Json => {
            octocode_runtime_base::config::parse_config_json(text).map_err(DocumentError::Json)
        }
        ConfigFormat::Toml => toml::from_str::<toml::Value>(text)
            .ok()
            .and_then(|value| serde_json::to_value(value).ok())
            .ok_or(DocumentError::InvalidToml),
    }?;
    if !value.is_object() {
        return Err(DocumentError::NotObject);
    }
    Ok(value)
}

pub(super) fn document_keys(client: &ClientSpec, root: &Value, keys: &[String]) -> Vec<String> {
    if client.nested_servers(root) && keys == ["mcp", "octocode"] {
        vec!["mcp".into(), "servers".into(), "octocode".into()]
    } else {
        keys.to_vec()
    }
}

pub(super) fn entry_at<'a>(
    client: &ClientSpec,
    root: &'a Value,
    keys: &[String],
) -> Option<&'a Value> {
    root.pointer(&pointer(&document_keys(client, root, keys)))
}

pub(super) fn projection(client: &ClientSpec, server: Option<&Value>) -> Value {
    let Some(server) = server else {
        return Value::Null;
    };
    let env_keys: Vec<_> = server
        .get(client.shape.env_key())
        .and_then(Value::as_object)
        .map(|env| env.keys().cloned().collect())
        .unwrap_or_default();
    let method = detected_method(client.shape, server);
    json!({"method":method,"customCommand":method.is_none(),"enabled":if client.enable.is_some() { Some(!disabled(server)) } else { None },"envKeys":env_keys})
}

fn detected_method(shape: EntryShape, server: &Value) -> Option<&'static str> {
    let (command, args): (&str, &[Value]) = if shape == EntryShape::Opencode {
        let items = server.get("command").and_then(Value::as_array)?;
        let first = items.first().and_then(Value::as_str)?;
        (first, items.get(1..).unwrap_or(&[]))
    } else {
        let cmd = server.get("command").and_then(Value::as_str)?;
        let args = server
            .get("args")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        (cmd, args)
    };
    if let Some(method) = Method::of_command(command) {
        return Some(method.name());
    }
    let runner = Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())?;
    let runner = runner
        .strip_suffix(".exe")
        .or_else(|| runner.strip_suffix(".cmd"))
        .unwrap_or(runner);
    let valid_native_args = args.is_empty() || (args.len() == 1 && args[0].as_str() == Some("mcp"));
    (runner == "octocode-mcp" && valid_native_args).then_some("native")
}

pub(super) fn entry_enabled(client: &ClientSpec, root: &Value, server: &Value) -> Option<bool> {
    client.enable?;
    Some(if uses_enabled_key(client, root) {
        server
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    } else {
        !server
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    })
}

/// Whether the client's enable flag is `enabled` (else `disabled`).
fn uses_enabled_key(client: &ClientSpec, root: &Value) -> bool {
    client.enable == Some(EnableFlag::Enabled) && !client.nested_servers(root)
}

fn disabled(server: &Value) -> bool {
    server.get("disabled").and_then(Value::as_bool) == Some(true)
        || server.get("enabled").and_then(Value::as_bool) == Some(false)
}

pub(super) fn inspect(target: &Target) -> Value {
    let original = match read_private_config(&target.path) {
        Ok(text) => text,
        Err(error) => {
            return json!({"client":target.client.id,"scope":target.scope,"path":target.path,"status":"invalid","configured":false,"writable":false,"restartRequired":false,"error":format!("Agent config cannot be read safely: {error}")});
        }
    };
    let revision = config_revision(original.as_deref());
    let root = match parse_document(target.client.format, original.as_deref().unwrap_or("")) {
        Ok(root) => root,
        Err(error) => {
            return json!({"client":target.client.id,"scope":target.scope,"path":target.path,"status":"invalid","configured":false,"revision":revision,"writable":false,"restartRequired":false,"error":error.as_str()});
        }
    };
    let server = entry_at(target.client, &root, &target.keys);
    let status = match server {
        None => "absent",
        Some(server) if !server.is_object() => "invalid",
        Some(server) if entry_enabled(target.client, &root, server) == Some(false) => "disabled",
        _ => "configured",
    };
    // Render a no-op to prove this layout can be safely edited without rewriting other content.
    let render_result = render_document(
        target.client,
        original.as_deref().unwrap_or(""),
        &target.keys,
        server,
    );
    let writable = render_result.is_ok();
    let error = render_result.err();
    let status = if !writable && server.is_none() {
        "invalid"
    } else {
        status
    };
    let mut projected = projection(target.client, server);
    if let Some(server) = server {
        projected["enabled"] = json!(entry_enabled(target.client, &root, server));
    }
    json!({"client":target.client.id,"scope":target.scope,"path":target.path,"status":status,"configured":server.is_some(),"revision":revision,"writable":writable,"restartRequired":false,"supportsEnabled":target.client.enable.is_some(),"entry":projected,"error":error})
}

/// The package runner an installed server starts with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, clap::ValueEnum)]
pub(super) enum Method {
    #[default]
    Npx,
    Bunx,
    Pnpm,
}

impl Method {
    const ALL: [Self; 3] = [Self::Npx, Self::Bunx, Self::Pnpm];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Npx => "npx",
            Self::Bunx => "bunx",
            Self::Pnpm => "pnpm",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|method| method.name() == name)
    }

    /// The runner a configured command starts: its file name, with the
    /// Windows shim suffix (`npx.cmd`, `bunx.exe`, `pnpm.cmd`) accepted.
    pub(super) fn of_command(command: &str) -> Option<Self> {
        let runner = Path::new(command).file_name()?.to_str()?;
        let runner = runner
            .strip_suffix(".cmd")
            .or_else(|| runner.strip_suffix(".exe"))
            .unwrap_or(runner);
        Self::from_name(runner)
    }

    /// The command and arguments that run the published server (its npm package at `latest`).
    const fn command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Npx => ("npx", &["-y", "@octocodeai/octocode-mcp@latest"]),
            Self::Bunx => ("bunx", &["@octocodeai/octocode-mcp@latest"]),
            Self::Pnpm => ("pnpm", &["dlx", "@octocodeai/octocode-mcp@latest"]),
        }
    }
}

/// True when a launch argument names the npm package, bare or with `@<version or tag>`.
pub(super) fn names_npm_package(arg: &str) -> bool {
    arg.strip_prefix(ToolPackage::Research.npm_package())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
}

/// Format-independent description of the octocode MCP server entry.
pub(super) struct ServerSpec {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

impl ServerSpec {
    /// The server `method` runs, with no env.
    pub(super) fn new(method: Method) -> Self {
        let (command, args) = method.command();
        Self {
            command: command.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: BTreeMap::new(),
        }
    }

    /// Direct native `octocode-mcp` binary entry with no Node/npx wrapper.
    pub(super) fn native_bin(command: String) -> Self {
        Self {
            command,
            args: Vec::new(),
            env: BTreeMap::new(),
        }
    }
}

/// The octocode entry in `shape`'s format; a non-empty env goes under the
/// shape's env key.
pub(super) fn server_entry(shape: EntryShape, spec: &ServerSpec) -> Value {
    let mut server = match shape {
        EntryShape::Opencode => {
            let command: Vec<&str> = std::iter::once(spec.command.as_str())
                .chain(spec.args.iter().map(String::as_str))
                .collect();
            json!({"type": "local", "command": command})
        }
        EntryShape::Untyped => json!({"command": spec.command, "args": spec.args}),
        EntryShape::Stdio => json!({"command": spec.command, "type": "stdio", "args": spec.args}),
    };
    if !spec.env.is_empty() {
        server[shape.env_key()] = json!(spec.env);
    }
    server
}

pub(super) fn default_entry(client: &ClientSpec, method: Method) -> Value {
    server_entry(client.shape, &ServerSpec::new(method))
}

#[cfg(test)]
mod tests;
