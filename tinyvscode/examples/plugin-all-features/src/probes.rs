//! Explicit, user-invoked host exercise; never runs on activation.
use crate::host_call;
use crate::json::{extract_u64, json_escape};

pub(crate) fn run() -> String {
    let mut results = Vec::new();
    let calls = [
        ("log", r#"{"message":"Feature Lab probe started"}"#),
        ("config.get", r#"{"key":"banner_prefix"}"#),
        ("fs.read", r#"{"path":"fixture.afdemo"}"#),
        ("fs.list", r#"{"limit":1}"#),
        ("editor.active", "{}"),
        ("editor.selection", "{}"),
        ("editor.open", r#"{"path":"fixture.afdemo","line":1}"#),
        ("git.status", "{}"),
        ("git.diff", r#"{"path":"fixture.afdemo","staged":false}"#),
        (
            "storage.set",
            r#"{"scope":"workspace","key":"probe","value":"checked"}"#,
        ),
        ("storage.get", r#"{"scope":"workspace","key":"probe"}"#),
        ("storage.list", r#"{"scope":"workspace","prefix":"probe"}"#),
        ("storage.delete", r#"{"scope":"workspace","key":"probe"}"#),
        (
            "editor.set_diagnostics",
            r#"{"path":"fixture.afdemo","diagnostics":[{"line":1,"column":1,"severity":"hint","message":"Feature Lab probe"}]}"#,
        ),
        ("editor.clear_diagnostics", r#"{"path":"fixture.afdemo"}"#),
        (
            "net.fetch",
            r#"{"url":"http://127.0.0.1:18765/fixture.afdemo","timeout_ms":1000}"#,
        ),
        (
            "ui.notify",
            r#"{"key":"probe","title":"Feature Lab","body":"Inspect the per-operation report","level":"info","buttons":[{"id":"clear_diags","label":"Clear diagnostics"}]}"#,
        ),
        (
            "ui.open_form",
            r#"{"path":"pages/settings.html","title":"Feature Lab Images"}"#,
        ),
        ("ui.open_panel", r#"{"view":"all-features.inspector"}"#),
        ("ui.refresh_view", "{}"),
        ("terminal.propose", r#"{"command":"git status --short"}"#),
    ];
    for (op, request) in calls {
        results.push(record(op, &host_call(op, request)));
    }
    let read = host_call("editor.read", r#"{"path":"fixture.afdemo"}"#);
    results.push(record("editor.read", &read));
    let edit = match extract_u64(&read, "revision") {
        Some(revision) => host_call("editor.apply_edit", &format!(
            r##"{{"path":"fixture.afdemo","expected_revision":{revision},"start_char":0,"end_char":0,"replacement":"# Feature Lab probe\n"}}"##,
        )),
        None => r#"{"ok":false,"error":{"code":"probe_skipped","message":"No editor revision; open fixture.afdemo first"}}"#.to_owned(),
    };
    results.push(record("editor.apply_edit", &edit));
    format!("[{}]", results.join(","))
}

fn record(op: &str, response: &str) -> String {
    format!(
        r#"{{"operation":"{op}","response":"{}"}}"#,
        json_escape(response)
    )
}
