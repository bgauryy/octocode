//! A server found by discovery starts and answers `initialize`: the whole path from finding a
//! program on this machine to a running server (RFC 2026-12-10 LSP discovery, check V7).
//!
//! Ignored by default: it needs the server installed. The Windows CI job installs
//! `typescript-language-server` with npm (a `.cmd` shim in `%APPDATA%\npm`) and runs:
//!
//! ```text
//! cargo test -p tiny-lsp --test discovered_server -- --ignored --nocapture
//! ```
//!
//! `TINY_LSP_DISCOVERED` names another catalog server; `TINY_LSP_EXPECT_DIR`, when set, is the
//! folder the server must be found in (compared without case on Windows); `TINY_LSP_SERVERS_DIR`
//! is a servers folder to look in first (a server installed by tinyeditor's own recipe).

use std::path::Path;

use tiny_lsp::Server;
use tiny_lsp::catalog::Catalog;
use tiny_lsp::detect::{FindContext, find_server, rustup_home, search_path};

#[test]
#[ignore = "needs an installed language server; run with --ignored"]
fn a_discovered_server_starts_and_answers_initialize() {
    let name = std::env::var("TINY_LSP_DISCOVERED")
        .unwrap_or_else(|_| "typescript-language-server".to_owned());
    let catalog = Catalog::embedded();
    let entry = catalog
        .server(&name)
        .unwrap_or_else(|| panic!("`{name}` is no catalog server"));
    let scratch = tempfile::tempdir().unwrap();
    // `TINY_LSP_SERVERS_DIR` checks a server installed by tinyeditor's own recipe.
    let servers = std::env::var_os("TINY_LSP_SERVERS_DIR")
        .map_or_else(|| scratch.path().join("servers"), std::path::PathBuf::from);
    let path = search_path(
        std::env::var_os("PATH").as_deref(),
        std::env::home_dir().as_deref(),
    );
    let mut ctx = FindContext::new(servers, path);
    ctx.rustup_home = rustup_home();
    let found = find_server(entry, &ctx).unwrap_or_else(|| panic!("`{name}` was not found"));
    println!("{name}: {} at {}", found.how.label(), found.path.display());

    if let Ok(expected) = std::env::var("TINY_LSP_EXPECT_DIR") {
        let fold = |p: &Path| {
            let text = p.to_string_lossy().replace('\\', "/");
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        };
        let (dir, want) = (
            fold(found.path.parent().unwrap()),
            fold(Path::new(&expected)),
        );
        assert_eq!(dir.trim_end_matches('/'), want.trim_end_matches('/'));
    }

    let root = scratch.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let extension = entry.languages.first().cloned().unwrap_or_default();
    std::fs::write(root.join(format!("main.{extension}")), "").unwrap();
    if extension == "ts" {
        std::fs::write(root.join("tsconfig.json"), "{}").unwrap();
    }
    let command = found.command_line();
    let server = Server::start(&command, &root, Box::new(|_, _, _| {}))
        .unwrap_or_else(|err| panic!("`{command}` did not start: {err:#}"));
    println!(
        "{name}: initialized; capabilities {:?}",
        server.capabilities()
    );
}
