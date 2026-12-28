use super::invocation::route_from_spec;
use super::probe::server_command_resolves;
use super::route::{Route, kept_route};
use super::types::{LspDiscoveryOptions, ServerSpec};
use super::user_config::user_server_for_extension;
use crate::grammar::grammar_for_file;
use crate::module_path::install_anchor;
use crate::types::LspLanguageServerConfig;
use octocode_engine::text::extension_of;
use std::path::Path;

pub fn detect_language_id(file_path: &str) -> Option<String> {
    // The protocol ID can differ from the parser grammar: JSX uses the
    // JavaScript grammar but must be opened as javascriptreact by the server.
    spec_for_file(file_path)
        .map(|spec| spec.language_id.to_owned())
        .or_else(|| grammar_for_file(file_path).map(|spec| spec.language_id.to_owned()))
}

/// Detect the LSP `languageId` for `file_path` within `workspace_root`,
/// consulting configured `lsp-servers.json` entries (user and trusted project
/// ancestors) before falling back to [`detect_language_id`].
#[must_use]
pub fn detect_language_id_for_workspace(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<String> {
    if let Some(extension) = extension_key(file_path)
        && let Some(language_id) =
            super::user_config::user_language_id_for_extension(&extension, workspace_root, options)
    {
        return Some(language_id);
    }
    detect_language_id(file_path)
}

/// The language server for `file_path`: a user `lsp-servers.json` entry,
/// then the built-in server (a managed install before `PATH`).
pub fn default_server_for_file(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<LspLanguageServerConfig> {
    default_server_for_file_from(
        file_path,
        workspace_root,
        options,
        install_anchor().as_deref(),
    )
}

/// [`default_server_for_file`] with octocode's install tree (where the
/// bundled servers live) named by `anchor`.
pub(super) fn default_server_for_file_from(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
    anchor: Option<&Path>,
) -> Option<LspLanguageServerConfig> {
    server_for_file(file_path, workspace_root, options, anchor, true)
}

/// The TypeScript server octocode falls back to when the native `tsgo` route
/// for `file_path` fails to start: `Some` only where that route is the
/// built-in choice, never for a user `lsp-servers.json` entry (the user's
/// explicit server gets no silent substitute) or a file tsgo does not serve.
pub fn typescript_server_fallback(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<LspLanguageServerConfig> {
    typescript_server_fallback_from(
        file_path,
        workspace_root,
        options,
        install_anchor().as_deref(),
    )
}

pub(super) fn typescript_server_fallback_from(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
    anchor: Option<&Path>,
) -> Option<LspLanguageServerConfig> {
    let native = server_for_file(file_path, workspace_root, options, anchor, true)?;
    let tsserver = server_for_file(file_path, workspace_root, options, anchor, false)?;
    (native.command != tsserver.command || native.args != tsserver.args).then_some(tsserver)
}

/// `native_typescript: false` skips the tsgo routes, leaving tsserver.
fn server_for_file(
    file_path: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
    anchor: Option<&Path>,
    native_typescript: bool,
) -> Option<LspLanguageServerConfig> {
    // Before any step below: resolving a server can itself ask a tool that
    // reads the workspace (`rustup which` honors its `rust-toolchain.toml`).
    if options.opens_fetched_code(file_path, workspace_root) {
        return None;
    }
    let extension = extension_key(file_path)?;
    let route = kept_route(
        &extension,
        workspace_root,
        options,
        anchor,
        native_typescript,
        || {
            resolve_route(
                &extension,
                workspace_root,
                options,
                anchor,
                native_typescript,
            )
        },
    )?;
    Some(route.finished(options))
}

/// The route for `extension`: a user `lsp-servers.json` entry, else the
/// built-in server. The work [`kept_route`] saves.
pub(super) fn resolve_route(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
    anchor: Option<&Path>,
    native_typescript: bool,
) -> Option<Route> {
    // Assembly has no built-in default server (ARCHITECTURE: it requires trusted
    // custom configuration): only a user `lsp-servers.json` entry launches one.
    if matches!(extension, ".asm" | ".assembly" | ".s") {
        return user_server_for_extension(extension, workspace_root, options).map(Route::as_is);
    }
    if let Some(config) = user_server_for_extension(extension, workspace_root, options) {
        return Some(Route::user(config));
    }
    let spec = spec_for_extension(extension)?;
    Some(route_from_spec(
        &spec,
        workspace_root,
        options,
        anchor,
        native_typescript,
    ))
}

/// Every extension with a built-in route, in catalog order.
pub static ROUTED_EXTENSIONS: std::sync::LazyLock<Vec<&'static str>> =
    std::sync::LazyLock::new(|| {
        SERVER_ROUTES
            .iter()
            .flat_map(|(extensions, _)| extensions.iter().copied())
            .collect()
    });

/// Include every file the server can answer for the requested family, even
/// when this build omits its syntax parsers. Extensions include the dot.
pub fn routed_extensions_for<'a>(languages: &'a [&str]) -> impl Iterator<Item = &'static str> + 'a {
    SERVER_ROUTES
        .iter()
        .filter(move |(_, spec)| languages.contains(&spec.language_id))
        .flat_map(|(extensions, _)| extensions.iter().copied())
}

/// Short catalog labels and the representative extension that selects each
/// language's server, in the order agents see them.
const SERVER_LANGUAGE_LABELS: &[(&str, &str)] = &[
    ("ts/js", ".ts"),
    ("py", ".py"),
    ("rust", ".rs"),
    ("c/c++", ".c"),
    ("go", ".go"),
    ("c#", ".cs"),
    ("java", ".java"),
    ("scala", ".scala"),
];

/// Labels (`ts/js`, `py`, `rust`, `c/c++`, `go`, `c#`, `java`, `scala`) of languages
/// whose language server resolves to an executable for `workspace_root`,
/// through the discovery ladder `lspSearch` uses (env overrides, user config,
/// managed installs, pyright family, octocode's TypeScript server).
/// Resolution only: no server is spawned. A rustup proxy counts only when
/// the toolchain `rustup which` selects for the workspace ships the component,
/// so that one bounded, auto-install-free rustup call is made for it.
#[must_use]
pub fn available_server_languages(
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<&'static str> {
    server_languages_with(
        |extension| {
            let representative = Path::new(workspace_root)
                .join(format!("workspace{extension}"))
                .to_string_lossy()
                .into_owned();
            default_server_for_file(&representative, workspace_root, options)
        },
        server_command_resolves,
    )
}

pub(super) fn server_languages_with(
    resolve: impl Fn(&str) -> Option<LspLanguageServerConfig>,
    resolves: impl Fn(&LspLanguageServerConfig) -> bool,
) -> Vec<&'static str> {
    SERVER_LANGUAGE_LABELS
        .iter()
        .filter(|(_, extension)| resolve(extension).is_some_and(|config| resolves(&config)))
        .map(|(label, _)| *label)
        .collect()
}

fn spec_for_file(file_path: &str) -> Option<ServerSpec> {
    spec_for_extension(&extension_key(file_path)?)
}

fn extension_key(file_path: &str) -> Option<String> {
    let extension = extension_of(file_path, true, "");
    (!extension.is_empty()).then(|| format!(".{extension}"))
}

/// The built-in server catalog: each server and the extensions routed to
/// it, in catalog order. The one source of [`spec_for_extension`] and
/// [`ROUTED_EXTENSIONS`].
const SERVER_ROUTES: &[(&[&str], ServerSpec)] = &[
    (
        &[".ts", ".mts", ".cts"],
        ServerSpec {
            language_id: "typescript",
            command: "typescript-language-server",
            args: &["--stdio"],
            configuration_section: None,
        },
    ),
    (
        &[".tsx"],
        ServerSpec {
            language_id: "typescriptreact",
            command: "typescript-language-server",
            args: &["--stdio"],
            configuration_section: None,
        },
    ),
    (
        &[".js", ".mjs", ".cjs"],
        ServerSpec {
            language_id: "javascript",
            command: "typescript-language-server",
            args: &["--stdio"],
            configuration_section: None,
        },
    ),
    (
        &[".jsx"],
        ServerSpec {
            language_id: "javascriptreact",
            command: "typescript-language-server",
            args: &["--stdio"],
            configuration_section: None,
        },
    ),
    (
        &[".py", ".pyi"],
        ServerSpec {
            language_id: "python",
            command: "pylsp",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[".go"],
        ServerSpec {
            language_id: "go",
            command: "gopls",
            args: &["serve"],
            configuration_section: Some("gopls"),
        },
    ),
    (
        &[".rs"],
        ServerSpec {
            language_id: "rust",
            command: "rust-analyzer",
            args: &[],
            configuration_section: Some("rust-analyzer"),
        },
    ),
    (
        &[".java"],
        ServerSpec {
            language_id: "java",
            command: "jdtls",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[".c", ".h"],
        ServerSpec {
            language_id: "c",
            command: "clangd",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[
            ".cpp", ".cc", ".cxx", ".c++", ".hpp", ".hh", ".hxx", ".inl", ".ipp", ".tpp", ".cppm",
            ".ixx",
        ],
        ServerSpec {
            language_id: "cpp",
            command: "clangd",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[".cu", ".cuh"],
        ServerSpec {
            language_id: "cuda",
            command: "clangd",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[".cs"],
        ServerSpec {
            language_id: "csharp",
            command: "csharp-ls",
            args: &[],
            configuration_section: None,
        },
    ),
    (
        &[".scala", ".sc", ".sbt"],
        ServerSpec {
            language_id: "scala",
            command: "metals",
            args: &[],
            configuration_section: None,
        },
    ),
];

pub(super) fn spec_for_extension(extension: &str) -> Option<ServerSpec> {
    SERVER_ROUTES
        .iter()
        .find(|(extensions, _)| extensions.contains(&extension))
        .map(|(_, spec)| *spec)
}

/// The `workspace/configuration` section the built-in server for `language_id`
/// takes its `initializationOptions` under: the one place a server's section
/// is declared, found by the language id every built-in spec carries.
pub(crate) fn configuration_section(language_id: Option<&str>) -> Option<&'static str> {
    let language_id = language_id?;
    SERVER_ROUTES
        .iter()
        .find(|(_, spec)| spec.language_id == language_id)
        .and_then(|(_, spec)| spec.configuration_section)
}

/// How to get each built-in server above that octocode does not install
/// itself, by bare command name.
const INSTALL_HINTS: &[(&str, &str)] = &[
    (
        "typescript-language-server",
        "octocode runs node_modules/typescript-language-server/lib/cli.mjs under node from its own install tree (its file mode, often 644 after a yarn install, is fine) and found none; install typescript-language-server there or put it on PATH",
    ),
    (
        "gopls",
        "install it with `go install golang.org/x/tools/gopls@latest` and put it on PATH",
    ),
    (
        "pylsp",
        "install it with `pip install python-lsp-server` (basedpyright or pyright on PATH is preferred) and put it on PATH",
    ),
    (
        "jdtls",
        "install the Eclipse JDT language server (for example `brew install jdtls`) and put `jdtls` on PATH",
    ),
    (
        "csharp-ls",
        "install it with `dotnet tool install --global csharp-ls` and put it on PATH",
    ),
    (
        "metals",
        "install it with `cs install metals` and put it on PATH",
    ),
];

/// Whether a server failure `reason` comes from a server that was launched
/// (its `initialize` was not answered, or its connection closed): such a
/// server is installed, and its own words (`server stderr: …`) say what to
/// run, so an install hint does not fit it.
#[must_use]
pub fn failure_after_launch(reason: &str) -> bool {
    reason.contains("LSP request ") || reason.contains("LSP connection ")
}

/// How to install a built-in server that was not found: a managed server
/// (clangd, rust-analyzer) installs through octocode, any other built-in
/// through `INSTALL_HINTS`. `None` for a command with no built-in route.
pub fn install_hint(command: &str) -> Option<String> {
    if crate::managed::manifest().contains_key(command) {
        return Some(format!(
            "install it with `octocode-mcp lsp-server install {command}` or put it on PATH"
        ));
    }
    INSTALL_HINTS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, hint)| (*hint).to_owned())
}
