use std::fmt::Write;
use std::path::Path;

use super::super::{MAX_EDITOR_BYTES, MAX_VIEWER_BYTES, Opened, open};
use super::*;
use crate::editor::highlight::{State, builtin_shared, line_states};

#[test]
fn files_open_for_editing_or_read_only_by_size_and_content() {
    let dir = tempfile::TempDir::new().unwrap();
    let small = dir.path().join("small.txt");
    std::fs::write(&small, "one\n").unwrap();
    assert!(matches!(open(&small, None).unwrap(), Opened::Editor(_)));

    // Just over the editing limit: read-only, with every line reachable.
    let big = dir.path().join("big.txt");
    let line = "0123456789abcde\n";
    let count = usize::try_from(MAX_EDITOR_BYTES).unwrap() / line.len() + 1;
    std::fs::write(&big, line.repeat(count)).unwrap();
    let Opened::Viewer(viewer) = open(&big, None).unwrap() else {
        panic!("a file over the editing limit opens in the viewer");
    };
    assert_eq!(viewer.lines(), count);
    assert_eq!(viewer.line(0), "0123456789abcde");
    assert_eq!(viewer.line(count - 1), "0123456789abcde");
    assert_eq!(viewer.title(), "big.txt (read-only)");

    // Text that is not UTF-8 is shown, not refused; a binary file is refused.
    let latin = dir.path().join("latin1.txt");
    std::fs::write(&latin, b"caf\xe9\r\nsecond").unwrap();
    let Opened::Viewer(viewer) = open(&latin, None).unwrap() else {
        panic!("text that is not UTF-8 opens in the viewer");
    };
    assert_eq!(viewer.lines(), 2);
    assert!(viewer.line(0).starts_with("caf"));
    assert_eq!(viewer.line(1), "second");

    let binary = dir.path().join("image.bin");
    std::fs::write(&binary, [0x89, b'P', b'N', b'G', 0, 0, 1]).unwrap();
    let err = open(&binary, None).unwrap_err().to_string();
    assert!(err.contains("binary file"), "{err}");

    let huge = dir.path().join("huge.log");
    let file = std::fs::File::create(&huge).unwrap();
    file.set_len(MAX_VIEWER_BYTES + 1).unwrap();
    let err = open(&huge, None).unwrap_err().to_string();
    assert!(err.contains("MiB"), "{err}");
}

/// A `WebAssembly` module opens read-only as a listing, not as text and not refused; a file
/// that only starts as one is refused by name.
#[test]
fn a_wasm_module_opens_as_a_listing() {
    let plugin =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-todo/plugin.wasm");
    let Opened::Viewer(viewer) = open(&plugin, None).unwrap() else {
        panic!("a module opens in the viewer");
    };
    assert_ne!(viewer.note, NOT_EDITABLE);
    let lines: Vec<&str> = (0..viewer.lines()).map(|at| viewer.line(at)).collect();
    assert!(lines[0].starts_with("(module"), "{lines:?}");
    // What every plugin with a runtime exports (`validate_wasm_contract`).
    for part in [
        r#"  (export "memory" (memory "#,
        r#"  (export "tiny_alloc" (func "#,
        "  (func ",
    ] {
        assert!(lines.iter().any(|line| line.starts_with(part)), "{part}");
    }
    assert!(
        lines
            .iter()
            .any(|line| line.trim_start().starts_with("local.get "))
    );

    let dir = tempfile::TempDir::new().unwrap();
    let cut = dir.path().join("cut.wasm");
    std::fs::write(&cut, b"\0asm\x01\0\0\0\x01").unwrap();
    let err = format!("{:#}", open(&cut, None).unwrap_err());
    assert!(err.contains("not a valid WebAssembly module"), "{err}");
}

#[test]
fn viewer_lines_with_and_without_a_final_newline() {
    let path = Path::new("x");
    let viewer = Viewer::new(path, "a\nbb\n".to_owned(), None);
    assert_eq!((viewer.lines(), viewer.line(1)), (2, "bb"));
    let viewer = Viewer::new(path, "a\nbb".to_owned(), None);
    assert_eq!((viewer.lines(), viewer.line(1)), (2, "bb"));
    let viewer = Viewer::new(path, String::new(), None);
    assert_eq!((viewer.lines(), viewer.line(0)), (1, ""));
    let viewer = Viewer::new(path, "\n".to_owned(), None);
    assert_eq!((viewer.lines(), viewer.line(0)), (1, ""));
    assert_eq!(
        Viewer::new(path, "long line\nx".to_owned(), None).longest,
        10
    );
}

#[test]
fn a_viewer_is_colored_again_off_the_ui_thread() {
    let path = Path::new("x.rs");
    let rust = builtin_shared(path);
    let mut viewer = Viewer::new(path, "a /* x\ny */\n".to_owned(), None);
    assert!(viewer.colored_in(None) && !viewer.index.has_states());
    let job = viewer.recolor_job(rust.clone());
    assert!(viewer.recolor(std::thread::spawn(job).join().unwrap()));
    assert!(viewer.colored_in(rust.as_deref()) && viewer.index.has_states());
    assert_eq!(
        viewer.index.state_at(&viewer.text, rust.as_deref(), 0),
        State::Code
    );
    assert_eq!(
        viewer.index.state_at(&viewer.text, rust.as_deref(), 1),
        State::BlockComment
    );
    // A job made for other text is not taken.
    let other = Viewer::new(path, "a /* x\ny */\n".to_owned(), None);
    assert!(!viewer.recolor(other.recolor_job(None)()));
    assert!(viewer.colored_in(rust.as_deref()));
}

#[test]
fn viewer_selection_extend_select_all_and_copy_byte_cap() {
    let path = Path::new("trace.log");
    let mut viewer = Viewer::new(path, "zero\none\ntwo\nthree\n".to_owned(), None);
    assert!(viewer.selected_range().is_none());

    viewer.select_line(2, false);
    assert_eq!(viewer.selected_range(), Some(2..=2));
    assert_eq!(
        viewer.selected_text_capped(),
        Some(("two".to_owned(), false))
    );

    viewer.select_line(0, true);
    assert_eq!(viewer.selected_range(), Some(0..=2));
    assert_eq!(
        viewer.selected_text_capped(),
        Some(("zero\none\ntwo".to_owned(), false))
    );

    viewer.select_all();
    assert_eq!(viewer.selected_range(), Some(0..=3));
    viewer.clear_selection();
    assert!(viewer.selected_text_capped().is_none());

    // Oversized copy (> 1 MiB) is truncated cleanly on a UTF-8 boundary across checkpoints.
    let big_line = format!("{}\n", "é".repeat(1024));
    let mut big_viewer = Viewer::new(path, big_line.repeat(600), None);
    big_viewer.select_all();
    let (copied, truncated) = big_viewer.selected_text_capped().expect("capped copy");
    assert!(truncated);
    assert!(copied.len() <= MAX_VIEWER_COPY_BYTES);
    assert!(!copied.contains('\u{fffd}'));
}

#[test]
fn sparse_checkpoints_match_dense_lines_and_states_across_boundaries_and_shrink_memory() {
    let path = Path::new("large.rs");
    let rust = builtin_shared(path).expect("built-in Rust highlighter");

    // Build 700 lines spanning 3 checkpoint boundaries (`0`, `256`, `512`) with multiline
    // block comments and raw strings crossing checkpoint boundaries plus CRLF lines.
    let mut source = String::new();
    for i in 0..700 {
        match i {
            250 => source.push_str("let start_comment = 1; /* crosses 256 boundary\r\n"),
            262 => source.push_str("end of comment */ let resumed = 2;\n"),
            508 => source.push_str("let raw = r#\"crosses 512 boundary\n"),
            520 => source.push_str("end raw\"#;\r\n"),
            _ => {
                let _ = writeln!(source, "fn item_{i}() -> usize {{ {i} }}");
            }
        }
    }
    let raw_ptr = source.as_ptr();
    let expected_lines: Vec<String> = source.lines().map(str::to_owned).collect();
    let expected_states = line_states(&rust, &source);

    let mut viewer = Viewer::new(path, source, Some(rust.clone()));
    // Ownership moves without copying the backing UTF-8 buffer.
    assert_eq!(viewer.text.as_ptr(), raw_ptr);
    assert_eq!(viewer.lines(), expected_lines.len());

    for (idx, (want_line, want_state)) in expected_lines
        .iter()
        .zip(expected_states.iter())
        .enumerate()
    {
        assert_eq!(viewer.line(idx), want_line, "line mismatch at {idx}");
        assert_eq!(
            viewer.index.state_at(&viewer.text, Some(&rust), idx),
            *want_state,
            "state mismatch at {idx}"
        );
    }

    // Random viewport window jumps across checkpoint boundaries match dense states.
    for start in [640usize, 252, 510, 0, 511] {
        let range = start..(start + 20).min(viewer.lines());
        viewer
            .window
            .ensure(&viewer.index, &viewer.text, Some(&rust), &range);
        for idx in range {
            let (got_line, got_state) = viewer.window.get(&viewer.text, idx);
            assert_eq!(got_line, expected_lines[idx]);
            assert_eq!(got_state, expected_states[idx]);
        }
    }

    // Pathological newline-dense buffer: sparse index uses < 1% of dense `u32 + State` storage.
    let newline_lines = CHECKPOINT_STRIDE * 400; // 102,400 lines
    let dense_bytes = newline_lines * (size_of::<u32>() + size_of::<State>());
    let sparse_viewer = Viewer::new(path, "\n".repeat(newline_lines), Some(rust));
    assert_eq!(sparse_viewer.lines(), newline_lines);
    assert!(
        sparse_viewer.index.heap_bytes() * 100 < dense_bytes,
        "sparse index ({} B) must be < 1% of dense index ({dense_bytes} B)",
        sparse_viewer.index.heap_bytes()
    );
}
