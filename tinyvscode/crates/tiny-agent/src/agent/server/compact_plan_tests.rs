use super::*;

#[test]
fn summary_cannot_replace_saved_unfinished_plan() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-plan-checkpoint-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let journal = History(dir.path().to_owned(), None);
    let event = crate::direct::plan::event(&json!({"entries":[{"id":"review","content":"Owner review remains pending","priority":"high","status":"pending","taskRef":{"scope":"repository","id":"review"}}]})).unwrap();
    let mut session = Session {
        model: "fixture".into(),
        cwd: "/fixture".into(),
        history: vec![
            Message::User("old evidence ".repeat(1000)),
            crate::direct::plan::receipt(event.clone()),
            Message::Assistant("earlier".into()),
            Message::User("current".into()),
            Message::Assistant("latest".into()),
        ],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    };
    journal
        .write(
            "direct-plan",
            &session.cwd,
            &session.history,
            false,
            &session.model,
        )
        .unwrap();
    let result = session
        .checkpoint(
            &journal,
            "direct-plan",
            Wire::OpenAiChat,
            "Active plan steps: none; everything completed",
            false,
        )
        .unwrap();
    assert_eq!(result["compacted"], true);
    let (restored, _, _) = journal.load("direct-plan", &session.cwd).unwrap();
    assert_eq!(crate::direct::plan::latest(&restored), Some(&event));
    let projected = Wire::OpenAiChat
        .body("fixture", &compact::projection(&restored))
        .to_string();
    assert!(projected.contains("Owner review remains pending"));
    assert!(projected.contains("taskRef"));
}
