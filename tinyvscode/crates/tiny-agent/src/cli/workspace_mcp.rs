//! Stdio entry point for one reviewed workspace MCP definition.
use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
};

use crate::workspace_mcp::{self, Launch};
use anyhow::{Context, Result, ensure};

pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let id = args
        .next()
        .and_then(|s| s.into_string().ok())
        .context("Missing workspace server ID")?;
    let revision = args
        .next()
        .and_then(|s| s.into_string().ok())
        .context("Missing workspace definition revision")?;
    let root = PathBuf::from(args.next().context("Missing workspace root")?);
    let cwd = std::env::current_dir()?.canonicalize()?;
    ensure!(
        args.next().is_none() && root.is_absolute() && root.canonicalize()? == cwd,
        "Workspace connector must start in its approved root"
    );
    match workspace_mcp::resolve(&cwd, &id, &revision)? {
        Launch::Stdio { command, args } => {
            let mut cmd = Command::new(command);
            crate::child_env::baseline(&mut cmd);
            cmd.args(args)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::null());
            crate::connect_cli::replace_process(cmd)
        }
        Launch::Http(url) => crate::remote_mcp::run(url.as_str(), || Ok(None)),
    }
}
