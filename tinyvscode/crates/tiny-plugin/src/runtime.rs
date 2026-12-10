//! [`Plugin`] manifest loading and cached `wasmi` execution entrypoints.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::json;

use crate::data::{LanguageDecl, ServerDecl, SnippetDecl};
use crate::manifest::PluginManifest;
pub(crate) use crate::running::wasm_error;
use crate::running::{PairExport, Running};
use crate::view::{ViewNode, parse_view_nodes};
use crate::wasm_check::validate_wasm_contract;
use crate::{
    FUEL_PER_CALL, Host, LANGUAGE_API, MAX_MANIFEST_BYTES, MAX_MEMORY_BYTES, NOTIFICATION, NoHost,
    Permission, PluginCommand, PluginMenu, PluginView, ViewItem, parse_view,
};

/// Loaded plugin instance (`manifest_version = 1` or legacy `api = 2..4`), compiling `plugin.wasm` lazily.
pub struct Plugin {
    manifest: PluginManifest,
    views: Vec<PluginView>,
    wants_notifications: bool,
    path: PathBuf,
    has_module: bool,
    pub(crate) fuel_per_call: u64,
    host: Option<Box<dyn Host>>,
    pub(crate) running: Option<Running>,
}

impl std::fmt::Debug for Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugin")
            .field("id", &self.manifest.id)
            .field("name", &self.manifest.name)
            .field("commands", &self.manifest.commands)
            .field("views", &self.views)
            .field("languages", &self.manifest.languages.len())
            .field("servers", &self.manifest.servers.len())
            .field("permissions", &self.manifest.permissions)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

fn read_bounded(path: &Path, limit: u64, what: &str) -> Result<Vec<u8>> {
    let file =
        std::fs::File::open(path).with_context(|| format!("could not read {}", path.display()))?;
    if file.metadata()?.len() > limit {
        bail!("{}: a {what} may be at most {limit} bytes", path.display());
    }
    read_stream_bounded(file, limit, what)
        .map_err(|error| anyhow!("could not read {}: {error}", path.display()))
}

/// Bound the actual read, including files that grow after opening.
pub(crate) fn read_stream_bounded(reader: impl Read, limit: u64, what: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("a {what} may be at most {limit} bytes");
    }
    Ok(bytes)
}

impl Plugin {
    pub fn from_folder(dir: &Path, host: Box<dyn Host>) -> Result<Self> {
        let dir_hint = dir.file_name().and_then(|s| s.to_str());
        Self::from_folder_named(dir, dir_hint, host)
    }

    /// A package being installed, in a staging folder whose name says nothing: a manifest
    /// without an id (interface 2 to 4) takes it from its `name`, not from that folder.
    pub fn from_staged(dir: &Path, host: Box<dyn Host>) -> Result<Self> {
        Self::from_folder_named(dir, None, host)
    }

    fn from_folder_named(dir: &Path, dir_hint: Option<&str>, host: Box<dyn Host>) -> Result<Self> {
        let manifest_path = dir.join("plugin.toml");
        let bytes = read_bounded(&manifest_path, MAX_MANIFEST_BYTES, "plugin manifest")?;
        let text = String::from_utf8(bytes)
            .with_context(|| format!("{} is not UTF-8 text", manifest_path.display()))?;
        let manifest = PluginManifest::parse_any(&text, dir_hint)
            .with_context(|| format!("{} is not a valid manifest", manifest_path.display()))?;
        let module = dir.join("plugin.wasm");
        let has_module = module.is_file();
        if !has_module {
            let needs = manifest.module_entries();
            if !needs.is_empty() {
                bail!(
                    "{} is missing; the manifest declares {}, which run in WebAssembly",
                    module.display(),
                    needs.join(", ")
                );
            }
            if let Some(api) = manifest.legacy_api
                && api < LANGUAGE_API
            {
                bail!(
                    "{} is missing; a plugin without one needs `api = {LANGUAGE_API}`",
                    module.display()
                );
            }
        }
        let wants_notifications =
            manifest.wants_event(NOTIFICATION) || manifest.wants_event("ui:notification");
        let views = manifest.normalized_views();
        Ok(Self {
            manifest,
            views,
            wants_notifications,
            path: if has_module { module } else { dir.to_owned() },
            has_module,
            fuel_per_call: FUEL_PER_CALL,
            host: Some(host),
            running: None,
        })
    }

    /// Validates `plugin.wasm` bytecode, imports, `memory`, `tiny_alloc`, and required exports.
    pub fn validate_module_imports(&self) -> Result<()> {
        if !self.has_module {
            return Ok(());
        }
        let max_bytes = u64::try_from(MAX_MEMORY_BYTES).unwrap_or(u64::MAX);
        let wasm = read_bounded(&self.path, max_bytes, "plugin module")?;
        validate_wasm_contract(&wasm, &self.manifest)
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub fn commands(&self) -> &[PluginCommand] {
        &self.manifest.commands
    }

    pub fn views(&self) -> &[PluginView] {
        &self.views
    }

    pub fn menus(&self) -> &[PluginMenu] {
        &self.manifest.menus
    }

    pub fn permissions(&self) -> &[Permission] {
        &self.manifest.permissions
    }

    pub fn languages(&self) -> &[LanguageDecl] {
        &self.manifest.languages
    }

    pub fn snippets(&self) -> &[SnippetDecl] {
        &self.manifest.snippets
    }

    pub fn servers(&self) -> &[ServerDecl] {
        &self.manifest.servers
    }

    pub fn has_module(&self) -> bool {
        self.has_module
    }

    pub fn wants_notifications(&self) -> bool {
        self.wants_notifications
    }

    pub fn take_log(&mut self) -> Vec<String> {
        self.running
            .as_mut()
            .map(|r| Vec::from(std::mem::take(&mut r.store.data_mut().log)))
            .unwrap_or_default()
    }

    /// Committed guest linear memory in 64 KiB pages; `None` before the module first runs.
    #[cfg(test)]
    pub(crate) fn memory_pages(&self) -> Option<u64> {
        self.running.as_ref().map(|r| r.memory.size(&r.store))
    }

    fn running(&mut self) -> Result<&mut Running> {
        if !self.has_module {
            bail!(
                "plugin `{}` has no WebAssembly module: it declares only data",
                self.manifest.name
            );
        }
        if self.running.is_none() {
            let max_bytes = u64::try_from(MAX_MEMORY_BYTES).unwrap_or(u64::MAX);
            let wasm = read_bounded(&self.path, max_bytes, "plugin module")?;
            let host = self.host.take().unwrap_or_else(|| Box::new(NoHost));
            let started = Running::start(&wasm, &self.manifest.permissions, host)
                .with_context(|| format!("plugin `{}` did not load", self.manifest.name))?;
            self.running = Some(started);
        }
        self.running
            .as_mut()
            .context("the plugin module is not loaded")
    }

    fn call_pair(&mut self, which: PairExport, a: &str, b: &str) -> Result<String> {
        let (fuel, name) = (self.fuel_per_call, self.manifest.name.clone());
        let running = self.running()?;
        running.store.set_fuel(fuel).map_err(wasm_error)?;
        // Resolve the cached typed export before writing guest buffers so missing exports never
        // leak uncollected guest allocations.
        let (func, _) = running.pair_func(which)?;
        let (a_ptr, a_len) = running.write_string(a)?;
        let (b_ptr, b_len) = running.write_string(b)?;
        let packed = func
            .call(&mut running.store, (a_ptr, a_len, b_ptr, b_len))
            .map_err(|err| anyhow!("plugin `{name}` failed: {err}"))?;
        running.read_packed(packed)
    }

    fn call_view_raw(&mut self, id: &str) -> Result<String> {
        let (fuel, name) = (self.fuel_per_call, self.manifest.name.clone());
        let running = self.running()?;
        running.store.set_fuel(fuel).map_err(wasm_error)?;
        let func = running
            .fn_view
            .ok_or_else(|| anyhow!("the plugin does not export `tiny_view`"))?;
        let (ptr, len) = running.write_string(id)?;
        let packed = func
            .call(&mut running.store, (ptr, len))
            .map_err(|err| anyhow!("plugin `{name}` failed: {err}"))?;
        running.read_packed(packed)
    }

    pub fn run(&mut self, command: &str, context: &str) -> Result<String> {
        if self.running()?.fn_run.is_some() {
            return self.call_pair(PairExport::Run, command, context);
        }
        let payload = json!({ "command": command, "context": context }).to_string();
        let raw = self.call_pair(PairExport::Event, "command:run", &payload)?;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
            && let Some(text) = val
                .get("text")
                .or_else(|| val.get("output"))
                .and_then(serde_json::Value::as_str)
        {
            return Ok(text.to_owned());
        }
        Ok(raw)
    }

    pub fn run_on(
        &mut self,
        command: &str,
        context: &str,
        selection: Option<&str>,
    ) -> Result<String> {
        self.running()?.store.data_mut().selection = selection.map(str::to_owned);
        let result = self.run(command, context);
        if let Some(running) = &mut self.running {
            running.store.data_mut().selection = None;
        }
        result
    }

    pub fn view(&mut self, id: &str) -> Result<Vec<ViewItem>> {
        Ok(parse_view(&self.call_view_raw(id)?))
    }

    pub fn view_nodes(&mut self, id: &str) -> Result<Vec<ViewNode>> {
        Ok(parse_view_nodes(&self.call_view_raw(id)?))
    }

    pub fn event(&mut self, kind: &str, payload_json: &str) -> Result<String> {
        let which = if self.running()?.fn_event.is_some() {
            PairExport::Event
        } else {
            PairExport::On
        };
        self.call_pair(which, kind, payload_json)
    }

    pub fn agent_tool(&mut self, tool_name: &str, arguments: &serde_json::Value) -> Result<String> {
        if self.running()?.fn_agent_tool.is_some() {
            let args_json = arguments.to_string();
            return self.call_pair(PairExport::AgentTool, tool_name, &args_json);
        }
        let payload = json!({ "name": tool_name, "arguments": arguments }).to_string();
        self.event("agent:tool", &payload)
    }

    pub fn notification(&mut self, key: &str, button: &str) -> Result<String> {
        if !self.wants_notifications {
            return Ok(String::new());
        }
        if self.manifest.manifest_version.is_some() && self.running()?.fn_event.is_some() {
            let payload = json!({ "key": key, "button": button }).to_string();
            return self.event("ui:notification", &payload);
        }
        let context = format!("key={key}\nbutton={button}");
        self.call_pair(PairExport::On, NOTIFICATION, &context)
    }
}
