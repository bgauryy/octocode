//! An entry's identity in the store: the server that answered and what its
//! answer depends on.

use super::*;
use octocode_lsp::pool::canonical_lsp_key;

/// An entry's identity in the store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::lsp_search) struct Key(pub(super) CacheKey);

/// The identity of `config`'s server: its pool key with the stamp of its
/// program and of each argument that names a file. `None` when the program
/// is not found: no answer is read or saved for it.
pub(in crate::lsp_search) fn server_identity(config: &LspLanguageServerConfig) -> Option<String> {
    let pool = canonical_lsp_key(config).ok()?;
    let program = file_stamp(&program_path(config)?)?;
    let files = config
        .args
        .iter()
        .flatten()
        .map(Path::new)
        .filter(|arg| arg.is_absolute())
        .filter_map(file_stamp)
        .collect::<Vec<_>>();
    Some(digest(&json!({
        "pool": pool,
        "program": program,
        "files": files,
    })))
}

/// The key of `path`'s outline from the server `identity` names, for `text`,
/// the text the server is sent.
pub(in crate::lsp_search) fn outline_key(
    identity: &str,
    config: &LspLanguageServerConfig,
    path: &str,
    text: &str,
) -> Key {
    keyed(
        identity,
        &json!([
            Op::DocumentSymbols.name(),
            config.workspace_root,
            path,
            octocode_engine::digest::sha256(text.as_bytes()),
        ]),
    )
}

/// The key of the workspace symbols `query` finds on the server `identity`
/// names, over the workspace `fingerprint` digests.
pub(in crate::lsp_search) fn workspace_key(
    identity: &str,
    config: &LspLanguageServerConfig,
    query: &str,
    fingerprint: &str,
) -> Key {
    keyed(
        identity,
        &json!([
            Op::WorkspaceSymbol.name(),
            config.workspace_root,
            query,
            fingerprint
        ]),
    )
}

/// The key of the definition the server `identity` names gives at the
/// zero-based `at` of `path`, over the workspace `fingerprint` digests (the
/// anchor file's stamp among them).
pub(in crate::lsp_search) fn definition_key(
    identity: &str,
    config: &LspLanguageServerConfig,
    path: &str,
    at: (u32, u32),
    fingerprint: &str,
) -> Key {
    keyed(
        identity,
        &json!([
            Op::Definition.name(),
            config.workspace_root,
            path,
            at.0,
            at.1,
            fingerprint
        ]),
    )
}

fn keyed(identity: &str, resource: &Value) -> Key {
    Key(CacheKey {
        namespace: NAMESPACE.to_owned(),
        scope: identity.to_owned(),
        resource: digest(resource),
    })
}

fn digest(value: &Value) -> String {
    octocode_engine::digest::sha256(value.to_string().as_bytes())
}

/// A file's path, size and modification time.
fn file_stamp(path: &Path) -> Option<(String, u64, u64)> {
    let meta = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?;
    let stamp = octocode_engine::stamp::SourceStamp::of(&meta)?;
    Some((
        path.to_string_lossy().into_owned(),
        stamp.size,
        stamp.modified_ns,
    ))
}

/// The file `config.command` runs: the command itself when it names a path
/// (relative to the workspace root), else its first match on the call's
/// `PATH`.
fn program_path(config: &LspLanguageServerConfig) -> Option<PathBuf> {
    let command = Path::new(&config.command);
    if command.is_absolute() {
        return Some(command.to_path_buf());
    }
    if command.components().count() > 1 {
        return Some(Path::new(&config.workspace_root).join(command));
    }
    let search = config
        .env
        .as_ref()
        .and_then(|env| env.get("PATH"))
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"))?;
    let suffixes: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(&search).find_map(|dir| {
        suffixes
            .iter()
            .map(|suffix| dir.join(format!("{}{suffix}", config.command)))
            .find(|candidate| candidate.is_file())
    })
}
