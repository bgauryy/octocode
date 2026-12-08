//! Command-line entry point for `--sandbox <create|list|remove>` backed by [`tiny_git::AgentSandbox`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use tiny_git::AgentSandbox;

#[expect(
    clippy::print_stdout,
    reason = "--sandbox subcommands report paths and environment variables on stdout"
)]
pub(crate) fn run_sandbox_cli(home: &Path, mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let Some(sub_os) = args.next() else {
        bail!(
            "--sandbox requires a subcommand: create [--name ID] [FOLDER], list [FOLDER], or remove <ID> [FOLDER]"
        );
    };
    let sub = sub_os
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("--sandbox subcommand is not valid UTF-8"))?;

    match sub {
        "create" => {
            let mut name: Option<String> = None;
            let mut folder: Option<PathBuf> = None;
            while let Some(arg) = args.next() {
                match arg.to_str() {
                    Some("--name") => {
                        let raw = args
                            .next()
                            .and_then(|s| s.into_string().ok())
                            .ok_or_else(|| anyhow::anyhow!("--name needs a sandbox id"))?;
                        name = Some(raw);
                    }
                    _ => folder = Some(PathBuf::from(arg)),
                }
            }
            let target = target_or_cwd(folder)?;
            let sb = AgentSandbox::create(home, &target, name.as_deref())?;
            println!("{}", sb.worktree_path.display());
            for (k, v) in sb.env_vars() {
                println!("{k}={v}");
            }
            Ok(())
        }
        "list" => {
            let target = target_or_cwd(args.next().map(PathBuf::from))?;
            let items = AgentSandbox::list(home, &target)?;
            for sb in items {
                println!(
                    "{}\tslot={}\tPORT_BASE={}\t{}",
                    sb.id,
                    sb.slot,
                    sb.port_base,
                    sb.worktree_path.display()
                );
            }
            Ok(())
        }
        "remove" => {
            let id = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or_else(|| anyhow::anyhow!("--sandbox remove requires <ID>"))?;
            let target = target_or_cwd(args.next().map(PathBuf::from))?;
            AgentSandbox::remove(home, &target, &id)?;
            println!("Removed sandbox {id}");
            Ok(())
        }
        other => bail!("unknown --sandbox subcommand `{other}`; expected create, list, or remove"),
    }
}

fn target_or_cwd(folder: Option<PathBuf>) -> Result<PathBuf> {
    match folder {
        Some(p) => Ok(p),
        None => std::env::current_dir().map_err(Into::into),
    }
}
