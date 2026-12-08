//! Showcase `manifest_version = 1` plugin: Workspace Radar.
//!
//! Uses the unified `tiny.call(op_ptr, op_len, json_ptr, json_len) -> i64` host ABI to scan
//! modified files for `TODO`, `FIXME`, and `SAFETY` markers, publish inline diagnostics, render
//! structured `ViewNode[]` widgets in the Left Rail and Right Panel, open a CSP-sandboxed HTML
//! configuration form, and answer `plugin__radar__scan_markers` `MCP` agent calls.

#[link(wasm_import_module = "tiny")]
unsafe extern "C" {
    fn call(op_ptr: *const u8, op_len: usize, req_ptr: *const u8, req_len: usize) -> i64;
}

thread_local! {
    /// The reply of the latest export call. The host copies it as soon as the call returns, and
    /// the next call replaces it, so one buffer is reused instead of one leaked per call.
    static REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Complementary view handoff (`radar.panel` <-> `radar.status`) so a paired refresh scans
    /// files and publishes diagnostics once while a subsequent update always rescans fresh state.
    static PAIRED_VIEW: std::cell::RefCell<Option<PairedScan>> = const { std::cell::RefCell::new(None) };
}

struct PairedScan {
    for_view: &'static str,
    hits: Vec<Hit>,
    filter: String,
    emit_diags: bool,
}

/// Packs `text` for the host as `(ptr << 32) | len`. The bytes stay in [`REPLY`], valid until
/// the next export call.
fn give(text: String) -> i64 {
    REPLY.with_borrow_mut(|reply| {
        *reply = text.into_bytes();
        ((reply.as_ptr() as i64) << 32) | reply.len() as i64
    })
}

/// Takes back (and frees) a buffer the host filled through `tiny_alloc`, moving valid UTF-8
/// without copying and falling back lossily otherwise.
///
/// # Safety
/// Pointer and length come from the host via `tiny_alloc`.
unsafe fn take_str(ptr: i32, len: i32) -> String {
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);
    let bytes = unsafe { Box::from_raw(raw) }.into_vec();
    String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

fn host_call(op: &str, req_json: &str) -> String {
    let packed = unsafe { call(op.as_ptr(), op.len(), req_json.as_ptr(), req_json.len()) };
    if packed < 0 {
        return String::from("{\"ok\":false}");
    }
    let packed = packed as u64;
    let (ptr, len) = ((packed >> 32) as i32, packed as u32 as i32);
    unsafe { take_str(ptr, len) }
}

/// A zeroed input buffer of exactly `len` bytes for the host to fill. The export that receives
/// it takes it back (`take_str`), which frees it.
#[unsafe(no_mangle)]
pub extern "C" fn tiny_alloc(len: i32) -> i32 {
    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32
}

#[derive(Clone)]
struct Hit {
    path: String,
    line: usize,
    tag: &'static str,
    text: String,
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Extracts all `"key":"..."` values from a JSON envelope without pulling in `serde`.
fn extract_json_strings(haystack: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\":\"");
    let mut out = Vec::new();
    let mut rest = haystack;
    while let Some(pos) = rest.find(&needle) {
        rest = &rest[pos + needle.len()..];
        let mut val = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                break;
            }
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    match esc {
                        'n' => val.push('\n'),
                        'r' => val.push('\r'),
                        't' => val.push('\t'),
                        other => val.push(other),
                    }
                }
            } else {
                val.push(ch);
            }
        }
        if !val.is_empty() && !out.contains(&val) {
            out.push(val);
        }
        rest = chars.as_str();
    }
    out
}

fn extract_first_string(haystack: &str, key: &str) -> Option<String> {
    extract_json_strings(haystack, key).into_iter().next()
}

fn current_filter() -> String {
    let resp = host_call(
        "storage.get",
        r#"{"scope":"workspace","key":"marker_filter"}"#,
    );
    extract_first_string(&resp, "value").unwrap_or_else(|| "ALL".to_owned())
}

fn set_filter(tag: &str) {
    let req = format!(
        r#"{{"scope":"workspace","key":"marker_filter","value":"{}"}}"#,
        json_escape(tag)
    );
    let _ = host_call("storage.set", &req);
}

fn include_diagnostics() -> bool {
    let resp = host_call("storage.get", r#"{"scope":"workspace","key":"emit_diags"}"#);
    extract_first_string(&resp, "value").as_deref() != Some("false")
}

fn scan_hits(filter_override: Option<&str>, publish_diags: bool) -> (Vec<Hit>, String, bool) {
    let filter = filter_override
        .filter(|s| !s.is_empty())
        .map_or_else(current_filter, str::to_owned);
    let status = host_call("git.status", "{}");
    let mut paths = extract_json_strings(&status, "path");
    let active = host_call("editor.active", "{}");
    if let Some(p) = extract_first_string(&active, "path")
        && !paths.contains(&p)
    {
        paths.push(p);
    }
    paths.sort();

    let diags_setting = include_diagnostics();
    let emit_diags = publish_diags && diags_setting;
    let mut hits = Vec::new();
    for path in paths {
        let req = format!(r#"{{"path":"{}"}}"#, json_escape(&path));
        let file_resp = host_call("fs.read", &req);
        let Some(text) = extract_first_string(&file_resp, "text") else {
            continue;
        };
        let mut diag_entries = Vec::new();
        for (idx, line) in text.lines().enumerate() {
            let tag = if line.contains("FIXME") {
                Some("FIXME")
            } else if line.contains("SAFETY") {
                Some("SAFETY")
            } else if line.contains("TODO") {
                Some("TODO")
            } else {
                None
            };
            let Some(tag) = tag else { continue };
            if filter != "ALL" && filter != tag {
                continue;
            }
            let snippet = line.trim().chars().take(96).collect::<String>();
            let line_no = idx + 1;
            if emit_diags {
                let sev = if tag == "FIXME" { "warning" } else { "info" };
                diag_entries.push(format!(
                    r#"{{"line":{line_no},"column":1,"severity":"{sev}","message":"[{tag}] {}"}}"#,
                    json_escape(&snippet)
                ));
            }
            hits.push(Hit {
                path: path.clone(),
                line: line_no,
                tag,
                text: snippet,
            });
        }
        if emit_diags {
            let diag_req = format!(
                r#"{{"path":"{}","diagnostics":[{}]}}"#,
                json_escape(&path),
                diag_entries.join(",")
            );
            let _ = host_call("editor.set_diagnostics", &diag_req);
        }
    }
    (hits, filter, diags_setting)
}

fn render_nodes(hits: &[Hit], filter: &str, diags_on: bool) -> String {
    let mut items = vec![
        format!(
            r#"{{"kind":"heading","text":"Workspace Radar ({})"}}"#,
            hits.len()
        ),
        format!(
            r#"{{"kind":"badge","label":"Filter: {}","tone":"info"}}"#,
            json_escape(filter)
        ),
        format!(
            r#"{{"kind":"toggle","id":"emit_diags","label":"Publish inline diagnostics","value":{diags_on}}}"#
        ),
        r#"{"kind":"button","id":"btn_settings","label":"Configure Filter…","primary":true}"#
            .to_owned(),
    ];
    if hits.is_empty() {
        items.push(
            r#"{"kind":"markdown","text":"No matching markers in active or modified files."}"#
                .to_owned(),
        );
    } else {
        for hit in hits {
            items.push(format!(
                r#"{{"kind":"row","label":"{}","detail":"{}:{}","badge":"{}","action":{{"open":"{}","line":{}}}}}"#,
                json_escape(&hit.text),
                json_escape(&hit.path),
                hit.line,
                hit.tag,
                json_escape(&hit.path),
                hit.line
            ));
        }
    }
    format!("[{}]", items.join(","))
}

fn clear_paired_view() {
    PAIRED_VIEW.with_borrow_mut(|slot| *slot = None);
}

/// # Safety
/// Pointer and length come from `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_view(id_ptr: i32, id_len: i32) -> i64 {
    let id = unsafe { take_str(id_ptr, id_len) };
    let reused = PAIRED_VIEW.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|p| p.for_view == id) {
            slot.take()
        } else {
            None
        }
    });
    let (hits, filter, emit_diags) = if let Some(paired) = reused {
        (paired.hits, paired.filter, paired.emit_diags)
    } else {
        let (hits, filter, emit_diags) = scan_hits(None, true);
        let complement = if id == "radar.status" {
            Some("radar.panel")
        } else if id == "radar.panel" {
            Some("radar.status")
        } else {
            None
        };
        if let Some(for_view) = complement {
            PAIRED_VIEW.with_borrow_mut(|slot| {
                *slot = Some(PairedScan {
                    for_view,
                    hits: hits.clone(),
                    filter: filter.clone(),
                    emit_diags,
                });
            });
        }
        (hits, filter, emit_diags)
    };
    if id == "radar.status" {
        return give(format!("📡 {}", hits.len()));
    }
    give(render_nodes(&hits, &filter, emit_diags))
}

/// # Safety
/// Pointers and lengths come from `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_run(cmd_ptr: i32, cmd_len: i32, ctx_ptr: i32, ctx_len: i32) -> i64 {
    let (cmd, _ctx) = unsafe { (take_str(cmd_ptr, cmd_len), take_str(ctx_ptr, ctx_len)) };
    clear_paired_view();
    if cmd == "radar.settings" {
        let _ = host_call(
            "ui.open_form",
            r#"{"path":"pages/settings.html","title":"Radar Filter"}"#,
        );
        return give("Opened Radar filter form.".to_owned());
    }
    let (hits, _, _) = scan_hits(None, true);
    let _ = host_call("ui.refresh_view", r#"{"view":"radar.panel"}"#);
    let mut out = format!("Workspace Radar found {} marker(s)\n\n", hits.len());
    for hit in &hits {
        out.push_str(&format!(
            "[{}] {}:{}  {}\n",
            hit.tag, hit.path, hit.line, hit.text
        ));
    }
    give(out)
}

/// # Safety
/// Pointers and lengths come from `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_event(ev_ptr: i32, ev_len: i32, json_ptr: i32, json_len: i32) -> i64 {
    let (event, payload) = unsafe { (take_str(ev_ptr, ev_len), take_str(json_ptr, json_len)) };
    clear_paired_view();
    if event == "ui:view-action" {
        if payload.contains("\"btn_settings\"") {
            let _ = host_call(
                "ui.open_form",
                r#"{"path":"pages/settings.html","title":"Radar Filter"}"#,
            );
        } else if payload.contains("\"emit_diags\"") {
            let checked = if payload.contains("true") {
                "true"
            } else {
                "false"
            };
            let req = format!(r#"{{"scope":"workspace","key":"emit_diags","value":"{checked}"}}"#);
            let _ = host_call("storage.set", &req);
            if checked == "false" {
                let _ = host_call("editor.clear_diagnostics", "{}");
            }
        }
    } else if event == "ui:form-submitted"
        && let Some(tag) = extract_first_string(&payload, "tag")
    {
        set_filter(&tag);
        let note = format!(
            r#"{{"key":"filter","title":"Radar filter updated to {}","level":"info"}}"#,
            json_escape(&tag)
        );
        let _ = host_call("ui.notify", &note);
    }
    let _ = host_call("ui.refresh_view", r#"{"view":"radar.panel"}"#);
    let _ = host_call("ui.refresh_view", r#"{"view":"radar.status"}"#);
    give(r#"{"ok":true}"#.to_owned())
}

/// # Safety
/// Pointers and lengths come from `tiny_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tiny_agent_tool(
    name_ptr: i32,
    name_len: i32,
    args_ptr: i32,
    args_len: i32,
) -> i64 {
    let (_name, args) = unsafe { (take_str(name_ptr, name_len), take_str(args_ptr, args_len)) };
    clear_paired_view();
    let tag_filter = extract_first_string(&args, "tag");
    let (hits, _, _) = scan_hits(tag_filter.as_deref(), tag_filter.is_none());
    let rows: Vec<String> = hits
        .iter()
        .map(|h| {
            format!(
                r#"{{"tag":"{}","path":"{}","line":{},"text":"{}"}}"#,
                h.tag,
                json_escape(&h.path),
                h.line,
                json_escape(&h.text)
            )
        })
        .collect();
    give(format!(
        r#"{{"count":{},"markers":[{}]}}"#,
        hits.len(),
        rows.join(",")
    ))
}
