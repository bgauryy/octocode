//! Edits made through the headless server leave the record a window's edits leave.

use std::sync::atomic::Ordering;

use super::{RpcClient, spawn_headless};

/// The headless server once applied edits itself: without the file's lock, the size limit,
/// the changeset or the timeline that the bridge keeps for a window's closed files. One path
/// makes them now, so an agent's edit here can be found and undone like any other.
#[test]
fn a_headless_edit_is_recorded_like_a_windows() {
    let (home, ws) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(ws.path().join("hello.rs"), "fn hi() -> i32 { 1 }\n").unwrap();
    let (handle, stop, _) = spawn_headless(home.path(), ws.path(), true, None);
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    assert!(rpc.init("fold-test").get("result").is_some());

    let (rev, _) = rpc.read_rev("hello.rs");
    rpc.edit_file("hello.rs", "{ 1 }", "{ 2 }", &rev);
    let file = ws.path().canonicalize().unwrap().join("hello.rs");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "fn hi() -> i32 { 2 }\n"
    );
    // The timeline holds the text from before the edit and the text after it.
    let kept = crate::timeline::collect_timeline(home.path(), None, &file);
    assert!(
        kept.len() >= 2,
        "the edit left {} timeline entries",
        kept.len()
    );

    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();
}
