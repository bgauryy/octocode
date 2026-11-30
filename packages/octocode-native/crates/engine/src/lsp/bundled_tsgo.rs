//! octocode's own native TypeScript server (`tsgo`), found in octocode's
//! install tree (`octocode-mcp` depends on it).
//!
//! The server is the platform package of `@typescript/native-preview`
//! (`@typescript/native-preview-<platform>`), whose `lib/tsgo` is the real
//! executable: running it directly skips the package's Node launcher. Only
//! octocode's install tree is searched, never the scanned workspace, so this
//! lookup is safe to run for an untrusted checkout.

use crate::lsp::commands::is_executable_path;
use std::path::{Path, PathBuf};

/// The bundled tsgo for this platform, searched from the directory holding
/// `anchor` (octocode's executable) up through its ancestors.
pub(crate) fn bundled_tsgo(anchor: &Path) -> Option<PathBuf> {
    bundled_tsgo_for(anchor, &crate::lsp::managed::npm_platform_id())
}

/// `@typescript/native-preview-<platform>` without its scope.
fn platform_package(platform: &str) -> String {
    format!("native-preview-{platform}")
}

/// `@typescript/native-<platform>` (TypeScript 7.0+) and
/// `@typescript/native-preview-<platform>`, without their scope.
fn platform_packages(platform: &str) -> [String; 2] {
    [format!("native-{platform}"), platform_package(platform)]
}

fn executable_name(platform: &str) -> &'static str {
    if platform.starts_with("win32") {
        "tsgo.exe"
    } else {
        "tsgo"
    }
}

pub(crate) fn native_tsgo_in_node_modules(node_modules: &Path, platform: &str) -> Option<PathBuf> {
    let packages = platform_packages(platform);
    let executable = executable_name(platform);
    let in_scope = |scope: &Path| {
        packages.iter().find_map(|package| {
            let candidate = scope.join(package).join("lib").join(executable);
            is_executable_path(&candidate)
                .then(|| std::fs::canonicalize(&candidate).unwrap_or(candidate))
        })
    };
    let scope = node_modules.join("@typescript");
    in_scope(&scope).or_else(|| {
        // An isolated install (pnpm) links `native` or `native-preview` to a
        // store directory; its platform package is a sibling of the real one.
        ["native", "native-preview"].into_iter().find_map(|entry| {
            let real = std::fs::canonicalize(scope.join(entry)).ok()?;
            in_scope(real.parent()?)
        })
    })
}

fn bundled_tsgo_for(anchor: &Path, platform: &str) -> Option<PathBuf> {
    anchor
        .parent()?
        .ancestors()
        .find_map(|dir| native_tsgo_in_node_modules(&dir.join("node_modules"), platform))
}

#[cfg(test)]
mod tests;
