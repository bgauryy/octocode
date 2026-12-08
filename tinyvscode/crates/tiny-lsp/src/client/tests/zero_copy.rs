//! Pinning tests for zero-copy `open_zero_copy` + `change_delta` incremental sync,
//! including a `> 2 MiB` document and `save.includeText: true` retained-text accuracy.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use super::{DELTA_SERVER, answer_of, python};
use crate::client::{EditDelta, OnDiagnostics, REQUEST_TIMEOUT, Server, quote_word};
use crate::features::{ChangeKind, Position, Range};
use crate::test_dir::TestDir;

struct DeltaHost {
    _dir: TestDir,
    server: Server,
    versions: Receiver<Option<i32>>,
    file: PathBuf,
}

fn delta_host(label: &str, sync: &Value) -> Option<DeltaHost> {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return None;
    };
    let dir = TestDir::new(label);
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), DELTA_SERVER).unwrap();
    let (reported, versions) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |_, version, _| {
        let _ = reported.send(version);
    });
    let line = format!("{python} server.py {}", quote_word(&sync.to_string()));
    let server = Server::start(&line, &root, on_diagnostics).unwrap();
    Some(DeltaHost {
        _dir: dir,
        server,
        versions,
        file: root.join("big.rs"),
    })
}

impl DeltaHost {
    fn inspect(&mut self, line: u32, full_text: bool) -> Value {
        let file = self.file.clone();
        let character = u32::from(full_text);
        let markdown = answer_of(|sent| {
            self.server
                .hover(&file, Position { line, character }, move |answer| {
                    let _ = sent.send(answer.unwrap().unwrap().markdown);
                })
                .unwrap();
        });
        serde_json::from_str(&markdown).unwrap()
    }

    fn reported_version(&self) -> Option<i32> {
        self.versions.recv_timeout(REQUEST_TIMEOUT).unwrap()
    }
}

#[test]
fn zero_copy_two_mib_document_sends_small_incremental_delta() {
    let Some(mut host) = delta_host("zero-copy-2mib", &json!(2)) else {
        return;
    };
    assert_eq!(
        host.server.capabilities().text_sync.change,
        ChangeKind::Incremental
    );
    assert!(
        !host
            .server
            .capabilities()
            .text_sync
            .save
            .is_some_and(|s| s.include_text)
    );

    let mut two_mib = String::with_capacity(2_300_000);
    let mut line_count = 0u32;
    while two_mib.len() <= 2 * 1024 * 1024 {
        let _ = writeln!(
            two_mib,
            "fn func_{line_count:05}() -> usize {{ {line_count} }}"
        );
        line_count += 1;
    }
    assert!(
        two_mib.len() > 2_097_152,
        "fixture must exceed 2 MiB, got {} bytes",
        two_mib.len()
    );

    let file = host.file.clone();
    host.server.open_zero_copy(&file, "rust", &two_mib).unwrap();
    assert_eq!(host.reported_version(), Some(1));
    assert!(
        host.server.has_zero_retained_text(&file),
        "incremental server without save.includeText must retain 0 duplicate bytes"
    );

    let target_line = line_count / 2;
    let delta = EditDelta {
        range: Range {
            start: Position {
                line: target_line,
                character: 3,
            },
            end: Position {
                line: target_line,
                character: 13,
            },
        },
        replacement: Arc::from("inserted_ident"),
    };
    host.server.change_delta(&file, &[delta], None).unwrap();
    assert_eq!(host.reported_version(), Some(2));
    assert_eq!(host.server.version(&file), Some(2));
    assert!(host.server.has_zero_retained_text(&file));

    let state = host.inspect(target_line, false);
    let changes = state["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["version"], json!(2));
    assert_eq!(
        changes[0]["contentChanges"],
        json!([{
            "range": {
                "start": { "line": target_line, "character": 3 },
                "end": { "line": target_line, "character": 13 }
            },
            "text": "inserted_ident"
        }])
    );
    let content_changes_bytes = changes[0]["contentChangesBytes"].as_u64().unwrap();
    let frame_bytes = changes[0]["frameBytes"].as_u64().unwrap();
    assert!(
        content_changes_bytes < 256,
        "incremental contentChanges payload must be < 256 bytes, got {content_changes_bytes}"
    );
    assert!(
        frame_bytes < 1024,
        "didChange wire frame must be tiny instead of 2 MiB, got {frame_bytes}"
    );
    assert_eq!(
        state["sampleLine"],
        json!(format!("fn inserted_ident() -> usize {{ {target_line} }}"))
    );
    let expected_len = two_mib.len() - "func_00000".len() + "inserted_ident".len();
    assert_eq!(state["docLen"].as_u64(), Some(expected_len as u64));
}

#[test]
fn change_delta_updates_retained_text_for_save_include_text_with_utf16_and_multiline() {
    let sync = json!({
        "openClose": true,
        "change": 2,
        "save": { "includeText": true }
    });
    let Some(mut host) = delta_host("save-include-text", &sync) else {
        return;
    };
    let initial = "fn main() {\r\n    let s = \"😀🎉\";\n    let x = 1;\n}\n";
    let file = host.file.clone();
    host.server.open_zero_copy(&file, "rust", initial).unwrap();
    assert_eq!(host.reported_version(), Some(1));
    assert!(
        !host.server.has_zero_retained_text(&file),
        "save.includeText=true must retain document text for didSave"
    );

    // On line 1 (`    let s = "😀🎉";`), `😀` occupies UTF-16 columns 13..15 and `🎉` 15..17.
    // Delta 1 replaces `🎉` with `🚀\n    // note` (multi-line UTF-16 edit).
    // Delta 2 then edits the shifted line 3 (`    let x = 1;`) to `    let y = 2;`.
    let deltas = [
        EditDelta {
            range: Range {
                start: Position {
                    line: 1,
                    character: 15,
                },
                end: Position {
                    line: 1,
                    character: 17,
                },
            },
            replacement: Arc::from("🚀\n    // note"),
        },
        EditDelta {
            range: Range {
                start: Position {
                    line: 3,
                    character: 8,
                },
                end: Position {
                    line: 3,
                    character: 13,
                },
            },
            replacement: Arc::from("y = 2"),
        },
    ];
    host.server.change_delta(&file, &deltas, None).unwrap();
    assert_eq!(host.reported_version(), Some(2));
    host.server.save(&file).unwrap();

    let expected_v2 = "fn main() {\r\n    let s = \"😀🚀\n    // note\";\n    let y = 2;\n}\n";
    let state = host.inspect(0, true);
    assert_eq!(state["text"].as_str(), Some(expected_v2));
    assert_eq!(state["saves"][0]["hasText"], json!(true));
    assert_eq!(state["saves"][0]["text"].as_str(), Some(expected_v2));

    // Also verify change_delta with explicit fallback_text updates retained text for didSave.
    let expected_v3 = "fn main() {\r\n    let s = \"😀🚀\n    // note\";\n    let z = 9;\n}\n";
    let delta_v3 = EditDelta {
        range: Range {
            start: Position {
                line: 3,
                character: 8,
            },
            end: Position {
                line: 3,
                character: 13,
            },
        },
        replacement: Arc::from("z = 9"),
    };
    host.server
        .change_delta(&file, &[delta_v3], Some(expected_v3))
        .unwrap();
    assert_eq!(host.reported_version(), Some(3));
    host.server.save(&file).unwrap();

    let state = host.inspect(0, true);
    assert_eq!(state["text"].as_str(), Some(expected_v3));
    assert_eq!(state["saves"][1]["text"].as_str(), Some(expected_v3));
}

#[test]
fn change_delta_handles_none_and_full_sync_without_fallback_text() {
    let none_sync = json!({ "openClose": true, "change": 0, "save": { "includeText": true } });
    let Some(mut none_host) = delta_host("delta-none", &none_sync) else {
        return;
    };
    let file = none_host.file.clone();
    none_host
        .server
        .open_zero_copy(&file, "rust", "let a = 1;\n")
        .unwrap();
    assert_eq!(none_host.reported_version(), Some(1));
    let delta = EditDelta {
        range: Range {
            start: Position {
                line: 0,
                character: 8,
            },
            end: Position {
                line: 0,
                character: 9,
            },
        },
        replacement: Arc::from("42"),
    };
    none_host
        .server
        .change_delta(&file, std::slice::from_ref(&delta), None)
        .unwrap();
    assert_eq!(none_host.server.version(&file), Some(1));
    none_host.server.save(&file).unwrap();
    let none_state = none_host.inspect(0, true);
    assert_eq!(none_state["changes"], json!([]));
    assert_eq!(none_state["saves"][0]["text"], json!("let a = 42;\n"));

    let Some(mut full_host) = delta_host("delta-full", &json!(1)) else {
        return;
    };
    let full_file = full_host.file.clone();
    full_host
        .server
        .open_zero_copy(&full_file, "rust", "let a = 1;\n")
        .unwrap();
    assert_eq!(full_host.reported_version(), Some(1));
    full_host
        .server
        .change_delta(&full_file, &[delta], None)
        .unwrap();
    assert_eq!(full_host.reported_version(), Some(2));
    let full_state = full_host.inspect(0, true);
    assert_eq!(full_state["text"], json!("let a = 42;\n"));
    assert_eq!(
        full_state["changes"][0]["contentChanges"],
        json!([{ "text": "let a = 42;\n" }])
    );
}
