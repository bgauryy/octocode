//! Renders `ViewNode[]` trees for Left Rail, Right Panel, Bottom Panel, and Footer `[[status]]`.

use crate::State;
use crate::json::json_escape;

pub(crate) fn render_status_left(state: &State, branch: &str) -> String {
    let branch_label = if branch.is_empty() {
        "workspace"
    } else {
        branch
    };
    format!("🧭 {branch_label} · {} ev", state.total_events)
}

pub(crate) fn render_status_right(state: &State) -> String {
    format!("⚙ {}", state.profile)
}

pub(crate) fn render_rail(state: &State, files_count: usize, branch: &str) -> String {
    let branch_text = if branch.is_empty() { "none" } else { branch };
    let mut nodes = Vec::with_capacity(8);
    nodes.push(r#"{"kind":"heading","text":"Feature Lab Overview"}"#.to_owned());
    nodes.push(format!(
        r#"{{"kind":"badge","label":"profile: {}","tone":"info"}}"#,
        json_escape(&state.profile)
    ));
    nodes.push(format!(
        r#"{{"kind":"markdown","text":"**Files:** `{files_count}`  \n**Branch:** `{}`  \n**Note:** {}"}}"#,
        json_escape(branch_text),
        if state.note.is_empty() {
            "_none_".to_owned()
        } else {
            json_escape(&state.note)
        }
    ));
    nodes.push(
        r#"{"kind":"button","id":"open_inspector","label":"Focus Right Inspector","primary":true}"#
            .to_owned(),
    );
    nodes.push(
        r#"{"kind":"button","id":"open_prefs","label":"Open HTML Preferences…","primary":false}"#
            .to_owned(),
    );
    nodes.push(
        r#"{"kind":"row","label":"Stamp Active Editor","detail":"Revision-checked edit + diagnostic","badge":"cmd","action":{"command":"all-features.stamp_header"}}"#
            .to_owned(),
    );
    if !state.active_path.is_empty() {
        nodes.push(format!(
            r#"{{"kind":"row","label":"{}","detail":"Active buffer (line 1)","badge":"open","action":{{"open":"{}","line":1}}}}"#,
            json_escape(&state.active_path),
            json_escape(&state.active_path)
        ));
    }
    format!("[{}]", nodes.join(","))
}

pub(crate) fn render_inspector(
    state: &State,
    files_count: usize,
    sample_files: &[String],
    config_prefix: Option<&str>,
) -> String {
    let effective_prefix = config_prefix.unwrap_or(&state.banner_prefix);
    let mut nodes = Vec::with_capacity(12);
    nodes.push(r#"{"kind":"heading","text":"Feature Lab UX Controls"}"#.to_owned());
    let tone = match state.profile.as_str() {
        "strict" => "warn",
        "minimal" => "neutral",
        _ => "ok",
    };
    nodes.push(format!(
        r#"{{"kind":"badge","label":"{} mode · {} files","tone":"{tone}"}}"#,
        json_escape(&state.profile),
        files_count
    ));
    nodes.push(format!(
        r#"{{"kind":"toggle","id":"auto_stamp_diag","label":"Publish header diagnostic on stamp","value":{}}}"#,
        state.auto_diag
    ));
    nodes.push(format!(
        r#"{{"kind":"select","id":"profile","options":["balanced","strict","minimal"],"value":"{}"}}"#,
        json_escape(&state.profile)
    ));
    nodes.push(format!(
        r#"{{"kind":"input","id":"note","placeholder":"Workspace note (persisted in PLUGIN_KV)…","value":"{}"}}"#,
        json_escape(&state.note)
    ));
    nodes.push(
        r#"{"kind":"button","id":"stamp_now","label":"Stamp Active Buffer","primary":true}"#
            .to_owned(),
    );
    nodes.push(
        r#"{"kind":"button","id":"clear_note","label":"Clear Workspace Note","primary":false}"#
            .to_owned(),
    );
    nodes.push(format!(
        r#"{{"kind":"code","language":"rust","text":"{}"}}"#,
        json_escape(effective_prefix)
    ));
    for path in sample_files.iter().take(4) {
        nodes.push(format!(
            r#"{{"kind":"row","label":"{}","detail":"Jump to line 1","action":{{"open":"{}","line":1}}}}"#,
            json_escape(path),
            json_escape(path)
        ));
    }
    format!("[{}]", nodes.join(","))
}

pub(crate) fn render_events(state: &State) -> String {
    let mut nodes = Vec::with_capacity(state.recent_events.len() + 4);
    nodes.push(format!(
        r#"{{"kind":"heading","text":"Live Event Stream ({} total, {} distinct kinds)"}}"#,
        state.total_events,
        state.counts.len()
    ));
    nodes.push(
        r#"{"kind":"button","id":"reset_events","label":"Reset Event Log","primary":false}"#
            .to_owned(),
    );
    if state.recent_events.is_empty() {
        nodes.push(
            r#"{"kind":"markdown","text":"_Waiting for file, editor, git, action, UI, or MCP events…_"}"#
                .to_owned(),
        );
    } else {
        for (kind, summary) in state.recent_events.iter().rev().take(12) {
            let count = state.counts.get(kind).copied().unwrap_or(1);
            nodes.push(format!(
                r#"{{"kind":"row","label":"{}","detail":"{}","badge":"×{count}"}}"#,
                json_escape(kind),
                json_escape(summary)
            ));
        }
    }
    format!("[{}]", nodes.join(","))
}
