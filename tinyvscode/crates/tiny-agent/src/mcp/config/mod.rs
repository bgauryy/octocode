//! Discover workspace-local MCP definitions. Discovery never connects or starts a process.
use std::{collections::BTreeMap, io, path::Path};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

const SOURCES: [&str; 2] = ["mcp.json", ".agent/mcp.json"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceServer {
    pub id: String,
    pub revision: String,
    pub preview: String,
    pub http: bool,
}

#[derive(Default)]
pub struct WorkspaceCatalog {
    pub servers: Vec<WorkspaceServer>,
    pub notices: Vec<String>,
}

pub enum Launch {
    Stdio { command: String, args: Vec<String> },
    Http(Url),
}

struct Entry {
    info: WorkspaceServer,
    launch: Launch,
}

pub fn discover(root: &Path) -> Result<Vec<WorkspaceServer>> {
    Ok(inspect(root)?.servers)
}

/// Invalid definitions suppress lower-priority definitions under the same name.
pub fn inspect(root: &Path) -> Result<WorkspaceCatalog> {
    let (entries, notices) = catalog(root)?;
    Ok(WorkspaceCatalog {
        servers: entries.into_values().map(|entry| entry.info).collect(),
        notices,
    })
}

/// Bind approval to this workspace, origin file and definition immediately before launch.
pub fn resolve(root: &Path, id: &str, revision: &str) -> Result<Launch> {
    let (mut entries, _) = catalog(root)?;
    let entry = entries
        .remove(id)
        .context("Workspace MCP server unavailable")?;
    ensure!(
        entry.info.revision == revision,
        "Workspace MCP definition changed. Review it again."
    );
    Ok(entry.launch)
}

/// Read ordered model suggestions by personal profile. This never resolves credentials or models.
pub fn model_preferences(root: &Path) -> Result<BTreeMap<String, Vec<String>>> {
    let mut suggestions = BTreeMap::new();
    visit_documents(root, |_, name, doc| {
        let Some(section) = doc.get("tinyeditor") else {
            return Ok(());
        };
        let section = section
            .as_object()
            .with_context(|| format!("Workspace {name} requires a tinyeditor object"))?;
        let Some(models) = section.get("models") else {
            return Ok(());
        };
        let profiles = models
            .as_object()
            .with_context(|| format!("Workspace {name} requires a tinyeditor.models object"))?;
        for (profile, value) in profiles {
            ensure!(
                profile.len() <= 32 && identifier(profile),
                "Workspace {name} contains an invalid personal profile ID"
            );
            let models = value.as_array().with_context(|| {
                format!("Workspace {name} requires an array of literal model IDs per profile")
            })?;
            let mut distinct = std::collections::BTreeSet::new();
            let mut ordered = Vec::new();
            for value in models {
                let model = value
                    .as_str()
                    .filter(|model| {
                        !model.is_empty()
                            && !model.contains("://")
                            && !credential_arg(model)
                            && model.chars().all(|c| {
                                c.is_alphanumeric()
                                    || matches!(c, '-' | '_' | '.' | '/' | ':' | '@' | '+')
                            })
                    })
                    .with_context(|| {
                        format!("Workspace {name} contains an invalid model reference")
                    })?;
                if distinct.insert(model) {
                    ordered.push(model.to_owned());
                }
            }
            suggestions.insert(profile.clone(), ordered);
        }
        Ok(())
    })?;
    Ok(suggestions)
}

/// Untrusted provider definitions for an explicit import preview. Never use these to connect.
pub fn provider_definitions(root: &Path) -> Result<Value> {
    let mut providers = serde_json::Map::new();
    visit_documents(root, |_, name, doc| {
        if let Some(section) = doc.get("tinyeditor") {
            let section = section
                .as_object()
                .with_context(|| format!("Workspace {name} requires a tinyeditor object"))?;
            if let Some(value) = section.get("providers") {
                let declared = value.as_object().with_context(|| {
                    format!("Workspace {name} requires a tinyeditor.providers object")
                })?;
                providers.extend(declared.clone());
            }
        }
        Ok(())
    })?;
    Ok(Value::Object(providers))
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn visit_documents(
    root: &Path,
    mut visit: impl FnMut(&Path, &'static str, &Value) -> Result<()>,
) -> Result<()> {
    let root = root
        .canonicalize()
        .context("Cannot locate workspace root")?;
    ensure!(root.is_dir(), "Workspace root must be a directory");
    for name in SOURCES {
        let bytes = match crate::skills::confined::read(&root, Path::new(name)) {
            Ok(bytes) => bytes,
            Err(error) if missing(&error) => continue,
            Err(_) => bail!("Cannot safely read workspace {name} as a regular file"),
        };
        let document: Value = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("Invalid JSON in workspace {name}"))?;
        ensure!(
            document.is_object(),
            "Workspace {name} must contain a JSON object"
        );
        visit(&root, name, &document)?;
    }
    Ok(())
}

fn catalog(root: &Path) -> Result<(BTreeMap<String, Entry>, Vec<String>)> {
    let mut entries = BTreeMap::new();
    let mut notices = Vec::new();
    visit_documents(root, |root, name, document| {
        let definitions = match (document.get("mcpServers"), document.get("servers")) {
            (Some(value), None) | (None, Some(value)) => value.as_object(),
            (None, None)
                if document.pointer("/tinyeditor/models").is_some()
                    || document.pointer("/tinyeditor/providers").is_some() =>
            {
                return Ok(());
            }
            _ => None,
        }
        .with_context(|| {
            format!("Workspace {name} requires exactly one mcpServers or servers object")
        })?;
        for (id, spec) in definitions {
            if !identifier(id) {
                notices.push(format!("{name} contains an unsupported server name"));
                continue;
            }
            entries.remove(id);
            if spec.get("disabled") == Some(&Value::Bool(true))
                || spec.get("enabled") == Some(&Value::Bool(false))
            {
                continue;
            }
            match definition(spec) {
                Ok(launch) => {
                    let mut digest = Sha256::new();
                    for part in [
                        root.as_os_str().as_encoded_bytes(),
                        name.as_bytes(),
                        id.as_bytes(),
                    ] {
                        digest.update(part);
                        digest.update([0]);
                    }
                    digest.update(serde_json::to_vec(spec)?);
                    let details = match &launch {
                        Launch::Stdio { command, args } => {
                            let argv: Vec<&str> = std::iter::once(command.as_str())
                                .chain(args.iter().map(String::as_str))
                                .collect();
                            format!("Launch {}", serde_json::to_string(&argv)?)
                        }
                        Launch::Http(url) => format!("Connect to {url}"),
                    };
                    entries.insert(
                        id.clone(),
                        Entry {
                            info: WorkspaceServer {
                                id: id.clone(),
                                revision: hex::encode(digest.finalize()),
                                preview: format!("{name} · {details}"),
                                http: matches!(launch, Launch::Http(_)),
                            },
                            launch,
                        },
                    );
                }
                Err(err) => notices.push(format!("{name} · {id}: {err}")),
            }
        }
        Ok(())
    })?;
    Ok((entries, notices))
}

fn missing(error: &anyhow::Error) -> bool {
    #[cfg(unix)]
    if error.downcast_ref::<rustix::io::Errno>() == Some(&rustix::io::Errno::NOENT) {
        return true;
    }
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|err| err.kind() == io::ErrorKind::NotFound)
}

fn definition(spec: &Value) -> Result<Launch> {
    let object = spec.as_object().context("Expected a server object")?;
    ensure!(
        object.keys().all(|k| matches!(
            k.as_str(),
            "type" | "transport" | "command" | "args" | "url" | "disabled" | "enabled"
        )),
        "Workspace configuration accepts literal arguments or an unauthenticated HTTP URL. Use personal MCP settings for credentials and custom environment"
    );
    ensure!(
        ["enabled", "disabled"]
            .into_iter()
            .all(|k| spec.get(k).is_none_or(Value::is_boolean)),
        "Enabled and disabled must be booleans"
    );
    ensure!(
        !(spec.get("type").is_some() && spec.get("transport").is_some()),
        "Choose one transport field"
    );
    let transport = spec
        .get("type")
        .or_else(|| spec.get("transport"))
        .map(|v| v.as_str().context("Invalid transport"))
        .transpose()?;
    match (spec.get("command"), spec.get("url"), transport) {
        (Some(cmd), None, None | Some("stdio")) => {
            let command = cmd.as_str().context("Expected a literal executable")?;
            ensure!(
                !command.trim().is_empty() && literal(command),
                "Invalid literal executable"
            );
            let args = spec
                .get("args")
                .map(|v| {
                    v.as_array()
                        .context("Expected an array of literal arguments")
                })
                .transpose()?
                .into_iter()
                .flatten()
                .map(|v| {
                    let s = v.as_str().context("Invalid literal argument")?;
                    ensure!(
                        literal(s) && !credential_arg(s),
                        "Use personal MCP settings for credentials. Workspace arguments must be literal"
                    );
                    Ok(s.to_owned())
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Launch::Stdio {
                command: command.into(),
                args,
            })
        }
        (None, Some(value), None | Some("http" | "streamable-http" | "streamableHttp"))
            if !object.contains_key("args") =>
        {
            let raw = value.as_str().context("Expected a literal HTTP URL")?;
            ensure!(
                literal(raw) && raw.trim() == raw && !raw.contains('\\'),
                "Expected a literal HTTP URL"
            );
            ensure!(
                raw.starts_with("https://") || raw.starts_with("http://"),
                "Expected an absolute HTTP URL"
            );
            let url = Url::parse(raw).map_err(|_| anyhow::anyhow!("Invalid MCP URL"))?;
            ensure!(
                matches!(url.scheme(), "http" | "https")
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none(),
                "Use a literal HTTP URL without credentials, query or fragment. Configure authentication in personal MCP settings"
            );
            Ok(Launch::Http(url))
        }
        _ => bail!("Unsupported workspace MCP transport or mixed command and URL"),
    }
}

fn literal(s: &str) -> bool {
    if s.chars().any(char::is_control) || s.contains(['$', '`']) || s.contains("%{") {
        return false;
    }
    let mut pieces = s.split('%').skip(1).peekable();
    while let Some(name) = pieces.next() {
        if pieces.peek().is_some()
            && name
                .as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return false;
        }
    }
    true
}

fn credential_arg(s: &str) -> bool {
    s.split_ascii_whitespace().any(|part| {
        let part = part.trim_matches(['\'', '"']);
        let lower = part.to_ascii_lowercase();
        let name = lower.split('=').next().unwrap_or_default();
        let sensitive = [
            "api-key",
            "apikey",
            "api-token",
            "access-token",
            "auth-token",
            "bearer-token",
            "oauth-token",
            "token",
            "password",
            "secret",
            "authorization",
            "header",
            "headers",
            "auth",
            "bearer",
            "client-secret",
        ];
        let variable = name.replace('_', "-");
        let is_switch = name.starts_with('-') || part.contains('=');
        let url = part.find("://").and_then(|at| {
            let start = part[..at].rfind('=').map_or(0, |i| i + 1);
            Url::parse(&part[start..]).ok()
        });
        (is_switch && sensitive.contains(&variable.trim_start_matches('-')))
            || part.starts_with("-H")
            || lower.starts_with("authorization:")
            || lower.starts_with("x-api-key:")
            || lower == "bearer"
            || part.starts_with("sk-ant-")
            || part.starts_with("sk-proj-")
            || url.is_some_and(|url| {
                !url.username().is_empty() || url.password().is_some() || url.query().is_some()
            })
    })
}

#[cfg(test)]
mod tests;
