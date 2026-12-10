//! Incremental invalidation, oracle correctness, and latency tests for [`SparseCheckpoints`].

use std::fmt::Write as _;
use std::time::Instant;

use super::{CHECKPOINT_STRIDE, SparseCheckpoints};
use crate::editor::buffer::PieceBuffer;
use crate::editor::files::Editor;
use crate::editor::highlight::State;

fn make_rust_editor(lines: usize) -> (tempfile::TempDir, std::path::PathBuf, String, Editor) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("bench.rs");
    let mut source = String::with_capacity(lines * 45);
    for i in 0..lines {
        let _ = writeln!(source, "pub fn compute_item_{i:06}() -> u64 {{ {i} }}");
    }
    std::fs::write(&path, &source).unwrap();
    let editor = Editor::open(&path).unwrap();
    (dir, path, source, editor)
}

fn oracle_state(editor: &Editor, target_line: usize) -> State {
    SparseCheckpoints::default().state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        editor.language.as_ref(),
    )
}

#[test]
fn sparse_checkpoints_retains_prefix_and_matches_oracle_on_100k_lines() {
    let (_dir, _path, source, mut editor) = make_rust_editor(100_000);
    assert!(source.len() >= 4_000_000);
    let lang = editor.language.clone();
    assert!(lang.is_some());

    let target_line = 90_000usize;
    let expected_cp = target_line / CHECKPOINT_STRIDE;
    let warm = editor.view.sparse_checkpoints.state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        lang.as_ref(),
    );
    assert_eq!(warm, State::Code);
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_cp + 1
    );
    assert_eq!(
        editor.view.sparse_checkpoints.recomputed_checkpoints(),
        u64::try_from(expected_cp).unwrap()
    );

    // 10 single-character keystrokes at line 90,000 retain prefix checkpoints 0..=351.
    let now = Instant::now();
    for _ in 0..10 {
        let (byte_off, _) = editor.buf.line_start_offsets(target_line);
        editor.apply_byte_edit(byte_off..byte_off, " ", now);
        assert_eq!(
            editor.view.sparse_checkpoints.cached_checkpoints_len(),
            expected_cp + 1
        );
        let st = editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        );
        assert_eq!(st, State::Code);
    }
    assert_eq!(
        editor.view.sparse_checkpoints.recomputed_checkpoints(),
        u64::try_from(expected_cp).unwrap()
    );

    // Toggle unclosed `/* ` at line 89,900 (same stride) and line 89,000 (earlier stride).
    let (line_89900, _) = editor.buf.line_start_offsets(89_900);
    editor.apply_byte_edit(line_89900..line_89900, "/* ", now);
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_cp + 1
    );
    let st_open = editor.view.sparse_checkpoints.state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        lang.as_ref(),
    );
    assert_eq!(st_open, State::BlockComment);
    assert_eq!(st_open, oracle_state(&editor, target_line));

    editor.apply_byte_edit(line_89900..line_89900 + 3, "", now);
    let st_closed = editor.view.sparse_checkpoints.state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        lang.as_ref(),
    );
    assert_eq!(st_closed, State::Code);
    assert_eq!(st_closed, oracle_state(&editor, target_line));

    let (line_89000, _) = editor.buf.line_start_offsets(89_000);
    let before_recomp = editor.view.sparse_checkpoints.recomputed_checkpoints();
    editor.apply_byte_edit(line_89000..line_89000, "/* ", now);
    let expected_retained = (89_000 / CHECKPOINT_STRIDE) + 1;
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_retained
    );
    let st_earlier = editor.view.sparse_checkpoints.state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        lang.as_ref(),
    );
    assert_eq!(st_earlier, State::BlockComment);
    assert_eq!(st_earlier, oracle_state(&editor, target_line));
    assert_eq!(
        editor.view.sparse_checkpoints.recomputed_checkpoints() - before_recomp,
        u64::try_from(expected_cp + 1 - expected_retained).unwrap()
    );
}

#[test]
fn sparse_checkpoints_100k_line_edits_reuse_the_viewport_state() {
    let (_dir, _path, source, mut editor) = make_rust_editor(100_000);
    assert!(source.len() >= 4_000_000);
    let lang = editor.language.clone();
    let target_line = 90_000usize;
    let now = Instant::now();

    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::Code
    );

    let computed = editor.view.sparse_checkpoints.recomputed_checkpoints();
    let mut samples = Vec::with_capacity(20);
    for _ in 0..20 {
        let (byte_off, _) = editor.buf.line_start_offsets(target_line);
        let t0 = Instant::now();
        editor.apply_byte_edit(byte_off..byte_off, " ", now);
        let st = editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        );
        samples.push(t0.elapsed());
        assert_eq!(st, State::Code);
        assert_eq!(
            editor.view.sparse_checkpoints.recomputed_checkpoints(),
            computed
        );
    }
    samples.sort_unstable();
    let median_ms = samples[10].as_secs_f64() * 1000.0;
    let p95_ms = samples[18].as_secs_f64() * 1000.0;
    eprintln!("HIGHLIGHT_EDIT_100K median_ms={median_ms:.3} p95_ms={p95_ms:.3}");
}

#[test]
fn sparse_checkpoints_tracks_undo_redo_reload_and_untracked_revision_fallback() {
    let (_dir, path, source, mut editor) = make_rust_editor(4_000);
    let lang = editor.language.clone();
    let target_line = 3_500usize;
    let expected_cp = target_line / CHECKPOINT_STRIDE;
    let now = Instant::now();

    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::Code
    );
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_cp + 1
    );

    // Edit at line 3,450, then undo and redo: prefix checkpoints 0..=13 remain cached.
    let (line_3450, _) = editor.buf.line_start_offsets(3_450);
    editor.apply_byte_edit(line_3450..line_3450, "/* ", now);
    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::BlockComment
    );
    assert!(editor.undo(now).is_some());
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_cp + 1
    );
    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::Code
    );
    assert!(editor.redo(now).is_some());
    assert_eq!(
        editor.view.sparse_checkpoints.cached_checkpoints_len(),
        expected_cp + 1
    );
    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::BlockComment
    );

    // Wholesale reload must invalidate all checkpoints and reflect new file contents.
    let reloaded = format!("/* reloaded comment\n{source}");
    std::fs::write(&path, &reloaded).unwrap();
    editor.reload().unwrap();
    assert!(editor.view.sparse_checkpoints.cached_checkpoints_len() <= 1);
    let st_reload = editor.view.sparse_checkpoints.state_at_line(
        &editor.buf,
        editor.revision,
        target_line,
        lang.as_ref(),
    );
    assert_eq!(st_reload, State::BlockComment);
    assert_eq!(st_reload, oracle_state(&editor, target_line));

    // Untracked wholesale revision jump without invalidate_* gracefully resets to fresh state.
    editor.buf = PieceBuffer::from_text(&source);
    editor.revision = editor.revision.wrapping_add(1);
    assert_eq!(
        editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            target_line,
            lang.as_ref(),
        ),
        State::Code
    );

    // Untracked revision gap followed by an incremental edit must conservatively reset.
    editor.revision = editor.revision.wrapping_add(1);
    editor.apply_byte_edit(line_3450..line_3450, " ", now);
    assert!(editor.view.sparse_checkpoints.cached_checkpoints_len() <= 1);
}
