//! How each vendor's stream reads back: steps, paragraphs, failures and access flags.
use super::*;
use serde_json::json;

#[test]
fn each_vendor_stream_names_the_step_it_started() {
    for (row, step) in [
        (
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read"}]}}),
            "Read",
        ),
        (
            json!({"type":"item.started","item":{"type":"command_execution","command":"ls -la\nrm"}}),
            "Running ls -la",
        ),
        (
            json!({"type":"tool_call","subtype":"started","tool_call":{"readToolCall":{}}}),
            "read",
        ),
    ] {
        let events = output::decode(&row.to_string());
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Activity(s) if s == step)),
            "{row}: {events:?}"
        );
    }
    let reply = json!({"type":"item.started","item":{"type":"agent_message"}});
    assert!(
        !output::decode(&reply.to_string())
            .iter()
            .any(|e| matches!(e, Event::Activity(_)))
    );
}

/// Several messages in one turn read as paragraphs; the pieces of one streamed message join
/// with nothing added.
#[test]
fn each_new_message_of_a_turn_starts_a_paragraph() {
    let text = |rows: &[serde_json::Value]| {
        let mut decoder = output::Decoder::default();
        rows.iter()
            .flat_map(|row| decoder.line(&row.to_string()))
            .filter_map(|e| match e {
                Event::Text(t) => Some(t),
                _ => None,
            })
            .collect::<String>()
    };
    let codex = |t: &str| json!({"type":"item.completed","item":{"type":"agent_message","text":t}});
    assert_eq!(
        text(&[codex("I'll read it."), codex("It prints hello.")]),
        "I'll read it.\n\nIt prints hello."
    );
    let delta =
        |t: &str| json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":t}}});
    let start = json!({"type":"stream_event","event":{"type":"message_start"}});
    assert_eq!(
        text(&[
            start.clone(),
            delta("I'll "),
            delta("read."),
            start,
            delta("Done.")
        ]),
        "I'll read.\n\nDone."
    );
}

/// Antigravity streams a turn as numbered steps: a tool step names its tool while it runs,
/// and each reply step is its own paragraph.
#[test]
fn antigravity_steps_name_their_tool_and_reply_steps_are_paragraphs() {
    let step = |index: u32, kind: &str, extra: serde_json::Value| {
        let mut step =
            json!({"conversation_id":"c","step_index":index,"state":"ACTIVE","step_type":kind});
        step.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({"event":"step_update","step_update":step})
    };
    let mut decoder = output::Decoder::default();
    let events: Vec<Event> = [
        step(1, "agent_response", json!({"text_delta":"I'll read "})),
        step(1, "agent_response", json!({"text_delta":"it."})),
        step(2, "tool", json!({"tool_name":"read_file"})),
        step(3, "agent_response", json!({"text_delta":"It prints hi."})),
    ]
    .iter()
    .flat_map(|row| decoder.line(&row.to_string()))
    .collect();
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            Event::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "I'll read it.\n\nIt prints hi.");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Activity(s) if s == "read_file"))
    );
}

/// A failed turn says why in the vendor's own words; a retry is not a failure.
#[test]
fn each_vendor_failure_is_named_and_retries_are_not_failures() {
    let error = |row: serde_json::Value| {
        output::decode(&row.to_string())
            .into_iter()
            .find_map(|e| match e {
                Event::Error(text) => Some(text),
                _ => None,
            })
    };
    let agy = json!({"event":"result","result":{"status":"CANCELED"}});
    assert!(error(agy).unwrap().contains("CANCELED"));
    assert_eq!(
        error(json!({"event":"result","result":{"status":"SUCCESS"}})),
        None
    );
    let claude = json!({"type":"result","subtype":"success","permission_denials":[{"tool_name":"Write"},{"tool_name":"Bash"}]});
    assert!(error(claude).unwrap().contains("Write, Bash"));
    assert_eq!(
        error(json!({"type":"result","subtype":"success","permission_denials":[]})),
        None
    );
    // Codex sends `error` for retries it recovers from too; only `turn.failed` ends the turn.
    assert_eq!(
        error(json!({"type":"error","message":"Reconnecting… 1/5"})),
        None
    );
    let failed = json!({"type":"turn.failed","error":{"message":"model not supported"}});
    assert_eq!(error(failed).as_deref(), Some("model not supported"));
    let claude = json!({"type":"result","subtype":"error_max_turns","is_error":true,"errors":["Reached max turns","Stopped"]});
    assert_eq!(error(claude).as_deref(), Some("Reached max turns\nStopped"));
}

/// Cursor's MCP calls are named by the tool they call, not by the kind of call.
#[test]
fn cursor_mcp_calls_name_their_tool() {
    let row = json!({"type":"tool_call","subtype":"started","tool_call":{"mcpToolCall":{"args":{"toolName":"read","providerIdentifier":"tinyeditor"}}}});
    let events = output::decode(&row.to_string());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Activity(s) if s == "read")),
        "{events:?}"
    );
}

/// Full access hands every CLI its own no-asking flag; Edit lets files change and Claude call
/// the launch's MCP servers; Own adds nothing. The prompt stays the last argument.
#[test]
fn each_access_level_maps_to_each_clis_own_flags() {
    use tiny_config::CliAccess;
    let servers = ["tinyeditor".to_owned(), "github".to_owned()];
    for provider in Provider::ALL {
        assert!(provider.access_args(CliAccess::Own, &servers).is_empty());
        assert!(!provider.access_args(CliAccess::Full, &servers).is_empty());
        // OpenCode's Edit grant travels in its launch config, not in a flag.
        if provider != Provider::OpenCode {
            assert!(!provider.access_args(CliAccess::Edit, &servers).is_empty());
        }
    }
    let joined = |p: Provider, a| p.access_args(a, &servers).join(" ");
    assert_eq!(
        joined(Provider::Claude, CliAccess::Full),
        "--permission-mode bypassPermissions"
    );
    assert_eq!(
        joined(Provider::Claude, CliAccess::Edit),
        "--permission-mode acceptEdits --allowedTools mcp__tinyeditor mcp__github"
    );
    assert_eq!(
        joined(Provider::Codex, CliAccess::Full),
        "--sandbox danger-full-access"
    );
    assert_eq!(
        joined(Provider::Codex, CliAccess::Edit),
        "--sandbox workspace-write"
    );
    assert_eq!(
        joined(Provider::Cursor, CliAccess::Full),
        "--force --approve-mcps"
    );
    assert_eq!(
        joined(Provider::Antigravity, CliAccess::Full),
        "--dangerously-skip-permissions"
    );
    assert_eq!(
        joined(Provider::Antigravity, CliAccess::Edit),
        "--mode accept-edits"
    );
}

/// What a turn cost, as each CLI reports it at the end: Claude's `result` (input split across
/// its cache, plus its dollar cost), Codex's `turn.completed`, Antigravity's `result`.
#[test]
fn each_cli_reports_the_turns_tokens_and_cost() {
    let usage = |row: serde_json::Value| {
        output::decode(&row.to_string())
            .into_iter()
            .find_map(|e| match e {
                Event::Usage(report) => Some(report.usage),
                _ => None,
            })
            .unwrap()
    };
    let claude = usage(
        json!({"type":"result","subtype":"success","total_cost_usd":0.0125,
        "usage":{"input_tokens":2,"cache_creation_input_tokens":300,"cache_read_input_tokens":1000,"output_tokens":40}}),
    );
    assert_eq!(
        claude,
        Usage {
            input: 1302,
            cached: Some(1000),
            cache_write: Some(300),
            output: 40,
            cost_usd: Some(0.0125)
        }
    );
    let codex = usage(
        json!({"type":"turn.completed","usage":{"input_tokens":2000,"cached_input_tokens":1500,"output_tokens":7}}),
    );
    assert_eq!(
        codex,
        Usage {
            input: 2000,
            cached: Some(1500),
            cache_write: None,
            output: 7,
            cost_usd: None
        }
    );
    let agy = usage(
        json!({"event":"result","result":{"status":"SUCCESS","usage":{"input_tokens":900,"output_tokens":3,"cache_read_tokens":100}}}),
    );
    assert_eq!(
        agy,
        Usage {
            // Antigravity reports the cached part beside `input_tokens`.
            input: 1000,
            cached: Some(100),
            cache_write: None,
            output: 3,
            cost_usd: None
        }
    );
}

/// Cursor reports camelCase tokens; Claude's `modelUsage` counts subagents too; the init event
/// says which credential ran.
#[test]
fn cursor_tokens_claude_subagents_and_the_credential_are_read() {
    let first = |row: serde_json::Value| output::decode(&row.to_string());
    let cursor = first(
        json!({"type":"result","usage":{"inputTokens":100,"outputTokens":5,"cacheReadTokens":400,"cacheWriteTokens":0}}),
    );
    assert!(
        cursor.iter().any(
            |e| matches!(e, Event::Usage(r) if r.usage.input == 500 && r.usage.cached == Some(400) && r.usage.output == 5)
        ),
        "{cursor:?}"
    );
    let claude = first(
        json!({"type":"result","total_cost_usd":0.5,"usage":{"input_tokens":1,"output_tokens":1},
        "modelUsage":{"main":{"inputTokens":10,"cacheReadInputTokens":90,"cacheCreationInputTokens":0,"outputTokens":4},
                      "sub":{"inputTokens":20,"cacheReadInputTokens":0,"cacheCreationInputTokens":5,"outputTokens":6}}}),
    );
    assert!(claude.iter().any(|e| matches!(e, Event::Usage(r) if r.usage.input == 125 && r.usage.cached == Some(90) && r.usage.cache_write == Some(5) && r.usage.output == 10 && r.usage.cost_usd == Some(0.5))), "{claude:?}");
    let plan =
        first(json!({"type":"system","subtype":"init","apiKeySource":"none","session_id":"s"}));
    assert!(
        plan.iter()
            .any(|e| matches!(e, Event::Credential(Credential::SignIn)))
    );
    let key = first(json!({"type":"system","subtype":"init","apiKeySource":"ANTHROPIC_API_KEY"}));
    assert!(
        key.iter()
            .any(|e| matches!(e, Event::Credential(Credential::ApiKey)))
    );
}

/// `OpenCode`, from lines a real `opencode run --format json` printed: the session id, whole
/// text parts, the tool it ran, and tokens per step that add up across the turn.
#[test]
fn opencode_lines_give_session_text_tool_and_step_usage() {
    let lines = [
        json!({"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}),
        json!({"type":"tool_use","sessionID":"ses_1","part":{"type":"tool","tool":"read","state":{"status":"completed"}}}),
        json!({"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","reason":"tool-calls","cost":0,
            "tokens":{"input":13503,"output":65,"reasoning":0,"cache":{"read":1152,"write":0}}}}),
        json!({"type":"text","sessionID":"ses_1","part":{"type":"text","text":"fn"}}),
        json!({"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","reason":"stop","cost":0.002,
            "tokens":{"input":182,"output":5,"reasoning":0,"cache":{"read":14592,"write":0}}}}),
    ];
    let mut decoder = output::Decoder::default();
    let events: Vec<Event> = lines
        .iter()
        .flat_map(|l| decoder.line(&l.to_string()))
        .collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Session(id) if id == "ses_1"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Activity(t) if t == "read"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Text(t) if t == "fn"))
    );
    let total = events
        .iter()
        .filter_map(|e| match e {
            Event::Usage(r) => Some(r.usage),
            _ => None,
        })
        .reduce(|a, b| a + b)
        .unwrap();
    assert_eq!(
        (total.input, total.cached, total.output),
        (13503 + 1152 + 182 + 14592, Some(1152 + 14592), 70)
    );
    assert!((total.cost_usd.unwrap() - 0.002).abs() < 1e-9);
    let failed = output::decode(&json!({"type":"error","sessionID":"ses_1","error":{"name":"ProviderAuthError","data":{"message":"sign in to OpenCode"}}}).to_string());
    assert!(
        failed
            .iter()
            .any(|e| matches!(e, Event::Error(m) if m == "sign in to OpenCode"))
    );
}
