//! `wasmi` sandbox instance lifecycle and [`Plugin`] execution methods.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::json;
use wasmi::{Instance, Memory, Store, StoreLimits, StoreLimitsBuilder, WasmParams};

use crate::data::{LanguageDecl, ServerDecl};
use crate::linker::{linker, validate_wasm_imports};
use crate::manifest::PluginManifest;
use crate::view::{ViewNode, parse_view_nodes};
use crate::{
    FUEL_PER_CALL, Host, LANGUAGE_API, MAX_MANIFEST_BYTES, MAX_MEMORY_BYTES, MAX_OUTPUT_BYTES,
    NOTIFICATION, NoHost, Permission, PluginCommand, PluginMenu, PluginView, STATUS_CHANGED,
    ViewItem, parse_view,
};

pub(crate) struct HostState {
    pub(crate) limits: StoreLimits,
    pub(crate) log: VecDeque<String>,
    pub(crate) host: Box<dyn Host>,
    pub(crate) permissions: Vec<Permission>,
    pub(crate) selection: Option<String>,
}

pub(crate) struct Running {
    store: Store<HostState>,
    instance: Instance,
    memory: Memory,
}

/// Loaded plugin instance (`manifest_version = 1` or legacy `api = 2..4`), compiling `plugin.wasm` lazily.
pub struct Plugin {
    manifest: PluginManifest,
    views: Vec<PluginView>,
    status: Vec<PluginView>,
    wants_status: bool,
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

pub(crate) fn wasm_error(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{err}")
}

fn read_bounded(path: &Path, limit: u64, what: &str) -> Result<Vec<u8>> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("could not read {}", path.display()))?
        .len();
    if size > limit {
        bail!(
            "{} is {size} bytes; a {what} may be at most {limit} bytes",
            path.display()
        );
    }
    std::fs::read(path).with_context(|| format!("could not read {}", path.display()))
}

impl Running {
    fn start(wasm: &[u8], permissions: &[Permission], host: Box<dyn Host>) -> Result<Self> {
        let (engine, module) = validate_wasm_imports(wasm, permissions)?;
        let state = HostState {
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_MEMORY_BYTES)
                .build(),
            log: VecDeque::new(),
            host,
            permissions: permissions.to_vec(),
            selection: None,
        };
        let mut store = Store::new(&engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL_PER_CALL).map_err(wasm_error)?;
        let instance = linker(&engine)?
            .instantiate_and_start(&mut store, &module)
            .map_err(wasm_error)?;
        let memory = instance
            .get_export(&store, "memory")
            .and_then(wasmi::Extern::into_memory)
            .context("the plugin does not export `memory`")?;
        Ok(Self {
            store,
            instance,
            memory,
        })
    }

    fn write_string(&mut self, text: &str) -> Result<(i32, i32)> {
        let len = i32::try_from(text.len()).context("the text is too long for a plugin")?;
        let alloc = self
            .instance
            .get_typed_func::<i32, i32>(&self.store, "tiny_alloc")
            .map_err(|_| anyhow!("the plugin does not export `tiny_alloc`"))?;
        let ptr = alloc.call(&mut self.store, len).map_err(wasm_error)?;
        let offset = usize::try_from(ptr.cast_unsigned())
            .map_err(|_| anyhow!("`tiny_alloc` offset overflow"))?;
        self.memory
            .write(&mut self.store, offset, text.as_bytes())
            .map_err(|_| anyhow!("`tiny_alloc` returned a buffer outside the plugin's memory"))?;
        Ok((ptr, len))
    }

    fn read_packed(&self, packed: i64) -> Result<String> {
        let packed_u64 = packed.cast_unsigned();
        let len_u32 = u32::try_from(packed_u64 & 0xffff_ffff).unwrap_or(u32::MAX);
        let len = usize::try_from(len_u32).unwrap_or(usize::MAX);
        if len > MAX_OUTPUT_BYTES {
            bail!("the plugin returned {len} bytes; the limit is {MAX_OUTPUT_BYTES}");
        }
        let offset = usize::try_from(packed_u64 >> 32).unwrap_or(usize::MAX);
        let end = offset
            .checked_add(len)
            .ok_or_else(|| anyhow!("the plugin returned a string outside its memory"))?;
        let slice = self
            .memory
            .data(&self.store)
            .get(offset..end)
            .ok_or_else(|| anyhow!("the plugin returned a string outside its memory"))?;
        Ok(String::from_utf8_lossy(slice).into_owned())
    }
}

impl Plugin {
    pub fn from_folder(dir: &Path, host: Box<dyn Host>) -> Result<Self> {
        let manifest_path = dir.join("plugin.toml");
        let bytes = read_bounded(&manifest_path, MAX_MANIFEST_BYTES, "plugin manifest")?;
        let text = String::from_utf8(bytes)
            .with_context(|| format!("{} is not UTF-8 text", manifest_path.display()))?;
        let dir_hint = dir.file_name().and_then(|s| s.to_str());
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
        let wants_status =
            manifest.wants_event(STATUS_CHANGED) || manifest.wants_event("git:status-changed");
        let wants_notifications =
            manifest.wants_event(NOTIFICATION) || manifest.wants_event("ui:notification");
        let views = manifest.legacy_views();
        let status = manifest.legacy_status();
        Ok(Self {
            manifest,
            views,
            status,
            wants_status,
            wants_notifications,
            path: if has_module { module } else { dir.to_owned() },
            has_module,
            fuel_per_call: FUEL_PER_CALL,
            host: Some(host),
            running: None,
        })
    }

    /// Validates `plugin.wasm` bytecode and imports ahead of time (used during package staging).
    pub fn validate_module_imports(&self) -> Result<()> {
        if !self.has_module {
            return Ok(());
        }
        let max_bytes = u64::try_from(MAX_MEMORY_BYTES).unwrap_or(u64::MAX);
        let wasm = read_bounded(&self.path, max_bytes, "plugin module")?;
        validate_wasm_imports(&wasm, &self.manifest.permissions)?;
        Ok(())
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

    pub fn status_items(&self) -> &[PluginView] {
        &self.status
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

    pub fn servers(&self) -> &[ServerDecl] {
        &self.manifest.servers
    }

    pub fn has_module(&self) -> bool {
        self.has_module
    }

    pub fn wants_status_changes(&self) -> bool {
        self.wants_status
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

    fn has_export(&mut self, name: &str) -> Result<bool> {
        let running = self.running()?;
        Ok(running.instance.get_export(&running.store, name).is_some())
    }

    fn call<P: WasmParams>(
        &mut self,
        export: &str,
        texts: &[&str],
        params: impl FnOnce(&[(i32, i32)]) -> P,
    ) -> Result<String> {
        let (fuel, name) = (self.fuel_per_call, self.manifest.name.clone());
        let running = self.running()?;
        running.store.set_fuel(fuel).map_err(wasm_error)?;
        // Look the export up before allocating its inputs: the guest frees an input buffer only
        // when the export runs, so inputs written for a missing export would stay allocated.
        let func = running
            .instance
            .get_typed_func::<P, i64>(&running.store, export)
            .map_err(|_| anyhow!("the plugin does not export `{export}`"))?;
        let written = texts
            .iter()
            .map(|text| running.write_string(text))
            .collect::<Result<Vec<_>>>()?;
        let packed = func
            .call(&mut running.store, params(&written))
            .map_err(|err| anyhow!("plugin `{name}` failed: {err}"))?;
        running.read_packed(packed)
    }

    pub fn run(&mut self, command: &str, context: &str) -> Result<String> {
        if self.has_export("tiny_run")? {
            return self.call("tiny_run", &[command, context], |at| {
                (at[0].0, at[0].1, at[1].0, at[1].1)
            });
        }
        let payload = json!({ "command": command, "context": context }).to_string();
        let raw = self.call("tiny_event", &["command:run", &payload], |at| {
            (at[0].0, at[0].1, at[1].0, at[1].1)
        })?;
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
        Ok(parse_view(&self.call("tiny_view", &[id], |at| at[0])?))
    }

    pub fn view_nodes(&mut self, id: &str) -> Result<Vec<ViewNode>> {
        Ok(parse_view_nodes(
            &self.call("tiny_view", &[id], |at| at[0])?,
        ))
    }

    pub fn event(&mut self, kind: &str, payload_json: &str) -> Result<String> {
        let export = if self.has_export("tiny_event")? {
            "tiny_event"
        } else {
            "tiny_on"
        };
        self.call(export, &[kind, payload_json], |at| {
            (at[0].0, at[0].1, at[1].0, at[1].1)
        })
    }

    pub fn agent_tool(&mut self, tool_name: &str, arguments: &serde_json::Value) -> Result<String> {
        if self.has_export("tiny_agent_tool")? {
            let args_json = arguments.to_string();
            return self.call("tiny_agent_tool", &[tool_name, &args_json], |at| {
                (at[0].0, at[0].1, at[1].0, at[1].1)
            });
        }
        let payload = json!({ "name": tool_name, "arguments": arguments }).to_string();
        self.event("agent:tool", &payload)
    }

    pub fn notification(&mut self, key: &str, button: &str) -> Result<String> {
        if !self.wants_notifications {
            return Ok(String::new());
        }
        if self.manifest.manifest_version.is_some() && self.has_export("tiny_event")? {
            let payload = json!({ "key": key, "button": button }).to_string();
            return self.event("ui:notification", &payload);
        }
        let context = format!("key={key}\nbutton={button}");
        self.call("tiny_on", &[NOTIFICATION, &context], |at| {
            (at[0].0, at[0].1, at[1].0, at[1].1)
        })
    }
}
