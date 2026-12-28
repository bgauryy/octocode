//! What keys a server: the build, the workspace, the process environment
//! and the process's sandbox. What keys a runtime inside it: the
//! configuration identity and the call's whole environment.

use octocode_runtime_base::config::SHELL_DIRECTORY_ENV;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The environment a call runs with on a server, and the one its identity
/// and runtime are keyed by: `env` without [`SHELL_DIRECTORY_ENV`]. The
/// call's actual directory travels separately as `cwd`. Dropping shell labels
/// also lets the server reuse its runtime when only a shell's history changes.
pub(super) fn served_env(mut env: BTreeMap<String, String>) -> BTreeMap<String, String> {
    env.retain(|name, _| !SHELL_DIRECTORY_ENV.contains(&name.as_str()));
    env
}

/// What a runtime keeps its calls under: the configuration identity
/// ([`octocode_runtime_base::config::ConfigOutput::identity_digest`], which covers
/// every declared `OCTOCODE_*` name, both home files and the workspace's
/// rc file). It keys the runtime, not the socket: a call under another
/// configuration reaches the same server and gets its own runtime.
pub(super) fn call_identity(config: &octocode_runtime_base::config::ConfigOutput) -> String {
    config.identity_digest()
}

/// A digest of the variables the engine reads from a server's own process
/// ([`PROCESS_ENV`]) and from the environment the HTTP clients are built
/// from ([`octocode_io::http::NETWORK_ENV`]) that are set in `env`, and of
/// this process's sandbox ([`super::sandbox::current`]). A call cannot bring
/// its own values of these: a server reads files with its own access, which
/// it inherits from the client that started it. So another value is another
/// server, and the server checks it against its own
/// ([`own_process_identity`]): a sandboxed client never reads through a
/// server outside its sandbox, and a server inside one never answers a
/// client that can read more.
///
/// [`PROCESS_ENV`]: octocode_engine::process_env::PROCESS_ENV
pub(super) fn process_identity(env: &BTreeMap<String, String>) -> String {
    process_identity_in(env, super::sandbox::current())
}

/// [`process_identity`] of a process under `sandbox`.
pub(super) fn process_identity_in(env: &BTreeMap<String, String>, sandbox: &str) -> String {
    use std::fmt::Write as _;
    let mut identity = format!("sandbox={sandbox}\n");
    for (name, value) in env {
        let name = name.as_str();
        if octocode_io::http::NETWORK_ENV.contains(&name)
            || octocode_engine::process_env::declares(name)
        {
            let _ = writeln!(identity, "{name}={value}");
        }
    }
    octocode_engine::digest::sha256(identity.as_bytes())
}

/// Which of the configuration files `input` names this process was denied:
/// a sandbox or an OS privacy control that hides one makes the client
/// resolve another configuration, which a shared server would refuse. Keyed
/// in the server name, such a client gets a server of its own instead of
/// falling back. Only a denial counts: a file read or missing is what every
/// client of the workspace sees alike, so it splits no server.
pub(super) fn config_access(input: &octocode_runtime_base::config::ConfigInput) -> String {
    use octocode_runtime_base::config::FileInput;
    [
        ("home .env", &input.global_env),
        ("workspace .env", &input.project_env),
        ("home .octocoderc", &input.config_file),
        ("workspace .octocoderc", &input.project_config_file),
    ]
    .into_iter()
    .filter(|(_, file)| matches!(file, FileInput::Unreadable { .. }))
    .map(|(name, _)| format!("denied {name}\n"))
    .collect()
}

/// Which of the 4 configuration files in `stamps` this process is denied,
/// computed from metadata/open checks alone without reading or parsing files.
pub(super) fn config_access_from_stamps(
    stamps: &super::super::pool::ConfigStamps,
    cwd: &Path,
    os_home: &Path,
) -> String {
    const MAX_CONFIG_FILE_BYTES: u64 = 4 * 1024 * 1024;
    let paths = stamps.paths();
    let same_file = |a: &Path, b: &Path| -> bool {
        use std::os::unix::fs::MetadataExt as _;
        let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
            return false;
        };
        ma.dev() == mb.dev() && ma.ino() == mb.ino()
    };
    let is_denied = |index: usize, workspace_of_home: Option<usize>| -> bool {
        if stamps.missing_not_found(index) {
            return false;
        }
        let path = &paths[index];
        if let Some(home_index) = workspace_of_home
            && (cwd == os_home || same_file(path, &paths[home_index]))
        {
            return false;
        }
        match std::fs::File::open(path) {
            Err(err) => err.kind() != std::io::ErrorKind::NotFound,
            Ok(file) => match file.metadata() {
                Ok(meta) => !meta.is_file() || meta.len() > MAX_CONFIG_FILE_BYTES,
                Err(_) => true,
            },
        }
    };
    [
        ("home .env", 0, None),
        ("workspace .env", 1, Some(0)),
        ("home .octocoderc", 2, None),
        ("workspace .octocoderc", 3, Some(2)),
    ]
    .into_iter()
    .filter(|(_, idx, home_idx)| is_denied(*idx, *home_idx))
    .map(|(name, _, _)| format!("denied {name}\n"))
    .collect()
}

/// [`process_identity`] of this process, memoized for the lifetime of the process.
pub(super) fn own_process_identity() -> String {
    static OWN_IDENTITY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    OWN_IDENTITY
        .get_or_init(|| process_identity(&served_env(octocode_io::env::vars_lossy())))
        .clone()
}

/// A digest of a whole environment: the runtimes a server keeps are told
/// apart by it, so a call never runs with another call's environment.
pub(super) fn env_digest(env: &BTreeMap<String, String>) -> String {
    let mut text = String::new();
    for (name, value) in env {
        text.push_str(name);
        text.push('\0');
        text.push_str(value);
        text.push('\0');
    }
    octocode_engine::digest::sha256(text.as_bytes())
}

/// The workspace `cwd` belongs to: its nearest ancestor holding `.git`, else
/// `cwd` itself.
pub(super) fn workspace_of(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}

/// This binary by file, version, size and modification time: the file is
/// its device and inode, so every path that reaches it (a symlink, a
/// relative or `..` spelling, a hard link) is the same build and reaches the
/// same server and its warm language servers. A copy is another file, so
/// another build with its own server. Version, size and time tell a file
/// overwritten in place from the build that started a server. No path is
/// in it: moving a binary keeps its server.
pub(super) fn exe_identity() -> Option<String> {
    build_identity(&std::env::current_exe().ok()?)
}

/// [`exe_identity`] of the binary at `exe`.
pub(super) fn build_identity(exe: &Path) -> Option<String> {
    file_identity(&std::fs::metadata(exe).ok()?, env!("CARGO_PKG_VERSION"))
}

/// Compile-time source/dependency digest emitted by `crates/cli/build.rs`.
const BUILD_IDENTITY: &str = env!("OCTOCODE_BUILD_IDENTITY");

/// The build `meta` describes, as `version` of the program, mixing in the
/// native build identity and generated contract fingerprint so any contract or
/// source rebuild isolates its warm server even if version/size happen to match.
pub(super) fn file_identity(meta: &std::fs::Metadata, version: &str) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let built = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_nanos());
    Some(format!(
        "{}:{}|{version}|{BUILD_IDENTITY}|{}|{}|{built}",
        meta.dev(),
        meta.ino(),
        octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT,
        meta.len()
    ))
}

/// Salt of [`server_key`]: a change of what the key means bumps it, so a
/// new client never reaches a server of the old meaning, which idles out.
const KEY_VERSION: &str = "serve-key-4";

/// 16 hex digits over the build, the workspace and the process identity
/// ([`process_identity`]).
pub(super) fn server_key(exe: &str, workspace: &Path, process: &str) -> String {
    let key = format!("{KEY_VERSION}\n{exe}\n{}\n{process}", workspace.display());
    octocode_engine::digest::sha256(key.as_bytes())
        .chars()
        .take(16)
        .collect()
}
