use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use super::{AgentKind, AgentProfile, McpServerSpec};

/// Finds and rechecks the executable for a personally approved Codex API-key profile.
pub fn codex_executable(profile: &AgentProfile) -> Result<PathBuf> {
    let (path, fingerprint) = codex_candidate(profile)?;
    if profile.approved_executable.as_ref() != Some(&fingerprint) {
        bail!("the Codex executable or arguments changed; approve the profile again");
    }
    Ok(path)
}

pub(super) fn codex_candidate(profile: &AgentProfile) -> Result<(PathBuf, String)> {
    if profile.kind != AgentKind::Codex {
        bail!("the profile does not use Codex app-server");
    }
    let program = Path::new(profile.program.as_deref().unwrap_or("codex"));
    if program.is_absolute() {
        return fingerprint(program, &profile.args);
    }
    if program.components().count() != 1 {
        bail!("use an absolute Codex executable path or a command on PATH");
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let program = if cfg!(windows) && program.extension().is_none() {
        program.with_extension("exe")
    } else {
        program.to_path_buf()
    };
    let path = std::env::split_paths(&paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&program))
        .find(|path| path.is_file())
        .context("the installed Codex executable was not found on PATH")?;
    fingerprint(&path, &profile.args)
}

pub(super) fn stdio_executable(server: &McpServerSpec) -> Result<(PathBuf, String)> {
    let path = Path::new(&server.command);
    if !path.is_absolute() {
        bail!("select an absolute MCP executable path before approving the server");
    }
    fingerprint(path, &server.args)
}

fn fingerprint(path: &Path, args: &[String]) -> Result<(PathBuf, String)> {
    let path = path
        .canonicalize()
        .context("could not locate the executable")?;
    if !path.is_file() {
        bail!("the MCP executable must be a regular file");
    }
    let mut file = fs::File::open(&path).context("could not read the MCP executable")?;
    let mut hash = Sha256::new();
    add_field(&mut hash, path.as_os_str().as_encoded_bytes());
    for arg in args {
        add_field(&mut hash, arg.as_bytes());
    }
    // Keep the file digest separate from the variable-length argument sequence.
    let mut content = Sha256::new();
    let mut buf = [0_u8; 8192];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        content.update(&buf[..read]);
    }
    add_field(&mut hash, &content.finalize());
    Ok((path, hex::encode(hash.finalize())))
}

pub(super) fn add_field(hash: &mut Sha256, field: &[u8]) {
    hash.update(field.len().to_le_bytes());
    hash.update(field);
}
