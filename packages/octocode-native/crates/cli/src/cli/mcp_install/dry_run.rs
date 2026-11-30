use super::super::mcp_clients::{ClientSpec, EntryShape};
use super::super::mcp_manage::{self, Target};
use super::InstallArgs;
use serde_json::{Value, json};
use std::path::Path;

/// An entry's runner and its arguments: opencode keeps both in one
/// `command` array; every other shape has a command key plus `args`.
pub(super) fn command_line(shape: EntryShape, server: &Value) -> Option<(&str, &[Value])> {
    if shape == EntryShape::Opencode {
        let (first, rest) = server.get("command")?.as_array()?.split_first()?;
        Some((first.as_str()?, rest))
    } else {
        // No `args` runs the command bare (`"command": "octocode-mcp"`).
        let args = match server.get("args") {
            Some(args) => args.as_array()?.as_slice(),
            None => &[],
        };
        Some((server.get("command")?.as_str()?, args))
    }
}

/// Whether the client config already carries an octocode entry, and whether it
/// matches the entry this install would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Existing {
    Absent,
    Same,
    Different,
}

impl Existing {
    pub(super) fn of<T: PartialEq>(previous: Option<&T>, next: &T) -> Self {
        match previous {
            None => Self::Absent,
            Some(previous) if previous == next => Self::Same,
            Some(_) => Self::Different,
        }
    }

    /// Whether writing over this entry needs `--force`: without it install
    /// leaves an entry that differs untouched ([`already_installed`]).
    pub(super) fn needs_force(self, force: bool) -> bool {
        self == Self::Different && !force
    }
}

/// The `install --dry-run` preview on a terminal: what would change, as the
/// run with the same `force` would, and the entry's launch command, never env
/// values.
pub(super) fn dry_run_text(
    client: &ClientSpec,
    config_path: &Path,
    server: &Value,
    existing: Existing,
    force: bool,
) -> String {
    let words = |value: Option<&Value>| -> Vec<String> {
        match value {
            Some(Value::String(word)) => vec![word.clone()],
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut command = words(server.get("command"));
    command.extend(words(server.get("args")));
    let env = server
        .get(client.shape.env_key())
        .and_then(Value::as_object)
        .map(|env| env.keys().cloned().collect::<Vec<_>>().join(", "))
        .filter(|keys| !keys.is_empty())
        .unwrap_or_else(|| "none".to_owned());
    let (action, run) = match existing {
        Existing::Absent => (
            "add the octocode entry",
            "Run without --dry-run to write it.",
        ),
        Existing::Same => (
            "none: the entry already matches",
            "Run without --dry-run to write it.",
        ),
        Existing::Different if force => (
            "replace the existing octocode entry",
            "Run without --dry-run to write it.",
        ),
        Existing::Different => (
            "none: an octocode entry that differs is there, and only --force replaces it",
            "Run with --force and without --dry-run to replace it.",
        ),
    };
    format!(
        "Dry run for {}: nothing written.\n  config   {}\n  action   {action}\n  command  {}\n  env      {env}\n{run}",
        client.id,
        config_path.display(),
        command.join(" ")
    )
}

/// The `install --dry-run --json` preview: the entry install would write,
/// whether the run with the same `force` needs `--force` to write it, and
/// whether it would change nothing.
pub(super) fn dry_run_report(
    target: &Target,
    server: &Value,
    existing: Existing,
    force: bool,
) -> Value {
    json!({"success":true,"dryRun":true,"ide":target.client.id,"scope":target.scope,"configPath":target.path,"entry":mcp_manage::projection(target.client,Some(server)),"needsForce":existing.needs_force(force),"unchanged":existing == Existing::Same})
}

/// Shared "already installed" response. An identical entry is a successful
/// no-op (exit 0) so setup scripts can re-run install; a differing entry is
/// left untouched and needs `--force` (exit 1).
pub(super) fn already_installed(
    config_path: &Path,
    args: &InstallArgs,
    existing: Existing,
) -> Result<u8, String> {
    if existing == Existing::Same {
        if args.json {
            return Ok(super::super::write_json(&json!({
                "success": true,
                "alreadyInstalled": true,
                "unchanged": true,
                "configPath": config_path
            })));
        }
        eprintln!(
            "octocode is already installed in {} — unchanged",
            config_path.display()
        );
        return Ok(0);
    }
    if args.json {
        let written = super::super::write_json(&json!({
            "success": false,
            "alreadyInstalled": true,
            "needsForce": true,
            "configPath": config_path
        }));
        return Ok(if written == 0 { 1 } else { written });
    }
    eprintln!(
        "octocode is already installed in {} — pass --force to overwrite",
        config_path.display()
    );
    Ok(1)
}
