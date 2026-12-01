//! The global ignore file of one call: the file git's `core.excludesFile`
//! names, resolved from the environment the call carries, never from the
//! process. A host that keeps one process for many calls hands each call its
//! own environment, so two calls with different `GIT_CONFIG_GLOBAL` or
//! `XDG_CONFIG_HOME` see different global rules.
//!
//! The precedence is the `ignore` crate's own: the file `GIT_CONFIG_GLOBAL`
//! names, `$HOME/.gitconfig`, `$XDG_CONFIG_HOME/git/config` (`~/.config`
//! without it), the system config (`GIT_CONFIG_SYSTEM`, else
//! `/etc/gitconfig`), each the first to set `core.excludesFile`; with none,
//! `$XDG_CONFIG_HOME/git/ignore`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{EnvMap, call_var};
use crate::stamp::SourceStamp;
use octocode_io::memo::Memo;

/// Bounded read ceiling for git config files (`4 MiB`), matching `config/edit.rs`.
const MAX_GIT_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// What one environment resolves to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Resolved {
    /// The global ignore file, which may not exist.
    file: Option<PathBuf>,
    /// Every file whose contents decide the rules: the file and the git
    /// config files that may name it.
    inputs: Vec<PathBuf>,
}

impl Resolved {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.file.as_ref().map_or(0, |p| p.as_os_str().len())
            + self
                .inputs
                .iter()
                .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct LookupKey {
    configs: Vec<PathBuf>,
    default_ignore: Option<PathBuf>,
    home: Option<PathBuf>,
}

impl LookupKey {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self
                .configs
                .iter()
                .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                .sum::<usize>()
            + self
                .default_ignore
                .as_ref()
                .map_or(0, |p| p.as_os_str().len())
            + self.home.as_ref().map_or(0, |p| p.as_os_str().len())
    }
}

struct StampedResolved {
    stamps: Vec<Option<SourceStamp>>,
    resolved: Arc<Resolved>,
}

static RESOLVED: Memo<LookupKey, StampedResolved> = Memo::new(&crate::memory::MEMORY).reusable();

/// The global ignore rules a call walks under, shared by [`Arc`] and cached in
/// [`crate::memory::MEMORY`] keyed by the call's git-config paths and their
/// [`SourceStamp`]s (no `Box::leak` and no per-call disk re-reads).
///
/// The default has no global rules; a call's rules come from
/// [`GlobalIgnore::resolve`] over the environment it carries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalIgnore(Option<Arc<Resolved>>);

impl GlobalIgnore {
    /// No global rules.
    pub const NONE: Self = Self(None);

    /// The rules `env` (a call's environment) names; `home` is the home
    /// used when `env` has no `HOME`.
    pub fn resolve(env: &impl EnvMap, home: Option<&Path>) -> Self {
        let key = lookup_key(&|name| call_var(env, name), home.map(Path::to_path_buf));
        let settle_now = crate::stamp::settle_clock();
        let mut can_cache = true;
        let mut exists = Vec::with_capacity(key.configs.len());
        let mut stamps = Vec::with_capacity(key.configs.len());
        for config in &key.configs {
            match std::fs::metadata(config) {
                Ok(meta) => {
                    exists.push(true);
                    if let Some(settled) = SourceStamp::settled(&meta, settle_now) {
                        stamps.push(Some(settled));
                    } else {
                        can_cache = false;
                        stamps.push(None);
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    exists.push(false);
                    stamps.push(None);
                }
                Err(_) => {
                    can_cache = false;
                    exists.push(false);
                    stamps.push(None);
                }
            }
        }
        if can_cache
            && let Some(hit) = RESOLVED.get(&key)
            && hit.value.stamps == stamps
        {
            return Self(Some(Arc::clone(&hit.value.resolved)));
        }
        let resolved = Arc::new(resolve_from_key(&key, &exists));
        if can_cache {
            let weight = key.weight()
                + resolved.weight()
                + stamps.len() * std::mem::size_of::<Option<SourceStamp>>();
            RESOLVED.insert(
                key,
                StampedResolved {
                    stamps,
                    resolved: Arc::clone(&resolved),
                },
                weight,
                Some(crate::memory::IDLE),
            );
        }
        Self(Some(resolved))
    }

    /// The global ignore file; it may not exist.
    pub fn file(&self) -> Option<PathBuf> {
        self.0.as_ref().and_then(|resolved| resolved.file.clone())
    }

    /// The files whose contents decide the global rules: a listed path may
    /// not exist, and creating it changes the rules.
    pub fn inputs(&self) -> Vec<PathBuf> {
        self.0
            .as_ref()
            .map_or_else(Vec::new, |resolved| resolved.inputs.clone())
    }
}

fn lookup_key(
    read: &dyn Fn(&'static str) -> Option<OsString>,
    fallback_home: Option<PathBuf>,
) -> LookupKey {
    let set = |name: &'static str| {
        read(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let home = set("HOME").or(fallback_home);
    let xdg = set("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|home| home.join(".config")));
    let system = set("GIT_CONFIG_SYSTEM").unwrap_or_else(|| PathBuf::from("/etc/gitconfig"));
    let configs: Vec<PathBuf> = set("GIT_CONFIG_GLOBAL")
        .into_iter()
        .chain(home.as_ref().map(|home| home.join(".gitconfig")))
        .chain(xdg.as_ref().map(|dir| dir.join("git/config")))
        .chain(Some(system))
        .collect();
    let default_ignore = xdg.map(|dir| dir.join("git/ignore"));
    LookupKey {
        configs,
        default_ignore,
        home,
    }
}

fn resolve_from_key(key: &LookupKey, exists: &[bool]) -> Resolved {
    let named = key
        .configs
        .iter()
        .zip(exists.iter())
        .filter(|(_, present)| **present)
        .find_map(|(config, _)| {
            let bytes = octocode_io::read::read_file_limited(config, MAX_GIT_CONFIG_BYTES)
                .ok()
                .flatten()?;
            excludes_file(&bytes, key.home.as_deref())
        });
    let file = named.or_else(|| key.default_ignore.clone());
    let mut inputs: Vec<PathBuf> = file.iter().cloned().chain(key.configs.clone()).collect();
    let mut seen = std::collections::HashSet::new();
    inputs.retain(|path| seen.insert(path.clone()));
    Resolved { file, inputs }
}

/// `core.excludesFile` in a git config's `data`: the last `excludesfile = value`
/// entry in `[core]` (or first when only one is set; git's own rule is last wins
/// within one file, while earlier config files beat later ones in `resolve_from_key`),
/// supporting quoted paths with spaces/escapes, comments (`#` / `;`), and leading
/// `~` (`~`, `~/...`, `~\...`) expanded to `home` without corrupting inner `~`
/// characters such as Windows `RUNNER~1` short paths.
fn excludes_file(data: &[u8], home: Option<&Path>) -> Option<PathBuf> {
    let mut in_core = false;
    let mut found: Option<PathBuf> = None;
    for raw_line in String::from_utf8_lossy(data).lines() {
        let stripped = strip_config_comment(raw_line);
        let line = stripped.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(after_open) = line.strip_prefix('[') {
            if let Some((header, _)) = after_open.split_once(']') {
                let header = header.trim();
                in_core = header.eq_ignore_ascii_case("core");
            }
            continue;
        }
        if !in_core {
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("excludesfile") {
            continue;
        }
        let Some(parsed) = parse_config_value(rest.trim()) else {
            continue;
        };
        if parsed.is_empty() {
            continue;
        }
        found = Some(expand_leading_home(&parsed, home));
    }
    found
}

/// Strip unquoted `#` or `;` comments from a single git-config line.
fn strip_config_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            out.push(ch);
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            out.push(ch);
            continue;
        }
        if !in_quotes && (ch == '#' || ch == ';') {
            break;
        }
        out.push(ch);
    }
    out
}

/// Parse a git-config value (handling optional quotes and backslash escapes).
fn parse_config_value(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut in_quotes = false;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{0008}'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            other => out.push(other),
        }
    }
    if in_quotes {
        return None;
    }
    Some(out)
}

/// Expand leading `~` (`~`, `~/...`, `~\...`) against `home`, preserving any
/// non-leading `~` (e.g. `C:\Users\RUNNER~1\.gitignore`).
fn expand_leading_home(value: &str, home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        if value == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = value
            .strip_prefix("~/")
            .or_else(|| value.strip_prefix("~\\"))
        {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}

#[cfg(test)]
mod tests;
