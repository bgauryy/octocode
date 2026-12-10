//! Usage lines trimmed from real runs of each CLI (2026-12-10; ids replaced), put through the
//! decoder and a [`Tally`]: the turn's tokens, and the gauge as the last request's prompt.
use super::output::Decoder;
use super::tally::{Gauge, Span, Tally};
use super::{Event, Scope, Usage};
use serde_json::{Value, json};

fn tally(previous: Option<&Tally>, lines: &[Value]) -> Tally {
    let mut decoder = Decoder::default();
    let mut tally = Tally::after(previous);
    for line in lines {
        for event in decoder.line(&line.to_string()) {
            tally.take(&event);
        }
    }
    tally
}

#[test]
fn claude_gauge_is_the_main_requests_prompt_against_its_models_window() {
    let request = |id: &str, read: u64, write: u64| {
        json!({"type":"assistant","parent_tool_use_id":null,"message":{"id":id,"model":"claude-sonnet-5-5",
            "usage":{"input_tokens":2,"cache_creation_input_tokens":write,"cache_read_input_tokens":read,"output_tokens":4}}})
    };
    let subagent = json!({"type":"assistant","parent_tool_use_id":"toolu_1","message":{"id":"msg_sub","model":"claude-haiku-5-5",
        "usage":{"input_tokens":900_000,"output_tokens":1}}});
    let result = json!({"type":"result","total_cost_usd":0.088,"modelUsage":{
        "claude-sonnet-5-5":{"inputTokens":4,"outputTokens":8,"cacheReadInputTokens":29054,"cacheCreationInputTokens":21648,"contextWindow":1_000_000},
        "claude-haiku-5-5":{"inputTokens":10,"outputTokens":1,"contextWindow":200_000}}});
    // One request reported per content block counts once; the subagent's never moves the gauge.
    let lines = [
        request("msg_1", 14527, 21648),
        request("msg_1", 14527, 21648),
        subagent.clone(),
        request("msg_2", 14527, 0),
    ];
    let running = tally(None, &lines);
    assert_eq!(
        running.gauge(),
        Some(Gauge {
            used: 14529,
            size: None
        })
    );
    let (sum, span) = running.usage().unwrap();
    assert_eq!((sum.input, span), (36177 + 14529, Span::Turn));
    let mut all = lines.to_vec();
    all.push(result);
    let done = tally(None, &all);
    assert_eq!(done.gauge().unwrap().size, Some(1_000_000));
    let (turn, _) = done.usage().unwrap();
    assert_eq!(
        (turn.input, turn.cached, turn.cache_write, turn.output),
        (4 + 29054 + 21648 + 10, None, None, 9)
    );
    // The next turn knows the window before its own result arrives.
    let next = tally(Some(&done), &[request("msg_3", 50_000, 0)]);
    assert_eq!(next.gauge().unwrap().size, Some(1_000_000));
}

#[test]
fn codex_counts_the_whole_thread_so_a_turn_is_the_change_since_the_last() {
    let completed = |input: u64, cached: u64, output: u64| {
        json!({"type":"turn.completed","usage":{"input_tokens":input,"cached_input_tokens":cached,
            "cache_write_input_tokens":0,"output_tokens":output,"reasoning_output_tokens":0}})
    };
    let first = tally(None, &[completed(21899, 0, 5)]);
    let second = tally(Some(&first), &[completed(43888, 21760, 11)]);
    assert_eq!(
        second.usage(),
        Some((
            Usage {
                input: 21989,
                cached: Some(21760),
                cache_write: Some(0),
                output: 6,
                cost_usd: None
            },
            Span::Turn
        ))
    );
    // No requests reported: no gauge rather than a turn sum posing as one.
    assert_eq!(second.gauge(), None);
    // A resumed thread with no earlier total in this app shows the thread's, marked so.
    assert_eq!(first.usage().unwrap().1, Span::Session);
    // A counter that went down is another thread: never a negative or wrapped turn.
    let other = tally(Some(&second), &[completed(100, 0, 1)]);
    assert_eq!(
        other.usage().unwrap(),
        (
            Usage {
                input: 100,
                cached: Some(0),
                cache_write: Some(0),
                output: 1,
                ..Usage::default()
            },
            Span::Session
        )
    );
}

#[test]
fn antigravity_steps_add_up_with_their_cache_and_the_result_is_the_conversation() {
    let step = |state: &str, usage: Option<Value>| {
        let mut row = json!({"event":"step_update","step_update":{"step_index":1,"state":state,
            "step_type":"agent_response","text_delta":""}});
        if let Some(usage) = usage {
            row["step_update"]["usage"] = usage;
        }
        row
    };
    let usage = json!({"input_tokens":2282,"output_tokens":26,"thinking_tokens":23,"cache_read_tokens":12870,"total_tokens":2308});
    let result = json!({"event":"result","result":{"status":"SUCCESS","num_turns":2,
        "usage":{"input_tokens":17201,"output_tokens":50,"cache_read_tokens":12870}}});
    let turn = tally(
        None,
        &[
            step("ACTIVE", None),
            step("DONE", Some(usage.clone())),
            step("DONE", Some(usage)),
            result,
        ],
    );
    let (sum, span) = turn.usage().unwrap();
    assert_eq!(
        (sum.input, sum.cached, sum.output, span),
        (15152, Some(12870), 26, Span::Turn)
    );
    assert_eq!(
        turn.gauge(),
        Some(Gauge {
            used: 15152,
            size: None
        })
    );
}

#[test]
fn opencode_steps_are_requests_and_the_last_one_is_the_gauge() {
    let step = |id: &str, input: u64, read: u64| {
        json!({"type":"step_finish","sessionID":"ses_1","part":{"id":id,"type":"step-finish","cost":0,
            "tokens":{"input":input,"output":2,"reasoning":1,"cache":{"read":read,"write":0}}}})
    };
    let turn = tally(
        None,
        &[step("prt_1", 13503, 1152), step("prt_2", 182, 14592)],
    );
    assert_eq!(
        turn.gauge(),
        Some(Gauge {
            used: 14774,
            size: None
        })
    );
    assert_eq!(turn.usage().unwrap().0.input, 13503 + 1152 + 14774);
}

#[test]
fn an_explicit_zero_cache_report_is_distinct_from_an_absent_counter() {
    let read = |usage: Value| {
        tally(None, &[json!({"type":"turn.completed","usage":usage})])
            .usage()
            .unwrap()
            .0
            .cached
    };
    assert_eq!(read(json!({"input_tokens":900})), None);
    assert_eq!(
        read(json!({"input_tokens":900,"cached_input_tokens":0})),
        Some(0)
    );
}

#[test]
fn a_tally_takes_only_usage_and_window_events() {
    let mut tally = Tally::default();
    assert!(!tally.take(&Event::Text("hi".into())));
    assert!(tally.take(&Event::Window {
        model: "m".into(),
        size: 10
    }));
    assert!(tally.take(&Event::Usage(super::Report {
        usage: Usage {
            input: 4,
            ..Usage::default()
        },
        scope: Scope::Request,
        model: Some("other".into()),
        id: None,
    })));
    // The known window belongs to a different model.
    assert_eq!(
        tally.gauge(),
        Some(Gauge {
            used: 4,
            size: None
        })
    );
}
