//! Explicit optional-debugger installation; never runs when opening a workspace.
use anyhow::{Context, Result, bail, ensure};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tiny_lsp::install::{Event, Installer};
struct InstallLock(PathBuf);
impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[expect(clippy::print_stdout, reason = "debugger package CLI output")]
pub fn run(home: &Path, mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let command = args
        .next()
        .and_then(|s| s.into_string().ok())
        .unwrap_or_else(|| "list".into());
    match command.as_str() {
        "list" => {
            ensure!(args.next().is_none(), "list takes no arguments");
            let installed =
                tiny_lsp::dap::packages::codelldb_command(home).is_ok_and(|p| p.is_file());
            println!(
                "{}",
                serde_json::json!({"javascript":{"builtIn":true,"requires":"Node.js"},
                "rust":{"systemAdapter":tiny_lsp::dap::packages::rust_command()},
                "added":crate::debugger_catalog::names(home),
                "codelldb":{"optional":true,"installed":installed,"recipes":serde_json::from_str::<serde_json::Value>(include_str!("../../tiny-lsp/assets/codelldb.json"))?}})
            );
        }
        "install" => {
            let name = args
                .next()
                .and_then(|s| s.into_string().ok())
                .context("install needs a debugger name")?;
            ensure!(args.next().is_none(), "install takes one debugger name");
            let entry = crate::debugger_catalog::load(home, &name)?;
            let folder = home.join("debuggers").join(&entry.name);
            std::fs::create_dir_all(&folder)?;
            let lock = folder.join(".install.lock");
            let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&lock)
                .context("Another debugger install holds .install.lock; if interrupted, remove its stale lock")?;
            let _lock = InstallLock(lock);
            drop(file);
            let platform = tiny_lsp::catalog::platform_id();
            let recipe = entry
                .install
                .iter()
                .find(|recipe| recipe.applies_on(&platform))
                .context("No debugger recipe supports this platform")?;
            let job = Installer::start(&entry, recipe, &folder, Box::new(|| {}));
            loop {
                match job.events().recv().context("Debugger installer closed")? {
                    Event::Line(line) => println!("{line}"),
                    Event::Progress { done, total } => {
                        println!("Downloaded {done} / {total:?} bytes");
                    }
                    Event::Done(result) => {
                        let installed = result?;
                        std::fs::write(
                            folder.join("command.json"),
                            serde_json::to_vec(&installed)?,
                        )?;
                        println!(
                            "Installed optional debugger {}: {}",
                            entry.name,
                            installed.program.display()
                        );
                        break;
                    }
                }
            }
        }
        "add" => {
            let file = args
                .next()
                .map(PathBuf::from)
                .context("add needs a recipe JSON path")?;
            ensure!(args.next().is_none(), "add takes one recipe path");
            let name = crate::debugger_catalog::add(home, &file)?;
            println!("Added {name}; download only with --debuggers install {name}");
        }
        _ => bail!("Usage: --debuggers list | add recipe.json | install NAME"),
    }
    Ok(())
}
