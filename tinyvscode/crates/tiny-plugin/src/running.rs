//! Instantiated `wasmi` guest state (`HostState`, `Running`) with enforced linear-memory count
//! limits and pre-resolved `Memory` + `TypedFunc` handles so hot host/guest calls skip export
//! hash lookups and runtime signature checks.

use std::collections::VecDeque;

use anyhow::{Context, Result, anyhow, bail};
use wasmi::{Memory, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

use crate::linker::{shared_engine_and_linker, validate_wasm_imports};
use crate::{FUEL_PER_CALL, Host, MAX_MEMORY_BYTES, MAX_OUTPUT_BYTES, Permission};

pub(crate) type TwoSliceFn = TypedFunc<(i32, i32, i32, i32), i64>;
pub(crate) type OneSliceFn = TypedFunc<(i32, i32), i64>;

/// Which two-string guest export to invoke without string-lookup overhead.
#[derive(Clone, Copy)]
pub(crate) enum PairExport {
    Run,
    Event,
    On,
    AgentTool,
}

pub(crate) struct HostState {
    pub(crate) limits: StoreLimits,
    pub(crate) log: VecDeque<String>,
    pub(crate) host: Box<dyn Host>,
    pub(crate) permissions: Vec<Permission>,
    pub(crate) selection: Option<String>,
    /// Cached guest linear memory and `tiny_alloc` handle used by host imports (`give`/`take`).
    pub(crate) memory: Option<Memory>,
    pub(crate) alloc: Option<TypedFunc<i32, i32>>,
    /// Reusable scratch strings for `tiny.call(op, req_json)` to avoid per-call heap churn.
    pub(crate) scratch_op: String,
    pub(crate) scratch_req: String,
}

pub(crate) struct Running {
    pub(crate) store: Store<HostState>,
    pub(crate) memory: Memory,
    pub(crate) fn_alloc: Option<TypedFunc<i32, i32>>,
    pub(crate) fn_run: Option<TwoSliceFn>,
    pub(crate) fn_event: Option<TwoSliceFn>,
    pub(crate) fn_on: Option<TwoSliceFn>,
    pub(crate) fn_view: Option<OneSliceFn>,
    pub(crate) fn_agent_tool: Option<TwoSliceFn>,
}

pub(crate) fn wasm_error(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{err}")
}

impl Running {
    pub(crate) fn start(
        wasm: &[u8],
        permissions: &[Permission],
        host: Box<dyn Host>,
    ) -> Result<Self> {
        let module = validate_wasm_imports(wasm, permissions)?;
        let (engine, host_linker) = shared_engine_and_linker()?;
        let state = HostState {
            // Bound BOTH per-memory byte size AND total memories/instances so multi-memory Wasm
            // modules cannot multiply linear memory beyond `MAX_MEMORY_BYTES`.
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_MEMORY_BYTES)
                .memories(1)
                .tables(4)
                .instances(1)
                .build(),
            log: VecDeque::new(),
            host,
            permissions: permissions.to_vec(),
            selection: None,
            memory: None,
            alloc: None,
            scratch_op: String::with_capacity(32),
            scratch_req: String::with_capacity(256),
        };
        let mut store = Store::new(engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL_PER_CALL).map_err(wasm_error)?;
        let instance = host_linker
            .instantiate_and_start(&mut store, &module)
            .map_err(wasm_error)?;
        let memory = instance
            .get_export(&store, "memory")
            .and_then(wasmi::Extern::into_memory)
            .context("the plugin does not export `memory`")?;

        let fn_alloc = instance
            .get_typed_func::<i32, i32>(&store, "tiny_alloc")
            .ok();
        let fn_run = instance
            .get_typed_func::<(i32, i32, i32, i32), i64>(&store, "tiny_run")
            .ok();
        let fn_event = instance
            .get_typed_func::<(i32, i32, i32, i32), i64>(&store, "tiny_event")
            .ok();
        let fn_on = instance
            .get_typed_func::<(i32, i32, i32, i32), i64>(&store, "tiny_on")
            .ok();
        let fn_view = instance
            .get_typed_func::<(i32, i32), i64>(&store, "tiny_view")
            .ok();
        let fn_agent_tool = instance
            .get_typed_func::<(i32, i32, i32, i32), i64>(&store, "tiny_agent_tool")
            .ok();

        store.data_mut().memory = Some(memory);
        store.data_mut().alloc = fn_alloc;

        Ok(Self {
            store,
            memory,
            fn_alloc,
            fn_run,
            fn_event,
            fn_on,
            fn_view,
            fn_agent_tool,
        })
    }

    pub(crate) fn pair_func(&self, which: PairExport) -> Result<(TwoSliceFn, &'static str)> {
        let (opt, label) = match which {
            PairExport::Run => (self.fn_run, "tiny_run"),
            PairExport::Event => (self.fn_event, "tiny_event"),
            PairExport::On => (self.fn_on, "tiny_on"),
            PairExport::AgentTool => (self.fn_agent_tool, "tiny_agent_tool"),
        };
        opt.map(|f| (f, label))
            .ok_or_else(|| anyhow!("the plugin does not export `{label}`"))
    }

    pub(crate) fn write_string(&mut self, text: &str) -> Result<(i32, i32)> {
        let len = i32::try_from(text.len()).context("the text is too long for a plugin")?;
        let alloc = self
            .fn_alloc
            .ok_or_else(|| anyhow!("the plugin does not export `tiny_alloc`"))?;
        let ptr = alloc.call(&mut self.store, len).map_err(wasm_error)?;
        let offset = usize::try_from(ptr.cast_unsigned())
            .map_err(|_| anyhow!("`tiny_alloc` offset overflow"))?;
        self.memory
            .write(&mut self.store, offset, text.as_bytes())
            .map_err(|_| anyhow!("`tiny_alloc` returned a buffer outside the plugin's memory"))?;
        Ok((ptr, len))
    }

    pub(crate) fn read_packed(&self, packed: i64) -> Result<String> {
        if packed == -1 {
            bail!("the plugin returned an error sentinel (-1)");
        }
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
