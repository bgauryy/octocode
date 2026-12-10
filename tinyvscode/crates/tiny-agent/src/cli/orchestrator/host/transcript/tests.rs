use super::*;

#[test]
fn continuations_reconstruct_all_unicode_rows_and_can_be_read_again() {
    let original = "a🔍\t繁体字\u{0000}b".repeat(100);
    let row = |role: &'static str, text: String| Message {
        role,
        usage: None,
        text,
    };
    let pages = build_pages(
        vec![
            row("user", "prompt".into()),
            row("assistant", original.clone()),
        ],
        160,
    );
    assert!(pages.len() > 2);
    assert!(
        pages
            .iter()
            .all(|rows| rows.iter().map(encoded_len).sum::<usize>() <= 160)
    );
    let transcript = Transcript {
        summary: json!({"sessionId":"test"}),
        pages,
    };
    let mut cached = Transcripts {
        next: 4,
        retained: Some(transcript),
    };
    let mut page = cached.page("4:0").expect("first");
    let mut rebuilt = String::new();
    loop {
        for row in page["transcript"].as_array().expect("rows") {
            if row["role"] == "assistant" {
                rebuilt.push_str(row["text"].as_str().expect("text"));
            }
        }
        let Some(next) = page["responsePagination"]["next"]["arguments"]["cursor"].as_str() else {
            break;
        };
        assert_eq!(
            page["responsePagination"]["next"]["name"],
            "agent_transcript_page"
        );
        page = cached.page(next).expect("valid continuation");
    }
    assert_eq!(rebuilt, original);
    assert!(cached.page("4:0").is_some());
    assert!(cached.page("5:0").is_none());
    cached.first(json!({"sessionId":"next"}), Vec::new());
    assert!(cached.page("4:0").is_none());
}

#[test]
fn late_tool_detail_updates_the_existing_transcript_receipt() {
    use super::super::{Command, Pending, Reply};
    use crate::acp::ToolUpdate;
    use crate::event::Outcome;
    let sid = "replayed";
    let mut pending = Pending {
        reply: Reply {
            id: json!(1),
            modern: false,
        },
        command: Command::Load(sid.into()),
        transcript: Vec::new(),
        updates: std::collections::BTreeMap::new(),
        cancelled: false,
        permissions: Vec::new(),
        session_ready: false,
    };
    let update = |title: &str, outcome, output: Option<&str>| ToolUpdate {
        metadata: crate::acp::ToolMetadata::default(),
        id: "test-tool".into(),
        title: title.into(),
        outcome,
        locations: Vec::new(),
        has_diff: false,
        request: None,
        output: output.map(Into::into),
        diffs: Vec::new(),
        workers: None,
    };
    pending.chunk(sid, "user", "Earlier question".into());
    let step = crate::acp::PlanEntry {
        description: None,
        task_ref: None,
        shared_status: None,
        id: None,
        content: "Read".into(),
        priority: crate::acp::PlanPriority::Medium,
        status: crate::acp::PlanStatus::InProgress,
    };
    pending.plan(sid, &[step], crate::acp::PlanOutcome::Active);
    pending.tool(sid, update("Read", Outcome::Running, None));
    pending.tool(sid, update("", Outcome::Ok(String::new()), None));
    pending.chunk(sid, "assistant", "Read reply".into());
    pending.plan(sid, &[], crate::acp::PlanOutcome::Active);
    pending.tool(sid, update("", Outcome::Running, Some("late result")));
    pending.chunk(sid, "user", "Latest question".into());
    pending.tool(sid, update("Check", Outcome::Running, None));
    pending.close_tools();
    let rows = pending
        .transcript
        .iter()
        .map(|row| (row.role, row.text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            ("user", "Earlier question"),
            ("tool", "Completed · Read\nOutput\nlate result"),
            ("assistant", "Read reply"),
            ("user", "Latest question"),
            ("tool", "Outcome unknown · Check"),
        ]
    );
}
