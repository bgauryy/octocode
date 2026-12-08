//! Full-surface `manifest_version = 1` showcase plugin: Workbench Suite.
//!
//! Exercises scoped storage (`global` + `workspace`), `config.get`, paginated `fs.list`,
//! revision-checked `editor.apply_edit`, inline `editor.set_diagnostics` / `clear_diagnostics`,
//! `ui.notify` / `ui.open_form` / `ui.open_panel` / `ui.refresh_view`, `terminal.propose`,
//! Left Rail + Right Panel + Bottom Panel `ViewNode` widgets, 2 Footer status items,
//! CSP-locked HTML form submission, all 16 named `[[on]]` events, and MCP agent tools.

mod handlers;
mod json;
mod views;

use std::collections::{BTreeMap, VecDeque};

use handlers::{handle_agent_tool, handle_command, handle_view_action};
use json::{extract_bool, extract_str, extract_str_array, json_escape};

#[link(wasm_import_module = "tiny")]
unsafe extern "C" {
    fn call(op_ptr: *const u8, op_len: usize, req_ptr: *const u8, req_len: usize) -> i64;
}

pub(crate) struct State {
    pub(crate) hydrated: bool,
    pub(crate) profile: String,
    pub(crate) banner_prefix: String,
    pub(crate) note: String,
    pub(crate) auto_diag: bool,
    pub(crate) active_path: String,
    pub(crate) total_events: u64,
    pub(crate) counts: BTreeMap<String, u64>,
    pub(crate) recent_events: VecDeque<(String, String)>,
}

impl State {
    const fn new() -> Self {
        Self {
            hydrated: false,
            profile: String::new(),
            banner_prefix: String::new(),
            note: String::new(),
            auto_diag: true,
            active_path: String::new(),
            total_events: 0,
            counts: BTreeMap::new(),
            recent_events: VecDeque::new(),
        }
    }
}

thread_local! {
    static REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    pub(crate) static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State::new()) };
}

fn give(text: String) -> i64 {
    REPLY.with_borrow_mut(|reply| {
        *reply = text.into_bytes();
        ((reply.as_ptr() as i64) << 32) | reply.len() as i64
    })
}

unsafe fn take_str(ptr: i32, len: i32) -> String {
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);
    let bytes = unsafe { Box::from_raw(raw) }.into_vec();
    String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

pub(crate) fn host_call(op: &str, req_json: &str) -> String {
    let packed = unsafe { call(op.as_ptr(), op.len(), req_json.as_ptr(), req_json.len()) };
    if packed == -1 {
        return String::from(r#"{"ok":false,"error":{"code":"host_error","message":"-1"}}"#);
    }
    if packed == 0 {
        return String::new();
    }
    let packed_u64 = packed as u64;
    unsafe { take_str((packed_u64 >> 32) as i32, packed_u64 as u32 as i32) }
}

#[unsafe(no_mangle)]
pub extern "C" fn tiny_alloc(len: i32) -> i32 {
    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32
}

fn ensure_hydrated() {
    STATE.with_borrow_mut(|st| {
        if st.hydrated {
            return;
        }
        st.hydrated = true;
        st.profile = extract_str(
            &host_call("storage.get", r#"{"scope":"global","key":"profile"}"#),
            "value",
        )
        .unwrap_or_else(|| "balanced".to_owned());
        st.banner_prefix = extract_str(
            &host_call("storage.get", r#"{"scope":"global","key":"banner_prefix"}"#),
            "value",
        )
        .unwrap_or_else(|| "// Managed by Workbench".to_owned());
        st.note = extract_str(
            &host_call("storage.get", r#"{"scope":"workspace","key":"note"}"#),
            "value",
        )
        .unwrap_or_default();
        let _ = host_call("log", r#"{"message":"workbench hydrated"}"#);
    });
}

pub(crate) fn list_files_paginated(prefix: &str) -> (usize, Vec<String>) {
    let mut total = 0usize;
    let mut sample = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..32 {
        let req = match &after {
            Some(cur) => format!(
                r#"{{"prefix":"{}","after":"{}","limit":5000}}"#,
                json_escape(prefix),
                json_escape(cur)
            ),
            None => format!(r#"{{"prefix":"{}","limit":5000}}"#, json_escape(prefix)),
        };
        let resp = host_call("fs.list", &req);
        let page = extract_str_array(&resp, "files");
        total += page.len();
        for f in page {
            if sample.len() < 6 {
                sample.push(f);
            }
        }
        if extract_bool(&resp, "truncated") == Some(true) {
            after = extract_str(&resp, "next_after");
            if after.is_none() {
                break;
            }
        } else {
            break;
        }
    }
    (total, sample)
}

pub(crate) fn current_branch() -> String {
    extract_str(&host_call("git.status", "{}"), "branch").unwrap_or_default()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_view(id_ptr: i32, id_len: i32) -> i64 {
    let view_id = unsafe { take_str(id_ptr, id_len) };
    ensure_hydrated();
    let out = match view_id.as_str() {
        "workbench.status_left" => {
            let branch = current_branch();
            STATE.with_borrow(|st| views::render_status_left(st, &branch))
        }
        "workbench.status_right" => STATE.with_borrow(views::render_status_right),
        "workbench.rail" => {
            let (count, _) = list_files_paginated("");
            let branch = current_branch();
            STATE.with_borrow(|st| views::render_rail(st, count, &branch))
        }
        "workbench.events" => STATE.with_borrow(views::render_events),
        _ => {
            let (count, sample) = list_files_paginated("");
            let cfg = extract_str(
                &host_call("config.get", r#"{"key":"banner_prefix"}"#),
                "value",
            );
            STATE.with_borrow(|st| views::render_inspector(st, count, &sample, cfg.as_deref()))
        }
    };
    give(out)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_event(
    kind_ptr: i32,
    kind_len: i32,
    json_ptr: i32,
    json_len: i32,
) -> i64 {
    let (kind, payload) = unsafe { (take_str(kind_ptr, kind_len), take_str(json_ptr, json_len)) };
    ensure_hydrated();
    if kind == "command:run" {
        let cmd = extract_str(&payload, "command").unwrap_or_default();
        return give(handle_command(&cmd));
    }
    if kind == "agent:tool" {
        return give(handle_agent_tool(&payload));
    }
    let detail = extract_str(&payload, "path")
        .or_else(|| extract_str(&payload, "branch"))
        .or_else(|| extract_str(&payload, "command"))
        .or_else(|| extract_str(&payload, "tool"))
        .or_else(|| extract_str(&payload, "id"))
        .or_else(|| extract_str(&payload, "form"))
        .or_else(|| extract_str(&payload, "button"))
        .unwrap_or_else(|| "ok".to_owned());
    STATE.with_borrow_mut(|st| {
        if kind == "editor:active-changed"
            && let Some(p) = extract_str(&payload, "path")
        {
            st.active_path = p;
        }
        st.total_events += 1;
        *st.counts.entry(kind.clone()).or_insert(0) += 1;
        if st.recent_events.len() >= 32 {
            st.recent_events.pop_front();
        }
        st.recent_events.push_back((kind.clone(), detail));
    });
    if kind == "ui:view-action" {
        handle_view_action(&payload);
    } else if kind == "ui:form-submitted" {
        if let Some(prefix) = extract_str(&payload, "banner_prefix") {
            let _ = host_call(
                "storage.set",
                &format!(
                    r#"{{"scope":"global","key":"banner_prefix","value":"{}"}}"#,
                    json_escape(&prefix)
                ),
            );
            STATE.with_borrow_mut(|st| st.banner_prefix = prefix);
        }
        if let Some(profile) = extract_str(&payload, "profile") {
            let _ = host_call(
                "storage.set",
                &format!(
                    r#"{{"scope":"global","key":"profile","value":"{}"}}"#,
                    json_escape(&profile)
                ),
            );
            STATE.with_borrow_mut(|st| st.profile = profile);
        }
        let _ = host_call("ui.refresh_view", "{}");
    } else if kind == "ui:notification"
        && extract_str(&payload, "button").as_deref() == Some("clear_diags")
    {
        let _ = host_call("editor.clear_diagnostics", "{}");
    }
    let _ = host_call("ui.refresh_view", r#"{"view":"workbench.events"}"#);
    give(r#"{"ok":true}"#.to_owned())
}
