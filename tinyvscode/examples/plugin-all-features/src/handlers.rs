//! Command, view-action, and MCP agent-tool handlers for `plugin-all-features`.

use crate::json::{extract_bool, extract_str, extract_str_array, extract_u64, json_escape};
use crate::{STATE, current_branch, host_call, list_files_paginated};

pub(crate) fn stamp_active_editor() -> String {
    let active = host_call("editor.active", "{}");
    let Some(path) = extract_str(&active, "path") else {
        return r#"{"ok":false,"text":"No active editor tab to stamp"}"#.to_owned();
    };
    let read_resp = host_call(
        "editor.read",
        &format!(r#"{{"path":"{}"}}"#, json_escape(&path)),
    );
    let Some(revision) = extract_u64(&read_resp, "revision") else {
        return r#"{"ok":false,"text":"Could not read active editor revision"}"#.to_owned();
    };
    let (prefix, auto_diag) = STATE.with_borrow(|st| (st.banner_prefix.clone(), st.auto_diag));
    let cfg_override = extract_str(
        &host_call("config.get", r#"{"key":"banner_prefix"}"#),
        "value",
    );
    let line = format!("{}\n", cfg_override.as_deref().unwrap_or(&prefix));
    let edit_req = format!(
        r#"{{"path":"{}","expected_revision":{revision},"start_char":0,"end_char":0,"replacement":"{}"}}"#,
        json_escape(&path),
        json_escape(&line)
    );
    let edit_resp = host_call("editor.apply_edit", &edit_req);
    if extract_bool(&edit_resp, "ok") != Some(true) {
        return format!(
            r#"{{"ok":false,"text":"Stamp refused: {}"}}"#,
            json_escape(&edit_resp)
        );
    }
    if auto_diag {
        let diag_req = format!(
            r#"{{"path":"{}","diagnostics":[{{"line":0,"col":0,"end_line":0,"end_col":{},"severity":"info","code":"WB001","message":"Stamped by Feature Lab Suite"}}]}}"#,
            json_escape(&path),
            line.trim_end().chars().count().max(1)
        );
        let _ = host_call("editor.set_diagnostics", &diag_req);
    }
    let _ = host_call(
        "ui.notify",
        &format!(
            r#"{{"key":"stamp","title":"Feature Lab","body":"Stamped {}","level":"info","buttons":[{{"id":"clear_diags","label":"Clear Diagnostics"}}]}}"#,
            json_escape(&path)
        ),
    );
    format!(r#"{{"ok":true,"text":"Stamped {}"}}"#, json_escape(&path))
}

pub(crate) fn handle_command(cmd: &str) -> String {
    match cmd {
        "all-features.copy_sample" | "all-features.replace_selection" => {
            r#"{"text":"feature sample { enabled = true }"}"#.to_owned()
        }
        "all-features.probe" => crate::probes::run(),
        "all-features.show" => host_call("ui.open_panel", r#"{"view":"all-features.inspector"}"#),
        "all-features.stamp_header" => stamp_active_editor(),
        "all-features.clear_diagnostics" => {
            let _ = host_call("editor.clear_diagnostics", "{}");
            r#"{"ok":true,"text":"Cleared Feature Lab diagnostics"}"#.to_owned()
        }
        "all-features.open_form" => {
            let _ = host_call(
                "ui.open_form",
                r#"{"path":"pages/settings.html","title":"Feature Lab Preferences"}"#,
            );
            r#"{"ok":true,"text":"Opened Feature Lab Preferences"}"#.to_owned()
        }
        "all-features.propose_check" => {
            let _ = host_call("terminal.propose", r#"{"command":"git status --short"}"#);
            r#"{"ok":true,"text":"Proposed terminal check"}"#.to_owned()
        }
        _ => r#"{"ok":false,"text":"Unknown command"}"#.to_owned(),
    }
}

pub(crate) fn handle_view_action(payload: &str) {
    let id = extract_str(payload, "id").unwrap_or_default();
    match id.as_str() {
        "open_inspector" => {
            let _ = host_call("ui.open_panel", r#"{"view":"all-features.inspector"}"#);
        }
        "open_prefs" => {
            let _ = host_call(
                "ui.open_form",
                r#"{"path":"pages/settings.html","title":"Feature Lab Preferences"}"#,
            );
        }
        "stamp_now" => {
            let _ = stamp_active_editor();
        }
        "clear_note" => {
            STATE.with_borrow_mut(|st| st.note.clear());
            let _ = host_call("storage.delete", r#"{"scope":"workspace","key":"note"}"#);
        }
        "reset_events" => {
            STATE.with_borrow_mut(|st| {
                st.total_events = 0;
                st.counts.clear();
                st.recent_events.clear();
            });
        }
        "auto_stamp_diag" => {
            if let Some(v) = extract_bool(payload, "value") {
                STATE.with_borrow_mut(|st| st.auto_diag = v);
            }
        }
        "profile" => {
            if let Some(v) = extract_str(payload, "value") {
                let _ = host_call(
                    "storage.set",
                    &format!(
                        r#"{{"scope":"global","key":"profile","value":"{}"}}"#,
                        json_escape(&v)
                    ),
                );
                STATE.with_borrow_mut(|st| st.profile = v);
            }
        }
        "note" => {
            if let Some(v) = extract_str(payload, "value") {
                let _ = host_call(
                    "storage.set",
                    &format!(
                        r#"{{"scope":"workspace","key":"note","value":"{}"}}"#,
                        json_escape(&v)
                    ),
                );
                STATE.with_borrow_mut(|st| st.note = v);
            }
        }
        _ => {}
    }
    let _ = host_call("ui.refresh_view", "{}");
}

pub(crate) fn handle_agent_tool(payload: &str) -> String {
    let name = extract_str(payload, "name").unwrap_or_default();
    if name == "record_note" {
        let note = extract_str(payload, "note").unwrap_or_default();
        let _ = host_call(
            "storage.set",
            &format!(
                r#"{{"scope":"workspace","key":"note","value":"{}"}}"#,
                json_escape(&note)
            ),
        );
        STATE.with_borrow_mut(|st| st.note = note.clone());
        let _ = host_call("ui.refresh_view", "{}");
        return format!(r#"{{"ok":true,"saved_note":"{}"}}"#, json_escape(&note));
    }
    let prefix = extract_str(payload, "prefix").unwrap_or_default();
    let (file_count, _) = list_files_paginated(&prefix);
    let branch = current_branch();
    let ws_keys = extract_str_array(
        &host_call("storage.list", r#"{"scope":"workspace","prefix":""}"#),
        "keys",
    );
    let g_keys = extract_str_array(
        &host_call("storage.list", r#"{"scope":"global","prefix":""}"#),
        "keys",
    );
    let cfg_val = extract_str(
        &host_call("config.get", r#"{"key":"banner_prefix"}"#),
        "value",
    )
    .unwrap_or_default();
    STATE.with_borrow(|st| {
        let counts_json: Vec<String> = st
            .counts
            .iter()
            .map(|(k, v)| format!(r#""{}":{v}"#, json_escape(k)))
            .collect();
        format!(
            r#"{{"ok":true,"files":{file_count},"branch":"{}","active_path":"{}","profile":"{}","banner_prefix":"{}","config_banner_prefix":"{}","note":"{}","workspace_keys":{},"global_keys":{},"total_events":{},"event_counts":{{{}}}}}"#,
            json_escape(&branch),
            json_escape(&st.active_path),
            json_escape(&st.profile),
            json_escape(&st.banner_prefix),
            json_escape(&cfg_val),
            json_escape(&st.note),
            ws_keys.len(),
            g_keys.len(),
            st.total_events,
            counts_json.join(",")
        )
    })
}
