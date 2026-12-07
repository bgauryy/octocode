use std::path::Path;

use super::super::{MAX_EDITOR_BYTES, MAX_VIEWER_BYTES, Opened, open};
use super::*;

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

#[test]
fn viewer_lines_with_and_without_a_final_newline() {
    let path = Path::new("x");
    let viewer = Viewer::new(path, "a\nbb\n".to_owned(), None);
    assert_eq!((viewer.lines(), viewer.line(1)), (2, "bb"));
    let viewer = Viewer::new(path, "a\nbb".to_owned(), None);
    assert_eq!((viewer.lines(), viewer.line(1)), (2, "bb"));
    let viewer = Viewer::new(path, String::new(), None);
    assert_eq!((viewer.lines(), viewer.line(0)), (1, ""));
    assert_eq!(
        Viewer::new(path, "long line\nx".to_owned(), None).longest,
        10
    );
}

#[test]
fn a_viewer_is_colored_again_off_the_ui_thread() {
    let path = Path::new("x.rs");
    let rust = crate::editor::highlight::builtin_shared(path);
    let mut viewer = Viewer::new(path, "a /* x\ny */\n".to_owned(), None);
    assert!(viewer.colored_in(None) && viewer.states.is_none());
    let job = viewer.recolor_job(rust.clone());
    assert!(viewer.recolor(std::thread::spawn(job).join().unwrap()));
    assert!(viewer.colored_in(rust.as_deref()));
    assert_eq!(viewer.states.as_ref().map(Vec::len), Some(2));
    // A job made for other text is not taken.
    let other = Viewer::new(path, "a /* x\ny */\n".to_owned(), None);
    assert!(!viewer.recolor(other.recolor_job(None)()));
    assert!(viewer.colored_in(rust.as_deref()));
}
