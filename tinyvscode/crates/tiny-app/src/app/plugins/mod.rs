//! Loaded plugins: manifest metadata, lazy/active workers, structured views, icons, and [`AppHost`] construction.
//!
//! Every runtime instance of a plugin has a generation. Disable, reload, uninstall, upgrade and
//! faults retire it ([`LoadedPlugin::retire`]); activation completions, worker replies and host
//! messages that carry a retired generation are dropped.

mod agent_tools;
mod bisect;
mod events;
mod lifecycle;
mod manage;
mod pending;
#[cfg(test)]
mod tests;
mod ui_ops;
mod updates;

pub(crate) use bisect::PluginBisect;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use tiny_core::plugin::manifest::PluginManifest;
use tiny_core::plugin::sig::TrustTier;
use tiny_core::plugin::{Placement, PluginCommand, PluginMenu, PluginView, ViewItem, ViewNode};

use super::App;
use super::msg::Msg;
use crate::host::triggers::{DiscoveredPlugin, PluginRuntimeState};
use crate::host::worker::PluginWorker;
use crate::host::{AppHost, GuiPluginPort};
pub(crate) use pending::PendingWork;
pub(crate) use updates::{Updated, Updates};

/// The source of plugin runtime generations: unique for the life of the process.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// An installed plugin and its runtime state in this window.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent plugin flags: has_wasm, activating, reload_requested, wants_status, icon_checked"
)]
pub struct LoadedPlugin {
    pub(crate) id: String,
    pub(super) name: String,
    pub(crate) dir: PathBuf,
    pub(crate) manifest: PluginManifest,
    pub(crate) manifest_sha256: String,
    pub(crate) trust: TrustTier,
    pub(crate) has_wasm: bool,
    pub(crate) state: PluginRuntimeState,
    pub(crate) activating: bool,
    /// The current runtime instance; replies tagged with another one are dropped.
    pub(crate) generation: u64,
    /// Retired for a reload or an update: it starts no activation until rediscovery replaces it.
    pub(crate) reload_requested: bool,
    /// Cancelled when this runtime instance is retired or dropped, aborting in-flight `net.fetch`.
    pub(crate) cancel: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) worker: Option<PluginWorker>,
    /// Work waiting for the activation in flight.
    pub(crate) pending: PendingWork,
    /// Jobs refused because the plugin was busy or not running, in this window.
    pub(crate) rejected: u64,
    pub(super) commands: Vec<PluginCommand>,
    pub(crate) views: Vec<PluginView>,
    pub(crate) status: Vec<PluginView>,
    pub(super) menus: Vec<PluginMenu>,
    pub(super) wants_status: bool,
    /// Short summary of declarative language/LSP contributions.
    pub(crate) data: String,
    /// Legacy `api = 2..4` parsed view items by view/status id.
    pub(crate) content: HashMap<String, Vec<ViewItem>>,
    /// `manifest_version = 1` structured [`ViewNode`] trees by view/status id.
    pub(crate) view_nodes: HashMap<String, Vec<ViewNode>>,
    icon_texture: Option<TextureHandle>,
    icon_checked: bool,
}

impl LoadedPlugin {
    pub(super) fn from_discovered(disc: DiscoveredPlugin) -> Self {
        let views = disc
            .manifest
            .views
            .iter()
            .map(|v| PluginView {
                id: v.id.clone(),
                title: v.title.clone(),
                placement: v.placement,
            })
            .collect();
        let status = disc
            .manifest
            .status
            .iter()
            .map(|s| PluginView {
                id: s.id.clone(),
                title: s.title.clone(),
                placement: Placement::Side,
            })
            .collect();
        let wants_status = disc.manifest.wants_status_events();
        let data = data_summary(&disc.manifest);
        Self {
            id: disc.manifest.id.clone(),
            name: disc.manifest.name.clone(),
            dir: disc.dir,
            commands: disc.manifest.commands.clone(),
            menus: disc.manifest.menus.clone(),
            manifest: disc.manifest,
            manifest_sha256: disc.manifest_sha256,
            trust: disc.trust,
            has_wasm: disc.has_wasm,
            state: disc.initial_state,
            activating: false,
            generation: next_generation(),
            reload_requested: false,
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            worker: None,
            pending: PendingWork::default(),
            rejected: 0,
            views,
            status,
            wants_status,
            data,
            content: HashMap::new(),
            view_nodes: HashMap::new(),
            icon_texture: None,
            icon_checked: false,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Ends the current runtime instance: stops its worker, forgets an activation in flight and
    /// moves to a new generation. Returns the work that was waiting, for the caller to carry
    /// over or drop.
    pub(crate) fn retire(&mut self) -> PendingWork {
        self.generation = next_generation();
        self.activating = false;
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
        std::mem::take(&mut self.pending)
    }

    /// Whether a rediscovered `disc` is this same install in the same standing, so its running
    /// instance can stay.
    pub(crate) fn same_install(&self, disc: &DiscoveredPlugin) -> bool {
        !self.reload_requested
            && self.dir == disc.dir
            && self.manifest_sha256 == disc.manifest_sha256
            && self.trust == disc.trust
            && self.has_wasm == disc.has_wasm
            && same_standing(&self.state, &disc.initial_state)
    }

    pub fn is_v1(&self) -> bool {
        self.manifest.manifest_version.is_some()
    }

    pub fn is_enabled(&self) -> bool {
        matches!(
            self.state,
            PluginRuntimeState::Active | PluginRuntimeState::PendingTrigger
        )
    }

    pub fn commands(&self) -> &[PluginCommand] {
        if self.is_enabled() {
            &self.commands
        } else {
            &[]
        }
    }

    pub(crate) fn active_menus(&self) -> &[PluginMenu] {
        if self.is_enabled() { &self.menus } else { &[] }
    }

    /// Whether this plugin is enabled and contributes a view at `placement`.
    pub(crate) fn has_views(&self, placement: Placement) -> bool {
        self.is_enabled() && self.views.iter().any(|view| view.placement == placement)
    }

    /// Default settings HTML path (`form = "pages/..."` in `plugin.toml`, or `pages/settings.html` if present).
    pub(crate) fn form_path(&self) -> Option<String> {
        if let Some(form) = &self.manifest.form {
            return Some(form.clone());
        }
        let candidate = self.dir.join("pages/settings.html");
        candidate
            .is_file()
            .then(|| "pages/settings.html".to_owned())
    }

    /// Cached icon handle if already loaded by `icon_texture(&mut self, ctx)`.
    pub(crate) fn cached_icon(&self) -> Option<&TextureHandle> {
        self.icon_texture.as_ref()
    }

    /// Decodes the plugin's `icon.png` (or system color-emoji glyph when `icon = "📡"` etc.)
    /// once and caches an `egui` texture for cards and activity-rail badges.
    pub(crate) fn icon_texture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        static PLUGIN_EMOJI: std::sync::OnceLock<Option<tiny_ui::fonts::ColorEmojiFont>> =
            std::sync::OnceLock::new();
        if !self.icon_checked {
            self.icon_checked = true;
            let rel = self.manifest.icon.as_deref().unwrap_or("icon.png");
            if crate::editor::fileops::confined(&self.dir, std::path::Path::new(rel)).is_ok()
                && let Ok(bytes) = std::fs::read(self.dir.join(rel))
                && bytes.len() <= 256 * 1024
                && let Some(decoded) = crate::terminal::image::decode_png_or_pnm(&bytes)
            {
                let size = [decoded.width as usize, decoded.height as usize];
                let image = ColorImage::from_rgba_unmultiplied(size, &decoded.rgba);
                self.icon_texture = Some(ctx.load_texture(
                    format!("plugin-icon-{}", self.id),
                    image,
                    TextureOptions::LINEAR,
                ));
            } else if let Some(ch) = self
                .manifest
                .icon
                .as_deref()
                .or_else(|| self.manifest.views.iter().find_map(|v| v.icon.as_deref()))
                .and_then(|s| s.chars().next())
                .filter(|&ch| tiny_ui::fonts::is_likely_emoji(ch))
                && let Some(decoded) = PLUGIN_EMOJI
                    .get_or_init(tiny_ui::fonts::ColorEmojiFont::open_system)
                    .as_ref()
                    .and_then(|font| font.glyph_png(ch))
                    .and_then(|png| crate::terminal::image::decode_png_or_pnm(&png))
            {
                let size = [decoded.width as usize, decoded.height as usize];
                let image = ColorImage::from_rgba_unmultiplied(size, &decoded.rgba);
                self.icon_texture = Some(ctx.load_texture(
                    format!("plugin-emoji-{}", self.id),
                    image,
                    TextureOptions::LINEAR,
                ));
            }
        }
        self.icon_texture.as_ref()
    }
}

impl Drop for LoadedPlugin {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}

/// Whether a running state and a rediscovered one agree: both enabled (a fault seen in this
/// window stays), or the same disabled/approval state.
fn same_standing(running: &PluginRuntimeState, discovered: &PluginRuntimeState) -> bool {
    use PluginRuntimeState::{Active, Disabled, Faulted, NeedsApproval, PendingTrigger};
    match discovered {
        PendingTrigger | Active => matches!(running, PendingTrigger | Active | Faulted(_)),
        Disabled => matches!(running, Disabled),
        NeedsApproval { .. } => matches!(running, NeedsApproval { .. }),
        Faulted(_) => matches!(running, Faulted(_)),
    }
}

/// "Highlighting for ex, exs · Language server elixir-ls": what a plugin adds as declarative data.
pub(super) fn data_summary(manifest: &PluginManifest) -> String {
    let extensions: Vec<&str> = manifest
        .languages
        .iter()
        .flat_map(|language| &language.extensions)
        .map(String::as_str)
        .collect();
    let servers: Vec<&str> = manifest
        .servers
        .iter()
        .map(|server| server.name.as_str())
        .collect();
    let mut parts = Vec::new();
    if !extensions.is_empty() {
        parts.push(format!("Highlighting for {}", extensions.join(", ")));
    }
    if !servers.is_empty() {
        parts.push(format!("Language server {}", servers.join(", ")));
    }
    if !manifest.snippets.is_empty() {
        parts.push(format!("{} snippets", manifest.snippets.len()));
    }
    if !manifest.adapters.is_empty() {
        parts.push(format!(
            "Debug adapters {}",
            manifest
                .adapters
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    parts.join(" · ")
}

impl App {
    /// Where plugins are loaded from: `plugins` in the editor's home, or `TINYEDITOR_PLUGINS`.
    pub(crate) fn plugins_dir(&self) -> PathBuf {
        tiny_core::app_env("PLUGINS").map_or_else(|| self.home.join("plugins"), PathBuf::from)
    }

    /// The host of one runtime instance: everything it sends reaches the UI thread tagged with
    /// `generation`, so a retired instance's messages are dropped.
    pub(super) fn build_app_host(
        &self,
        plugin_id: &str,
        generation: u64,
        dir: PathBuf,
        manifest: &PluginManifest,
        cancel: Arc<std::sync::atomic::AtomicBool>,
    ) -> AppHost {
        AppHost {
            plugin: plugin_id.to_owned(),
            dir: Some(dir),
            root: self.root.clone(),
            scratch_dir: self.home.join("run").join("net"),
            cancel,
            restricted: self.restricted,
            permissions: manifest.permissions.clone(),
            host_permissions: manifest.host_permissions.clone(),
            repo: self.repo.clone(),
            store: self.store.clone(),
            config: Arc::clone(&self.shared_config),
            ui: Arc::new(GuiPluginPort::new(
                tag_host_messages(plugin_id.to_owned(), generation, &self.tx, &self.ctx),
                self.ctx.clone(),
            )),
            unkeyed: 0,
        }
    }

    /// Retires active WASM plugin workers across a workspace switch so no worker retains an
    /// `AppHost` bound to the previous workspace's `root`, `restricted` flag, `repo`, or `tx`,
    /// then re-activates startup plugins against the newly installed workspace.
    pub(crate) fn rebind_plugins_for_workspace(&mut self) {
        for plugin in &mut self.plugins {
            let _ = plugin.retire();
            plugin.content.clear();
            plugin.view_nodes.clear();
        }
        if self.post_first_frame_done && !self.workspace_spec.is_empty() {
            self.activate_startup_plugins();
        }
    }

    /// Whether `generation` is the running instance of plugin `id`.
    pub(crate) fn is_current_plugin(&self, id: &str, generation: u64) -> bool {
        self.plugins
            .iter()
            .any(|p| p.id == id && p.generation == generation)
    }
}

/// A sender for a plugin host: a forwarding thread wraps each message in `Msg::PluginHost` with
/// the instance's generation. It ends when the host (and so the instance) is dropped.
fn tag_host_messages(
    plugin: String,
    generation: u64,
    ui_tx: &Sender<Msg>,
    ctx: &egui::Context,
) -> Sender<Msg> {
    let (tx, rx) = channel::<Msg>();
    let ui_tx = ui_tx.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for msg in rx {
            let tagged = Msg::PluginHost {
                plugin: plugin.clone(),
                generation,
                msg: Box::new(msg),
            };
            if ui_tx.send(tagged).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    tx
}
