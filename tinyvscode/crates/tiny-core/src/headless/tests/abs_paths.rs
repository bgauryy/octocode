//! A tool path may be absolute when it lies inside the open folder (as `pwd` shows it, or
//! through its real path); anything outside, or escaping with `..`, is still refused.

use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use super::{RpcClient, spawn_headless};

fn tool(rpc: &mut RpcClient, name: &str, arguments: &Value) -> Value {
    rpc.call(
        "tools/call",
        &json!({ "name": name, "arguments": arguments }),
    )
}

fn failure(reply: &Value) -> String {
    reply["error"]["message"]
        .as_str()
        .or_else(|| {
            (reply["result"]["isError"] == true)
                .then(|| reply["result"]["content"][0]["text"].as_str())
                .flatten()
        })
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn absolute_paths_inside_the_folder_work_for_every_path_tool() {
    let (home, ws) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::create_dir_all(ws.path().join("ledger")).unwrap();
    std::fs::write(ws.path().join("ledger/ledger.py"), "TOTAL = 1\n").unwrap();
    let (handle, stop, _) = spawn_headless(home.path(), ws.path(), true, None);
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    assert!(rpc.init("abs-paths").get("result").is_some());
    let real_root = ws.path().canonicalize().unwrap();
    for root in [ws.path().to_path_buf(), real_root.clone()] {
        let file = root.join("ledger/ledger.py").to_string_lossy().into_owned();
        let read = tool(&mut rpc, "read", &json!({ "path": file }));
        assert_eq!(failure(&read), "", "read {file}: {read}");
        let meta: Value =
            serde_json::from_str(read["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            meta["path"], "ledger/ledger.py",
            "the tool reports the relative form"
        );
        let searched = tool(
            &mut rpc,
            "search",
            &json!({"text": "TOTAL", "path": root.join("ledger")}),
        );
        assert_eq!(failure(&searched), "", "{searched}");
        assert!(searched.to_string().contains("ledger/ledger.py"));
        for (name, args) in [
            ("diagnostics", json!({ "path": file })),
            ("lsp", json!({ "action": "documentSymbols", "path": file })),
            ("open", json!({ "path": file })),
        ] {
            let reply = tool(&mut rpc, name, &args);
            let why = failure(&reply);
            assert!(
                !why.contains("absolute") && !why.contains("outside"),
                "{name} must accept {file}: {why}"
            );
        }
    }
    let file = real_root
        .join("ledger/ledger.py")
        .to_string_lossy()
        .into_owned();
    let (rev, _) = rpc.read_rev("ledger/ledger.py");
    let edited = tool(
        &mut rpc,
        "edit",
        &json!({"path": file, "oldText": "1", "newText": "2", "expectedRevision": rev}),
    );
    assert_eq!(failure(&edited), "", "{edited}");
    let created = real_root
        .join("ledger/new.py")
        .to_string_lossy()
        .into_owned();
    let wrote = tool(
        &mut rpc,
        "write",
        &json!({"path": created, "content": "N = 0\n", "expectedRevision": "absent"}),
    );
    assert_eq!(failure(&wrote), "", "{wrote}");
    assert_eq!(
        std::fs::read_to_string(real_root.join("ledger/ledger.py")).unwrap(),
        "TOTAL = 2\n"
    );
    assert_eq!(
        std::fs::read_to_string(real_root.join("ledger/new.py")).unwrap(),
        "N = 0\n"
    );

    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "s").unwrap();
    let escape = format!(
        "{}/../{}/secret.txt",
        real_root.display(),
        outside.path().file_name().unwrap().to_string_lossy()
    );
    for refused in [
        outside
            .path()
            .join("secret.txt")
            .to_string_lossy()
            .into_owned(),
        escape,
        real_root.join(".git/config").to_string_lossy().into_owned(),
    ] {
        let reply = tool(&mut rpc, "read", &json!({ "path": refused }));
        assert_ne!(failure(&reply), "", "{refused} must be refused: {reply}");
    }

    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();
}
