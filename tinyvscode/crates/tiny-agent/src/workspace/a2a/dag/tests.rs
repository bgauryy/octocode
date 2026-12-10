use super::*;

#[test]
fn replacement_requires_revision_and_failed_claim_leaves_board_unchanged() {
    let mut board = TaskBoard::default();
    let first = board.apply(&json!({"action":"set","tasks":[{"id":"a","title":"first"},{"id":"b","title":"second","dependsOn":["a"]}]}),Some("owner")).unwrap();
    let before = board.snapshot(None);
    assert!(
        board
            .apply(&json!({"action":"claim","taskId":"b"}), Some("owner"))
            .is_err()
    );
    assert_eq!(board.snapshot(None), before);
    assert!(
        board
            .apply(
                &json!({"action":"update","taskId":"b","status":"completed"}),
                Some("owner")
            )
            .is_err()
    );
    assert!(
        board
            .apply(&json!({"action":"set","tasks":[]}), Some("owner"))
            .is_err()
    );
    board
        .apply(&json!({"action":"claim","taskId":"a"}), Some("owner"))
        .unwrap();
    assert!(
        board
            .apply(
                &json!({"action":"update","taskId":"a","status":"completed"}),
                Some("other")
            )
            .is_err()
    );
    assert!(
        board
            .apply(
                &json!({"action":"clear","expectedRevision":first["revision"]}),
                Some("owner")
            )
            .is_err()
    );
    let done = board
        .apply(
            &json!({"action":"update","taskId":"a","status":"completed"}),
            Some("owner"),
        )
        .unwrap();
    assert_eq!(done["ready"], json!(["b"]));
    board
        .apply(
            &json!({"action":"clear","expectedRevision":done["revision"]}),
            Some("owner"),
        )
        .unwrap();
    assert!(board.tasks.is_empty());
}
