use super::excludes_file;
use std::path::{Path, PathBuf};

#[test]
fn excludes_file_scopes_to_core_section_and_handles_quotes_spaces_and_tilde() {
    let home = Path::new("/Users/jane");
    let config = br#"
[user]
    excludesfile = /wrong/section
[core "sub"]
    excludesfile = /wrong/subsection
[Core]
    ; comment before value
    excludesFile = "~/Library/Application Support/git/ignore" # trailing comment
"#;
    assert_eq!(
        excludes_file(config, Some(home)),
        Some(PathBuf::from(
            "/Users/jane/Library/Application Support/git/ignore"
        ))
    );
}

#[test]
fn excludes_file_preserves_non_leading_tilde_such_as_windows_short_names() {
    let home = Path::new(r"C:\Users\RUNNER~1");
    let config = br#"
[core]
    excludesfile = "C:\\Users\\RUNNER~1\\.gitignore_global"
"#;
    assert_eq!(
        excludes_file(config, Some(home)),
        Some(PathBuf::from(r"C:\Users\RUNNER~1\.gitignore_global"))
    );
    let mid_tilde = b"[core]\nexcludesfile = /opt/backup~1/git/ignore\n";
    assert_eq!(
        excludes_file(mid_tilde, Some(Path::new("/home/u"))),
        Some(PathBuf::from("/opt/backup~1/git/ignore"))
    );
}

#[test]
fn excludes_file_ignores_unclosed_quotes_and_other_sections() {
    let unclosed = b"[core]\nexcludesfile = \"/unclosed\n";
    assert_eq!(excludes_file(unclosed, None), None);
    let outside = b"excludesfile = /top-level\n[alias]\nexcludesfile = /alias\n";
    assert_eq!(excludes_file(outside, None), None);
}
