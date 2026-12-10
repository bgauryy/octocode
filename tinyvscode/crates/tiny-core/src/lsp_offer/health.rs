//! `tinyeditor --lsp-health [FOLDER]`: for every catalog language, the server a file of it would
//! start and where it was found, or what installing one needs. The same lookup the editor runs
//! when a file opens ([`super::find_context`], [`super::plan_file`]), so its answer is the
//! editor's answer; nothing is started or installed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tiny_lsp::catalog::{Catalog, Recipe};
use tiny_lsp::detect::FindContext;

use super::{PlanAction, plan_file};

/// One language's line in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthRow {
    pub language: String,
    /// The server, or `-` when the catalog has none for the language.
    pub server: String,
    /// "found on PATH", "install: npm", "needs: node", or "your [lsp] setting".
    pub state: String,
    /// The program that would run, when one was found or configured.
    pub path: Option<String>,
}

/// The report rows: `configured` (`[lsp]` by file key) wins, as in the editor.
pub fn health(
    catalog: &Catalog,
    ctx: &FindContext,
    configured: &BTreeMap<String, String>,
) -> Vec<HealthRow> {
    catalog
        .languages
        .iter()
        .filter_map(|language| {
            let key = language.extensions.first()?;
            let file = PathBuf::from(format!("file.{key}"));
            if let Some(command) = configured.get(key) {
                return Some(HealthRow {
                    language: language.name.clone(),
                    server: command.split_whitespace().next().unwrap_or("-").to_owned(),
                    state: tiny_lsp::detect::How::Configured.label().to_owned(),
                    path: Some(command.clone()),
                });
            }
            let row = |server: &str, state: String, path: Option<String>| HealthRow {
                language: language.name.clone(),
                server: server.to_owned(),
                state,
                path,
            };
            Some(match plan_file(catalog, ctx, &file, |_| false) {
                None => {
                    // The catalog may list servers that never run alone (they need options or
                    // a companion this client does not send): name them, not "none".
                    let held: Vec<&str> = catalog
                        .servers
                        .iter()
                        .filter(|server| server.languages.iter().any(|served| served == key))
                        .map(|server| server.name.as_str())
                        .collect();
                    if held.is_empty() {
                        row("-", "no server in the catalog".to_owned(), None)
                    } else {
                        row(&held.join(", "), "not offered alone".to_owned(), None)
                    }
                }
                Some(plan) => match plan.action {
                    PlanAction::Use { found } => row(
                        &plan.server.name,
                        found.how.label().to_owned(),
                        Some(found.path.display().to_string()),
                    ),
                    PlanAction::Install { recipes } => {
                        let via: Vec<&str> = recipes.iter().map(Recipe::kind).collect();
                        row(
                            &plan.server.name,
                            format!("install: {}", via.join(", ")),
                            None,
                        )
                    }
                    PlanAction::NeedTool { tools } => row(
                        &plan.server.name,
                        format!("needs: {}", tools.join(", ")),
                        None,
                    ),
                },
            })
        })
        .collect()
}

/// The rows as an aligned table, found servers first.
pub fn render(rows: &[HealthRow]) -> String {
    let mut sorted: Vec<&HealthRow> = rows.iter().collect();
    sorted.sort_by_key(|row| (row.path.is_none(), row.language.clone()));
    let width = |pick: fn(&HealthRow) -> &str, title: &str| {
        sorted
            .iter()
            .map(|row| pick(row).len())
            .chain([title.len()])
            .max()
            .unwrap_or(0)
    };
    let (lw, sw, tw) = (
        width(|r| &r.language, "language"),
        width(|r| &r.server, "server"),
        width(|r| &r.state, "state"),
    );
    let mut out = format!(
        "{:lw$}  {:sw$}  {:tw$}  path\n",
        "language", "server", "state"
    );
    for row in sorted {
        let path = row.path.as_deref().unwrap_or("");
        let _ = writeln!(
            out,
            "{:lw$}  {:sw$}  {:tw$}  {path}",
            row.language, row.server, row.state
        );
    }
    let found = rows.iter().filter(|row| row.path.is_some()).count();
    let _ = writeln!(out, "\n{found} of {} languages have a server.", rows.len());
    out
}

/// `--lsp-health [FOLDER]`: prints the report for `FOLDER` (default: the current folder).
#[expect(clippy::print_stdout, reason = "a command-line report")]
pub fn run(home: &Path, mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let folder = match args.next() {
        Some(folder) => PathBuf::from(folder),
        None => std::env::current_dir().context("reading the current folder")?,
    };
    let folder = std::fs::canonicalize(&folder)
        .with_context(|| format!("{} is not a folder", folder.display()))?;
    let configured = std::fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|text| tiny_config::Config::parse(&text).ok().map(|(c, _)| c.lsp))
        .unwrap_or_default();
    // Asking is reading: nothing in the folder runs, so its own `node_modules/.bin` and the
    // login shell may be consulted as in a trusted window.
    let ctx = super::find_context(&folder, home, true);
    let catalog = Catalog::embedded();
    print!("{}", render(&health(catalog, &ctx, &configured)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_found_and_missing_languages_each_get_a_row() {
        let scratch =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/lsp-health");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let gopls = bin.join(if cfg!(windows) { "gopls.exe" } else { "gopls" });
        std::fs::write(&gopls, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&gopls, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ctx = FindContext::new(dir.path().join("servers"), bin.into_os_string());
        let configured = BTreeMap::from([("rs".to_owned(), "my-ra --x".to_owned())]);
        let catalog = Catalog::embedded();
        let rows = health(catalog, &ctx, &configured);
        assert_eq!(rows.len(), catalog.languages.len(), "one row per language");
        let row = |name: &str| rows.iter().find(|r| r.language == name).unwrap();
        assert_eq!(row("go").state, "found on PATH");
        assert_eq!(row("go").path.as_deref(), Some(gopls.to_str().unwrap()));
        assert_eq!(row("rust").state, "your [lsp] setting");
        assert_eq!(row("rust").server, "my-ra");
        assert!(row("lua").path.is_none());
        let table = render(&rows);
        let first_data_line = table.lines().nth(1).unwrap();
        assert!(first_data_line.starts_with("go") || first_data_line.starts_with("rust"));
        assert!(table.contains(&format!("2 of {} languages", rows.len())));
    }
}
