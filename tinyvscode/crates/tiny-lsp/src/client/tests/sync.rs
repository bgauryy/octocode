//! Document synchronization as the server negotiates it, against [`SYNC_SERVER`], which
//! keeps each document by applying what it is sent (range edits in UTF-16 units) and tells
//! its text and the notices it got back as the hover text.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use super::{SYNC_SERVER, answer_of, python};
use crate::client::{OnDiagnostics, REQUEST_TIMEOUT, Server, quote_word};
use crate::features::{ChangeKind, Position};
use crate::test_dir::TestDir;

/// [`SYNC_SERVER`] answering `initialize` with `sync` as its `textDocumentSync`, and the
/// versions of the problems it reports.
struct Synced {
    _dir: TestDir,
    server: Server,
    versions: Receiver<Option<i32>>,
    file: PathBuf,
}

fn synced(label: &str, sync: &Value) -> Option<Synced> {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return None;
    };
    let dir = TestDir::new(label);
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), SYNC_SERVER).unwrap();
    let (reported, versions) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |_, version, _| {
        let _ = reported.send(version);
    });
    let line = format!("{python} server.py {}", quote_word(&sync.to_string()));
    let server = Server::start(&line, &root, on_diagnostics).unwrap();
    Some(Synced {
        _dir: dir,
        server,
        versions,
        file: root.join("a.rs"),
    })
}

impl Synced {
    /// The server's text of the file and the notices it got, in order.
    fn state(&mut self) -> (Option<String>, Value) {
        let file = self.file.clone();
        let markdown = answer_of(|sent| {
            self.server
                .hover(&file, Position::default(), move |answer| {
                    let _ = sent.send(answer.unwrap().unwrap().markdown);
                })
                .unwrap();
        });
        let state: Value = serde_json::from_str(&markdown).unwrap();
        (
            state["text"].as_str().map(str::to_owned),
            state["log"].clone(),
        )
    }

    fn reported_version(&self) -> Option<i32> {
        self.versions.recv_timeout(REQUEST_TIMEOUT).unwrap()
    }
}

/// Editor texts in order: a multiline edit after a character outside the Basic
/// Multilingual Plane, then `\r\n`, a deletion of everything and a fresh text.
const EDITS: [&str; 5] = [
    "fn main() {\n    let s = \"😀😀\";\n    x\n}\n",
    "fn main() {\n    let s = \"😀é\n  y🎉\r\n z\";\n    x\n}\n",
    "fn main() {\r\n    let s = \"😀é\n  y🎉\r\n\r\n z\";\n}\n",
    "",
    "🎉 new\r\ntext",
];

#[test]
fn incremental_sync_sends_range_edits_the_server_applies_in_utf16() {
    let Some(mut synced) = synced("incremental", &json!({ "openClose": true, "change": 2 })) else {
        return;
    };
    assert_eq!(
        synced.server.capabilities().text_sync.change,
        ChangeKind::Incremental
    );
    let file = synced.file.clone();
    synced.server.open(&file, "rust", EDITS[0]).unwrap();
    assert_eq!(synced.reported_version(), Some(1));
    for (version, text) in (2..).zip(&EDITS[1..]) {
        synced.server.change(&file, text).unwrap();
        assert_eq!(synced.reported_version(), Some(version));
        assert_eq!(synced.server.version(&file), Some(version));
        let (server_text, _) = synced.state();
        assert_eq!(
            server_text.as_deref(),
            Some(*text),
            "after version {version}"
        );
    }
    // The same text again sends nothing and keeps the version.
    synced.server.change(&file, EDITS[4]).unwrap();
    let (_, log) = synced.state();
    assert_eq!(
        log,
        json!([
            ["open", 1],
            ["change", 2, "range"],
            ["change", 3, "range"],
            ["change", 4, "range"],
            ["change", 5, "range"]
        ])
    );
    assert_eq!(synced.server.version(&file), Some(5));
}

#[test]
fn full_sync_sends_the_whole_text_and_save_carries_none() {
    let Some(mut synced) = synced("full", &json!(1)) else {
        return;
    };
    let file = synced.file.clone();
    synced.server.open(&file, "rust", EDITS[0]).unwrap();
    synced.server.change(&file, EDITS[1]).unwrap();
    synced.server.save(&file).unwrap();
    let (text, log) = synced.state();
    assert_eq!(text.as_deref(), Some(EDITS[1]));
    assert_eq!(
        log,
        json!([["open", 1], ["change", 2, "full"], ["save", null]])
    );
}

#[test]
fn no_change_sync_sends_nothing_and_save_carries_the_latest_text() {
    let sync = json!({ "openClose": true, "change": 0, "save": { "includeText": true } });
    let Some(mut synced) = synced("none", &sync) else {
        return;
    };
    let file = synced.file.clone();
    synced.server.open(&file, "rust", EDITS[0]).unwrap();
    synced.server.change(&file, EDITS[1]).unwrap();
    synced.server.change(&file, EDITS[2]).unwrap();
    // The server was told no change, so its version stays the opened one.
    assert_eq!(synced.server.version(&file), Some(1));
    synced.server.save(&file).unwrap();
    synced.server.close(&file).unwrap();
    let (text, log) = synced.state();
    assert_eq!(text, None);
    assert_eq!(log, json!([["open", 1], ["save", EDITS[2]], ["close"]]));
}

#[test]
fn open_close_and_save_can_be_declined() {
    let sync = json!({ "openClose": false, "change": 2, "save": false });
    let Some(mut synced) = synced("declined", &sync) else {
        return;
    };
    let file = synced.file.clone();
    synced.server.open(&file, "rust", "x").unwrap();
    assert!(synced.server.is_open(&file));
    synced.server.save(&file).unwrap();
    synced.server.close(&file).unwrap();
    assert!(!synced.server.is_open(&file));
    let (text, log) = synced.state();
    assert_eq!((text, log), (None, json!([])));
}

#[test]
fn a_reopened_file_keeps_counting_its_versions_up() {
    let Some(mut synced) = synced("reopen", &json!(1)) else {
        return;
    };
    let file = synced.file.clone();
    synced.server.open(&file, "rust", EDITS[0]).unwrap();
    synced.server.change(&file, EDITS[1]).unwrap();
    synced.server.change(&file, EDITS[2]).unwrap();
    synced.server.close(&file).unwrap();
    assert_eq!(synced.server.version(&file), None, "closed");
    synced.server.open(&file, "rust", EDITS[3]).unwrap();
    assert_eq!(synced.server.version(&file), Some(4));
    let (_, log) = synced.state();
    assert_eq!(
        log,
        json!([
            ["open", 1],
            ["change", 2, "full"],
            ["change", 3, "full"],
            ["close"],
            ["open", 4]
        ])
    );
}

#[test]
fn a_change_the_server_missed_is_healed_by_the_whole_text_never_by_range_edits() {
    let Some(mut synced) = synced("stale", &json!({ "openClose": true, "change": 2 })) else {
        return;
    };
    let file = synced.file.clone();
    synced
        .server
        .open_zero_copy(&file, "rust", EDITS[0])
        .unwrap();
    // As when a change could not be queued: the server's copy is behind the editor's.
    synced.server.documents.get_mut(&file).unwrap().stale = true;
    let delta = crate::EditDelta {
        range: crate::features::Range::default(),
        replacement: "x".into(),
    };
    assert!(
        synced
            .server
            .change_delta(&file, std::slice::from_ref(&delta), None)
            .is_err()
    );
    assert!(synced.server.needs_full_text(&file));
    synced
        .server
        .change_delta(&file, &[delta], Some(EDITS[1]))
        .unwrap();
    assert!(!synced.server.needs_full_text(&file));
    let (text, log) = synced.state();
    assert_eq!(text.as_deref(), Some(EDITS[1]));
    assert_eq!(log, json!([["open", 1], ["change", 2, "full"]]));
}
