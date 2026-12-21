//! Clasify response pages and deadlines: complete answers once, replays
//! without inference, and bodies withheld past a deadline then recovered.

use super::{provider, sent};
use crate::support::{self, Run as _, Workspace, clasify_runtime};
use serde_json::json;

#[tokio::test]
async fn clasify_pages_complete_answers_once_and_replays_without_inference() {
    let server = provider(3).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let labels: serde_json::Map<_, _> = (0..64)
        .map(|index| (format!("label{index:02}"), json!("criterion")))
        .collect();
    let questions: serde_json::Map<_, _> = (0..12)
        .map(|index| {
            (
                format!("question{index:02}"),
                json!({"type":"choice","criteria":labels,"instructions":"Choose one label."}),
            )
        })
        .collect();
    let rows: Vec<_> = (0..3)
        .map(|index| {
            json!({"operation":"evaluate",
        "content":{"text":format!("Evidence {index}")},"questions":questions})
        })
        .collect();
    let first = runtime
        .run(
            "clasify-pages".into(),
            "clasify".into(),
            json!({"queries":rows,"responseChars":1800}),
        )
        .await
        .expect("first page");
    let mut page = first.structured_content;
    let mut seen = std::collections::BTreeSet::new();
    let mut pages = 0;
    loop {
        assert!(pages < 60, "page chain must progress");
        for row in page["results"].as_array().expect("result rows") {
            for (question, answer) in row["data"]["answers"].as_object().expect("answers") {
                assert_eq!(answer["probabilities"].as_object().unwrap().len(), 64);
                assert!(
                    seen.insert((row["index"].as_u64().unwrap(), question.clone())),
                    "duplicate answer"
                );
            }
        }
        pages += 1;
        let pagination = &page;
        if pagination["next"].is_null() {
            break;
        }
        let next = pagination["next"]["input"].clone();
        support::assert_cursor_only(&next);
        let next_page = runtime
            .run(format!("page{pages}"), "clasify".into(), next.clone())
            .await
            .expect("page");
        let repeated = runtime
            .run(format!("repeat{pages}"), "clasify".into(), next)
            .await
            .expect("repeat");
        let evidence = |outcome: &octocode_runtime_base::response::outcome::ToolOutcome| {
            let mut value = outcome.structured_content.clone().into_value();
            if let Some(envelope) = value.as_object_mut() {
                if let Some(next) = envelope.remove("next") {
                    support::assert_cursor_only(&next["input"]);
                }
                // Each read restarts the saved response's lifetime and
                // states the expiry it set.
                envelope.remove("expiresAt");
            }
            value
        };
        assert_eq!(evidence(&next_page), evidence(&repeated));
        let expiry = |outcome: &octocode_runtime_base::response::outcome::ToolOutcome| {
            outcome.structured_content["expiresAt"]
                .as_str()
                .map(str::to_owned)
        };
        assert!(
            expiry(&repeated) >= expiry(&next_page),
            "a later read never shortens retention"
        );
        assert_eq!(next_page.structured_content["replayed"], true);
        page = if pages % 2 == 0 {
            repeated.structured_content
        } else {
            next_page.structured_content
        };
    }
    assert_eq!(seen.len(), 36);
    assert!(pages > 1);
    assert_eq!(sent(&server).await.len(), 3);
    runtime.close().await;
}

/// The summary map can finish before the sections it describes. Later parts
/// must still validate and replay without sending the evaluation again.
#[tokio::test]
async fn evaluation_pages_deliver_every_question_and_range_once() {
    use std::collections::BTreeSet;
    let workspace = Workspace::new();
    workspace.write(
        "many.ts",
        (0..70)
            .map(|i| format!("export const cache{i} = new Map();\n"))
            .collect::<String>(),
    );
    let lines = (1..=64).step_by(3).collect::<BTreeSet<u64>>();
    let ranges = lines
        .iter()
        .map(|line| json!({"startLine":line,"endLine":line}))
        .collect::<Vec<_>>();
    let source = json!({"tool":"localFetch","query":{"path":"many.ts","ranges":ranges}});
    let questions = (0..9)
        .map(|i| {
            (
                format!("check{i}"),
                json!({"type":"noul","instructions":format!("Does it include cache{i}?")}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let expected = questions.keys().cloned().collect::<BTreeSet<_>>();
    for grouped in [false, true] {
        let server = provider(1..).await;
        let runtime = clasify_runtime(&workspace, &server, &[]);
        let mut row = json!({"operation":"evaluate","questions":questions});
        if grouped {
            row["resources"] = json!({"file":source});
        } else {
            row["source"] = source.clone();
        }
        let mut input = json!({"queries":[row],"responseChars":900});
        let mut cursors = BTreeSet::new();
        let mut answers = BTreeSet::new();
        let mut sections = std::collections::BTreeMap::<u64, BTreeSet<String>>::new();
        let mut initial = None;
        loop {
            let out = runtime
                .run("range-pages".into(), "clasify".into(), input)
                .await
                .expect("evaluate");
            let page = out.structured_content;
            let requests = sent(&server).await.len();
            let first = *initial.get_or_insert(requests);
            let result = &page["results"][0]["data"];
            let data = if grouped {
                &result["resources"]["file"]
            } else {
                result
            };
            for key in data["answers"]
                .as_object()
                .unwrap_or_else(|| panic!("missing answers: {page:?}"))
                .keys()
            {
                assert!(answers.insert(key.clone()), "duplicate question {key}");
            }
            for section in data["sections"].as_array().into_iter().flatten() {
                let (start, end, keys) = if section.is_string() {
                    let (start, end, cells) = super::part_line(section);
                    (start, end, cells.into_keys().collect::<Vec<_>>())
                } else {
                    let span = &section["target"]["lines"];
                    (
                        span["startLine"].as_u64().unwrap(),
                        span["endLine"].as_u64().unwrap(),
                        section["answers"]
                            .as_object()
                            .expect("section answers")
                            .keys()
                            .cloned()
                            .collect(),
                    )
                };
                assert_eq!(start, end);
                for key in keys {
                    assert!(
                        sections.entry(start).or_default().insert(key),
                        "duplicate cell on line {start}"
                    );
                }
            }
            assert_eq!(requests, first);
            let Some(next) = page.pointer("/next/input") else {
                break;
            };
            assert!(cursors.insert(next.to_string()));
            input = next.clone();
        }
        assert!(!cursors.is_empty());
        assert_eq!(answers, expected);
        assert_eq!(sections.keys().copied().collect::<BTreeSet<_>>(), lines);
        assert!(sections.values().all(|keys| keys == &expected));
        runtime.close().await;
    }
}
