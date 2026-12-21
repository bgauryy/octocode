//! Runtime fixtures plus Cargo-owned CLI executable discovery.
#[expect(
    dead_code,
    unused_imports,
    reason = "the CLI tests use a subset of the runtime integration fixtures"
)]
#[path = "../../../runtime/tests/support/mod.rs"]
mod runtime_fixture;
pub(crate) use runtime_fixture::*;
use std::path::{Path, PathBuf};
use std::process::Command;

mod persistent_cli;
pub(crate) use persistent_cli::PersistentCli;

/// Cargo's name for the built CLI. Cargo and nextest supply the executable at
/// run time so archived tests relocate; direct test-binary runs fall back to
/// Cargo's compiled path.
/// See <https://nexte.st/docs/ci-features/archiving/#making-tests-relocatable>.
pub(crate) fn cargo_executable() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_octocode-mcp")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_octocode-mcp")))
}

/// The built CLI as these tests run it.
fn cli_executable() -> PathBuf {
    unchanging_file(cargo_executable())
}

/// macOS checks each new executable before it first runs, and its policy
/// service kills (SIGKILL) a call whose binary Cargo's name stopped naming
/// during that check: every Cargo build in the tree replaces that name, so a
/// call that ran from it, or from a fixture's link to it, died for no fault of
/// the CLI. Tests run a copy named by the build it copies (on APFS a clone,
/// which writes no data) that no build replaces; persistent fixtures run it too.
/// A run's test processes share the copy and its one check, and it leaves
/// with the run's temporary directory.
#[cfg(target_os = "macos")]
fn unchanging_file(built: PathBuf) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::MetadataExt as _;
    static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    COPY.get_or_init(|| {
        let file = std::fs::metadata(&built).expect("the built CLI");
        let dir = std::env::temp_dir().join(format!(
            "octocode-mcp-{}-{}-{}.{}",
            file.ino(),
            file.size(),
            file.mtime(),
            file.mtime_nsec()
        ));
        let copy = dir.join("octocode-mcp");
        if copy.exists() {
            return copy;
        }
        match std::fs::create_dir(&dir) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                panic!("a directory for the CLI copy: {error}")
            }
            _ => {}
        }
        let draft = dir.join(format!(".draft-{}", std::process::id()));
        std::fs::copy(&built, &draft).expect("copy the built CLI");
        let from = std::ffi::CString::new(draft.as_os_str().as_bytes()).expect("a path");
        let to = std::ffi::CString::new(copy.as_os_str().as_bytes()).expect("a path");
        // SAFETY: both are NUL-terminated paths that outlive the call. The
        // rename names the copy only if no other test process named one first.
        if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
            let error = std::io::Error::last_os_error();
            let _ = std::fs::remove_file(&draft);
            assert!(copy.exists(), "name the CLI copy: {error}");
        }
        copy
    })
    .clone()
}

/// Other systems run no such check, so Cargo's file runs as it is.
#[cfg(not(target_os = "macos"))]
fn unchanging_file(built: PathBuf) -> PathBuf {
    built
}

impl Workspace {
    /// The CLI in this workspace. Tool calls run in process
    /// (`storage.mode = memory`), so no test leaves a warm server behind;
    /// Persistent tests use `persistent_cli` to own and stop their servers.
    pub(crate) fn cli(&self) -> Command {
        self.cli_running(&cli_executable())
    }

    /// [`Self::cli`], run from the file `executable`.
    fn cli_running(&self, executable: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(&self.workspace)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("OCTOCODE_HOME", &self.home)
            .env("WORKSPACE_ROOT", &self.workspace)
            .env("ALLOWED_PATHS", &self.workspace)
            .env("OCTOCODE_ENABLE_LOCAL", "true")
            .env("NO_COLOR", "1")
            .env("OCTOCODE_STORAGE_MODE", "memory")
            .env("GITHUB_API_URL", UNMOCKED_GITHUB_API_URL);
        // Coverage runs (`coverage:rust`) profile the CLI through this variable.
        // Without it the instrumented binary writes `default_*.profraw` into the
        // workspace, where later tool calls find it, and its coverage is lost.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        command
    }

    /// Calls sharing durable state and a private warm-server namespace.
    pub(crate) fn persistent_cli(&self) -> PersistentCli<'_> {
        PersistentCli::new(self)
    }
}

/// The research skill's reference files, the sources of the served references.
pub(crate) fn research_references() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../skills/octocode-research/references")
}

/// The tool-flow guide as served, from the skill files: `tool-flow.md`, then
/// the sibling parts its opening line links, in that order, each without its
/// opening line and with a blank line between parts.
pub(crate) fn tool_flow_guide() -> String {
    let read = |file: &str| {
        std::fs::read_to_string(research_references().join(file))
            .unwrap_or_else(|error| panic!("{file}: {error}"))
    };
    let first = read("tool-flow.md");
    let opening = first.lines().next().expect("opening line");
    let siblings = opening
        .split("](")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .map(read);
    let parts: Vec<String> = std::iter::once(first.clone()).chain(siblings).collect();
    assert!(parts.len() > 1, "tool-flow.md links no sibling part");
    parts
        .iter()
        .map(|part| {
            part.split_once("\n\n")
                .expect("opening line, then sections")
                .1
        })
        .collect::<Vec<_>>()
        .join("\n")
}
