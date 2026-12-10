//! Every tool that takes a path reads `./a`, `a/./b` and `.` as paths inside the open folder.

use serde_json::{Value, json};

use crate::mcp::Session;

use super::{FakeWindow, call_tool, result_texts};

fn ok(reply: &Value) -> Vec<String> {
    assert!(reply.get("error").is_none(), "{reply}");
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    result_texts(reply)
}

#[test]
fn dot_prefixed_paths_reach_the_same_file_for_every_path_tool() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[("src/a.rs", "one\n", false)]);
    let read = |session: &mut Session, win: &mut FakeWindow, path: &str| {
        ok(&call_tool(
            session,
            win,
            json!({"name":"read","arguments":{"path":path}}),
        ))
    };
    for path in ["./src/a.rs", "src/./a.rs", ".//src/a.rs"] {
        let texts = read(&mut session, &mut win, path);
        assert!(
            texts[0].contains("\"path\":\"src/a.rs\""),
            "{path}: {texts:?}"
        );
        assert_eq!(texts[1], "one\n");
    }
    let revision = crate::window::file_revision(b"one\n");
    ok(&call_tool(
        &mut session,
        &mut win,
        json!({"name":"edit","arguments":{"path":"./src/a.rs","oldText":"one","newText":"two","expectedRevision":revision}}),
    ));
    assert_eq!(win.files["src/a.rs"].0, "two\n");
    ok(&call_tool(
        &mut session,
        &mut win,
        json!({"name":"write","arguments":{"path":"./src/./b.rs","content":"new\n","expectedRevision":"absent"}}),
    ));
    assert_eq!(win.files["src/b.rs"].0, "new\n");
    for root in [".", "./", ""] {
        let texts = ok(&call_tool(
            &mut session,
            &mut win,
            json!({"name":"search","arguments":{"text":"two","path":root}}),
        ));
        assert!(texts[0].contains("src/a.rs"), "{root:?}: {texts:?}");
    }
    let scoped = ok(&call_tool(
        &mut session,
        &mut win,
        json!({"name":"search","arguments":{"text":"new","path":"./src"}}),
    ));
    assert!(scoped[0].contains("src/b.rs"));
    ok(&call_tool(
        &mut session,
        &mut win,
        json!({"name":"open","arguments":{"path":"./src/a.rs"}}),
    ));
    assert_eq!(
        win.opened.last().map(|(p, ..)| p.as_str()),
        Some("src/a.rs")
    );
    for escape in ["./../x", "src/../../x", "./.git/config"] {
        let reply = call_tool(
            &mut session,
            &mut win,
            json!({"name":"read","arguments":{"path":escape}}),
        );
        assert!(
            reply.get("error").is_some() || reply["result"]["isError"] == true,
            "{escape}"
        );
    }
    // A window that has no folder on disk cannot map an absolute path, so it refuses it.
    let absolute = call_tool(
        &mut session,
        &mut win,
        json!({"name":"read","arguments":{"path":"/ws/src/a.rs"}}),
    );
    assert!(absolute.to_string().contains("is absolute"), "{absolute}");
    let folder = call_tool(
        &mut session,
        &mut win,
        json!({"name":"read","arguments":{"path":"."}}),
    );
    assert!(
        folder.to_string().contains("open folder itself"),
        "{folder}"
    );
}
