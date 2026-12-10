//! Language-server offers and installs (RFC F11): the app side of `tiny_lsp::detect` and
//! `tiny_lsp::install`, as notifications.
//!
//! - A file whose language has an installed server starts that server without asking
//!   ([`auto_command_for_file`], on a worker): out of the box, in a trusted folder.
//! - When a trusted folder opens, a background pass ([`plan_project`]) ranks its languages and
//!   plans one grouped offer for the servers that are not installed: "This project uses Rust
//!   and TypeScript", with Install / Choose… / Not now. A file of another language opened later
//!   gets its own offer ([`plan_file`]), with "Don't ask again" for its extension. A restricted
//!   folder gets none.
//! - A click ([`LspOffers::clicked`]) becomes [`Effect`]s the app carries out: record a
//!   server and start it, show a picker, open the install output.
//! - An install runs on `tiny_lsp`'s background thread; [`LspOffers::poll`], called each
//!   frame while [`LspOffers::installing`], turns its events into notification progress, the
//!   Output tab's text, and at the end a ready or failed notification.
//!
//! The rule for a file key's server: the user's `[lsp]` entry in `config.toml` always wins;
//! otherwise the server chosen in an offer, which the state store keeps
//! (`Store::server_choice` / `Store::set_server_choice`). Code never writes `[lsp]`
//! ([`command_for`]).
//!
//! The catalog is the built-in one plus the `[[server]]` entries of loaded plugins
//! ([`LspOffers::set_plugin_servers`]), shared as an `Arc` ([`LspOffers::catalog`]) with the
//! background functions, which borrow it for the job. A [`Plan`] owns the server entry it
//! proposes, so a catalog rebuilt by a plugin reload is freed once no job holds it. Nothing here
//! touches `App`: it returns [`Effect`]s, which `App::apply_lsp` carries out.

mod clicks;
pub mod health;
mod installs;
pub mod message;
pub mod notices;
pub mod serve;

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::notify::{Notification, Progress};
use tiny_lsp::catalog::{Catalog, Recipe, ServerEntry, servers_dir};
use tiny_lsp::detect::{self, FindContext, Found, Offer, OfferAction, SystemFinder};
use tiny_lsp::install::{Handle, Installer};

/// The share of a project's files a language needs for the grouped offer, unless a build
/// manifest names it (`LanguageShare::qualifies`).
pub const MIN_SHARE: f64 = 0.05;
/// The key of the grouped offer.
pub const PROJECT_OFFER_KEY: &str = "lsp.offer.project";
/// Maximum lines kept per server in the install output tab.
const MAX_INSTALL_LOG_LINES: usize = 2_000;

const USE: &str = "lsp.use:";
const INSTALL: &str = "lsp.install:";
const CHOOSE: &str = "lsp.choose:";
const CANCEL: &str = "lsp.cancel:";
const OUTPUT: &str = "lsp.output:";
const LATER: &str = "lsp.later";

/// Identity of a language-server command line within a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerId {
    words: Vec<String>,
}

impl ServerId {
    pub fn of(command: &str) -> Self {
        let words = tiny_lsp::split_command(command).unwrap_or_else(|_| vec![command.to_owned()]);
        Self { words }
    }

    pub fn command(&self) -> String {
        tiny_lsp::join_command(&self.words)
    }
}

impl std::fmt::Display for ServerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let program = self.words.first().map_or("", String::as_str);
        let name = Path::new(program)
            .file_name()
            .map_or_else(|| program.into(), |name| name.to_string_lossy());
        f.write_str(&name)
    }
}

/// The never key of the per-file offer for a file key.
pub fn never_key(key: &str) -> String {
    format!("lsp.never.{key}")
}

/// The notification key of the per-file offer for a language.
pub fn offer_key(language: &str) -> String {
    format!("lsp.offer.{language}")
}

/// The notification key of a server's install.
pub fn install_key(server: &str) -> String {
    format!("lsp.install.{server}")
}

/// The Output tab title of a server's install.
pub fn output_title(server: &str) -> String {
    format!("Install {server}")
}

/// The key a file's server is chosen by: the catalog's (`Dockerfile` → `dockerfile`,
/// `CMakeLists.txt` → `cmake`), else its lowercase extension.
pub fn file_key(catalog: &Catalog, path: &Path) -> Option<String> {
    catalog.key_of(path)
}

/// An offer that owns what it proposes: it is sent between threads and kept across catalog
/// rebuilds.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub languages: Vec<String>,
    /// The file keys it covers.
    pub keys: Vec<String>,
    pub server: ServerEntry,
    pub action: PlanAction,
}

/// What a [`Plan`] proposes.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanAction {
    /// The server is present but not configured.
    Use { found: Found },
    /// Install with these recipes (the first is used).
    Install { recipes: Vec<Recipe> },
    /// These tools are missing.
    NeedTool { tools: Vec<String> },
}

impl Plan {
    fn server(&self) -> &ServerEntry {
        &self.server
    }
}

impl From<Offer<'_>> for Plan {
    fn from(offer: Offer<'_>) -> Self {
        let server = offer.server().clone();
        let action = match offer.action {
            OfferAction::Use { found, .. } => PlanAction::Use { found },
            OfferAction::Install { recipes, .. } => PlanAction::Install {
                recipes: recipes.into_iter().cloned().collect(),
            },
            OfferAction::NeedTool { tools, .. } => PlanAction::NeedTool { tools },
        };
        Self {
            languages: offer.languages,
            keys: offer.keys,
            server,
            action,
        }
    }
}

/// The command line for a file key: the user's `[lsp]` setting always wins; otherwise the
/// server chosen in an offer (`chosen` is `Store::server_choice`).
pub fn command_for(
    config: &BTreeMap<String, String>,
    chosen: impl FnOnce(&str) -> Option<String>,
    key: &str,
) -> Option<String> {
    config.get(key).cloned().or_else(|| chosen(key))
}

/// Where servers are looked for, for an open folder. `home` is the editor's home folder.
pub fn find_context(root: &Path, home: &Path, trusted: bool) -> FindContext {
    let path = detect::search_path(
        std::env::var_os("PATH").as_deref(),
        std::env::home_dir().as_deref(),
    );
    let mut ctx = FindContext::new(servers_dir(home), path);
    ctx.project = Some(root.to_path_buf());
    ctx.trusted = trusted;
    // A trusted folder's lookups run on a worker, so the last resort, the login shell's
    // `PATH` (read once, cached on disk), costs no frame.
    ctx.login_shell = trusted;
    ctx.rustup_home = detect::rustup_home();
    ctx
}

/// What the catalog says a server needs, for the message when `command` failed to start: the
/// notes of the catalog server it runs (matched by program name, past an `env NAME=value`
/// prefix and a Windows `.cmd`/`.exe` suffix). `None` for a program the catalog does not know.
pub fn start_failure_note(catalog: &Catalog, command: &str) -> Option<String> {
    let words = tiny_lsp::split_command(command).ok()?;
    let program = words
        .iter()
        .find(|word| *word != "env" && !word.contains('='))?;
    // Either separator: a command line may hold a Windows or a Unix path whatever the host.
    let name = program.rsplit(['/', '\\']).next()?;
    let stem = name
        .rsplit_once('.')
        .filter(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "exe" | "cmd" | "bat"))
        .map_or(name, |(stem, _)| stem);
    catalog
        .servers
        .iter()
        .find(|server| server.program() == stem)
        .map(|server| server.notes.clone())
        .filter(|notes| !notes.is_empty())
}

/// Background work: the grouped offer for a project's listed files (paths relative to the
/// folder or absolute; only names are read). `is_configured` says whether a file key already
/// has a command ([`command_for`]).
pub fn plan_project(
    catalog: &Catalog,
    ctx: &FindContext,
    files: &[PathBuf],
    is_configured: impl Fn(&str) -> bool,
) -> Vec<Plan> {
    let languages: Vec<_> =
        detect::project_languages(catalog, files.iter().map(PathBuf::as_path), [])
            .into_iter()
            .filter(|share| share.qualifies(MIN_SHARE))
            .collect();
    // A server that is already installed needs no offer: opening one of its files starts it
    // ([`auto_command_for_file`]). Only installs and missing tools are offered.
    detect::plan_offer(&languages, catalog, &SystemFinder { ctx }, is_configured)
        .into_iter()
        .map(Plan::from)
        .filter(|plan| !matches!(plan.action, PlanAction::Use { .. }))
        .collect()
}

/// Background work: the offer for one opened file with no server.
pub fn plan_file(
    catalog: &Catalog,
    ctx: &FindContext,
    path: &Path,
    is_configured: impl Fn(&str) -> bool,
) -> Option<Plan> {
    detect::offer_for_file(path, catalog, &SystemFinder { ctx }, is_configured).map(Plan::from)
}

/// Resolves an installed language-server command line on `PATH` / `<home>/servers` for `path`.
pub fn auto_command_for_file(catalog: &Catalog, ctx: &FindContext, path: &Path) -> Option<String> {
    match plan_file(catalog, ctx, path, |_| false)?.action {
        PlanAction::Use { found } => Some(found.command_line()),
        _ => None,
    }
}

/// What the app does for an offer or an install.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Post (or replace by key) this notification.
    Post(Notification),
    /// Update the progress of the notification with this key.
    Progress { key: String, progress: Progress },
    /// Record `command` for each key (`Store::set_server_choice`) and start the server for open
    /// files of those keys.
    Use {
        server: String,
        keys: Vec<String>,
        command: String,
    },
    /// Offer another server for these languages: `servers` are the catalog's (no picker yet;
    /// the app names them).
    Choose {
        languages: Vec<String>,
        keys: Vec<String>,
        servers: Vec<String>,
    },
    /// Show the Output tab with this title (refresh its text when it is open; switch to it
    /// when `focus`).
    Output {
        title: String,
        text: String,
        focus: bool,
    },
}

struct Install {
    server: ServerEntry,
    keys: Vec<String>,
    handle: Handle,
    progress: Progress,
}

/// The offers on show and the installs running, for one window.
pub struct LspOffers {
    /// What the shown offers propose, by server name.
    offers: HashMap<String, Plan>,
    /// File keys already offered in this window: not offered again.
    asked: HashSet<String>,
    installs: Vec<Install>,
    /// Each install's output, by server, kept after it ends for "Show output".
    logs: HashMap<String, VecDeque<String>>,
    /// Output tabs the user opened, by server, refreshed while the install runs.
    watching: HashSet<String>,
    servers_dir: PathBuf,
    pub installer: Installer,
    /// The built-in catalog plus the plugins' servers; built on first use, never before the
    /// first frame.
    catalog: OnceCell<Arc<Catalog>>,
    /// The project's grouped offer was planned; until then a file's offer waits in `deferred`,
    /// so a language is not offered twice.
    project_planned: bool,
    /// File offers (plan, file key) that came before the project's plan.
    deferred: Vec<(Plan, String)>,
    /// The plugin `[[server]]` tables `catalog` was built from.
    plugin_servers: Vec<(String, toml::Table)>,
    /// Called from an install's thread after each event: the window's repaint request.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl LspOffers {
    /// `home` is the editor's home folder; tools are looked up as [`find_context`] does.
    /// `wake` is called from an install's thread after each of its events (the app passes
    /// `ctx.request_repaint()`), so [`Self::poll`] runs only on the frames it causes.
    pub fn new(home: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let path = detect::search_path(
            std::env::var_os("PATH").as_deref(),
            std::env::home_dir().as_deref(),
        );
        // Parse the built-in catalog off the UI thread; the first `catalog()` then finds it.
        std::thread::spawn(|| {
            Catalog::embedded();
        });
        Self {
            offers: HashMap::new(),
            asked: HashSet::new(),
            installs: Vec::new(),
            logs: HashMap::new(),
            watching: HashSet::new(),
            servers_dir: servers_dir(home),
            installer: Installer::new(path),
            catalog: OnceCell::new(),
            project_planned: false,
            deferred: Vec::new(),
            plugin_servers: Vec::new(),
            wake,
        }
    }

    /// The catalog offers come from, for a background job to borrow.
    pub fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(
            self.catalog
                .get_or_init(|| Arc::new(Catalog::embedded().clone())),
        )
    }

    /// Rebuilds the catalog from the loaded plugins' `[[server]]` tables (plugin name, table)
    /// and returns the problems of the tables left out. A reload with the same tables builds
    /// nothing; the previous catalog is freed when the last job that holds it ends.
    pub fn set_plugin_servers(&mut self, servers: Vec<(String, toml::Table)>) -> Vec<String> {
        if servers == self.plugin_servers {
            return Vec::new();
        }
        let (built, problems) = Catalog::embedded().with_extra(servers.clone());
        self.catalog = OnceCell::from(Arc::new(built));
        self.plugin_servers = servers;
        problems
    }

    /// Whether a file key may still get a per-file offer in this window.
    pub fn should_ask(&self, key: &str) -> bool {
        !self.asked.contains(key)
            && !self
                .installs
                .iter()
                .any(|i| i.keys.iter().any(|k| k == key))
    }

    /// Whether an install runs; the app then calls [`Self::poll`] on each frame, which the
    /// installer's waker requests after each event.
    pub fn installing(&self) -> bool {
        !self.installs.is_empty()
    }
}

#[cfg(test)]
mod tests;
