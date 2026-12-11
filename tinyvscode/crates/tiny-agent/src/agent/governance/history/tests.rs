use super::*;
use std::time::{Duration, SystemTime};

#[test]
fn list_supports_legacy_journals_and_reads_only_the_new_summary() {
    let dir = tempfile::tempdir().unwrap();
    let h = History(dir.path().into(), None);
    fs::write(
        h.path("direct-old").unwrap(),
        r#"{"version":1,"cwd":"ws","messages":[["user","Old"]],"pending":false}"#,
    )
    .unwrap();
    h.write(
        "direct-new",
        "ws",
        &[Message::User("New".into())],
        false,
        "model",
    )
    .unwrap();
    assert!(
        !h.unchanged("direct-old", "ws", 1, "default", "default")
            .unwrap()
    );
    assert!(
        h.unchanged("direct-new", "ws", 1, "old-model", "model")
            .is_err()
    );
    assert!(
        h.unchanged("direct-new", "ws", 0, "model", "model")
            .is_err()
    );
    let path = h.path("direct-new").unwrap();
    let content = fs::read_to_string(&path).unwrap();
    fs::write(path, content.split_once(",\"version\":").unwrap().0).unwrap();
    assert_eq!(h.listing("direct-old").unwrap()["title"], "Old");
    assert_eq!(h.listing("direct-new").unwrap()["title"], "New");
    assert!(h.load("direct-new", "ws").is_err());
}

#[test]
fn recently_active_chat_precedes_a_higher_process_id_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let history = History(dir.path().into(), None);
    for (id, seconds) in [("direct-999", 10), ("direct-10", 30)] {
        history
            .write(id, "ws", &[Message::User(id.into())], false, "model")
            .unwrap();
        let file = File::options()
            .write(true)
            .open(history.path(id).unwrap())
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }
    fs::write(history.path("direct-corrupt").unwrap(), b"{").unwrap();
    let result = history.list("ws").unwrap();
    assert_eq!(result["_meta"]["tinyeditor/unreadableJournals"], 1);
    let sessions = &result["sessions"];
    assert_eq!(sessions[0]["sessionId"], "direct-10");
    assert_eq!(sessions[1]["sessionId"], "direct-999");
}
