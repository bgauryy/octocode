//! Persistent CLI calls own their socket namespace and every server in it.
use super::{Workspace, cli_executable};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) struct PersistentCli<'a> {
    workspace: &'a Workspace,
    sockets: tempfile::TempDir,
    /// The file this fixture runs, one no build replaces. A warm server is
    /// keyed by its binary's file, and any build relinks Cargo's: a test that
    /// ran that one would start a second server when another build ends beside it.
    executable: PathBuf,
}

/// True when `<dir>/ocXXXXXX/octocode-<uid>/serve-<16 hex>.sock` is a valid socket address.
#[cfg(unix)]
fn serve_socket_fits(dir: &Path) -> bool {
    use std::os::unix::net::SocketAddr;
    // The serve directory is named by this process's uid, which owns the temp dir.
    let uid = std::fs::metadata(dir).map_or(0, |meta| {
        use std::os::unix::fs::MetadataExt as _;
        meta.uid()
    });
    let socket = dir
        .join("ocXXXXXX")
        .join(format!("octocode-{uid}"))
        .join("serve-0123456789abcdef.sock");
    SocketAddr::from_pathname(socket).is_ok()
}

#[cfg(not(unix))]
fn serve_socket_fits(_dir: &Path) -> bool {
    true
}

impl<'a> PersistentCli<'a> {
    pub(super) fn new(workspace: &'a Workspace) -> Self {
        let mut builder = tempfile::Builder::new();
        builder.prefix("oc");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        // The run's own temp root when a serve socket fits sockaddr_un under it (every
        // `test-tmp` run), so nothing lands in the shared /tmp; otherwise /tmp itself
        // (bare `cargo test` under macOS's long per-user TMPDIR).
        let sockets = if serve_socket_fits(&std::env::temp_dir()) {
            builder.tempdir()
        } else {
            builder.tempdir_in("/tmp")
        }
        .expect("private socket directory");
        let executable = unchanging_executable(sockets.path());
        Self {
            workspace,
            sockets,
            executable,
        }
    }

    pub(crate) fn cli(&self) -> Command {
        let mut command = self.workspace.cli_running(&self.executable);
        command
            .env("TMPDIR", self.sockets())
            .env("OCTOCODE_STORAGE_MODE", "persistent");
        command
    }

    pub(crate) fn sockets(&self) -> &Path {
        self.sockets.path()
    }

    pub(crate) fn server_pids(&self) -> Vec<u32> {
        self.owned_server_pids().expect("list owned warm servers")
    }

    /// Stop only servers whose executable and socket still identify this
    /// fixture immediately before each signal. False means cleanup could not
    /// be verified; Drop never panics while another assertion is unwinding.
    pub(crate) fn stop(&self) -> bool {
        for signal in ["-TERM", "-KILL"] {
            let Ok(pids) = self.owned_server_pids() else {
                return false;
            };
            if pids.is_empty() {
                return true;
            }
            for pid in pids {
                if self
                    .owned_server_pids()
                    .is_ok_and(|current| current.contains(&pid))
                {
                    let _ = Command::new("kill")
                        .arg(signal)
                        .arg(pid.to_string())
                        .output();
                }
            }
            for _ in 0..100 {
                match self.owned_server_pids() {
                    Ok(pids) if pids.is_empty() => return true,
                    Err(_) => return false,
                    Ok(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
                }
            }
        }
        self.owned_server_pids().is_ok_and(|pids| pids.is_empty())
    }

    fn owned_server_pids(&self) -> io::Result<Vec<u32>> {
        let listed = Command::new("ps").args(["-axo", "pid=,args="]).output()?;
        if !listed.status.success() {
            return Err(io::Error::other("ps failed to list warm servers"));
        }
        let prefix = format!("{} serve --socket ", self.executable.display());
        Ok(String::from_utf8_lossy(&listed.stdout)
            .lines()
            .filter_map(|line| {
                let (pid, args) = line.trim().split_once(char::is_whitespace)?;
                let socket = args.trim_start().strip_prefix(&prefix)?;
                let pid = pid.parse::<u32>().ok().filter(|pid| *pid > 0)?;
                Path::new(socket).starts_with(self.sockets()).then_some(pid)
            })
            .collect())
    }
}

/// The fixture's own link to Cargo's file: a link keeps the linked file
/// whatever replaces Cargo's name for it; a directory on another device takes
/// a copy.
#[cfg(not(target_os = "macos"))]
fn unchanging_executable(dir: &Path) -> PathBuf {
    let built = cli_executable();
    let executable = dir.join("octocode-mcp");
    std::fs::hard_link(&built, &executable)
        .or_else(|_| std::fs::copy(&built, &executable).map(drop))
        .expect("the fixture's own binary");
    executable
}

/// On macOS [`cli_executable`] is already a file no build replaces. A link
/// would give it one more name, and macOS's check of a new executable killed
/// calls (SIGKILL) while another fixture removed its own link to that file.
#[cfg(target_os = "macos")]
fn unchanging_executable(_dir: &Path) -> PathBuf {
    cli_executable()
}

impl Drop for PersistentCli<'_> {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
