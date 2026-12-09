use super::*;

fn drafts_of(texts: &[(&str, &str)]) -> Drafts {
    let drafts = Drafts::default();
    for (n, (path, text)) in texts.iter().enumerate() {
        drafts.keep(Path::new(path), n as u64, Arc::from(*text));
    }
    drafts
}

/// The loss this guards against: a panic ended the window and took every unsaved edit with
/// it. A crash now leaves the text in a folder, and the next start says where, once.
#[test]
fn a_crash_keeps_unsaved_text_and_the_next_start_says_where_once() {
    let home = tempfile::tempdir().unwrap();
    let drafts = drafts_of(&[
        ("/work/src/main.rs", "fn main() {}\n"),
        ("/work/notes.md", "é"),
    ]);
    report(
        home.path(),
        &entry("index out of bounds", Some("a.rs:1:2"), Some("main")),
        &drafts,
    );

    let log = std::fs::read_to_string(home.path().join(LOG)).unwrap();
    assert!(log.contains("panicked on thread main at a.rs:1:2: index out of bounds"));
    let told = take_report(home.path()).expect("the first start after the crash is told");
    assert!(told.contains("2 files"), "{told}");
    let folder = std::fs::read_dir(home.path().join(RECOVERY))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(told.contains(&*folder.to_string_lossy()), "{told}");
    assert!(log.contains(&*folder.to_string_lossy()));
    // Every text is there whole, and the index names the file each belongs to.
    let index: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(folder.join(INDEX)).unwrap()).unwrap();
    let mut kept: Vec<(String, String)> = index
        .iter()
        .map(|row| {
            let text = std::fs::read_to_string(folder.join(row["file"].as_str().unwrap()));
            (row["path"].as_str().unwrap().to_owned(), text.unwrap())
        })
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            ("/work/notes.md".to_owned(), "é".to_owned()),
            ("/work/src/main.rs".to_owned(), "fn main() {}\n".to_owned()),
        ]
    );
    // Told once: the second start says nothing, and the text stays.
    assert_eq!(take_report(home.path()), None);
    assert!(folder.join(INDEX).exists());
}

#[test]
fn a_crash_with_nothing_unsaved_writes_the_log_and_no_folder() {
    let home = tempfile::tempdir().unwrap();
    report(
        home.path(),
        &entry("two\nlines", None, None),
        &Drafts::default(),
    );
    let log = std::fs::read_to_string(home.path().join(LOG)).unwrap();
    assert_eq!(log.lines().count(), 1, "one crash is one line: {log}");
    assert!(log.contains("thread (unnamed) at (unknown): two lines"));
    assert!(!home.path().join(RECOVERY).exists());
    assert_eq!(take_report(home.path()), None);
}

#[test]
fn the_log_and_the_crash_folders_stay_bounded() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join(LOG);
    let line = "x".repeat(1024);
    let lines = usize::try_from(MAX_LOG_BYTES).unwrap() / line.len() + 8;
    for _ in 0..lines {
        append_log(&log, &line);
    }
    let size = std::fs::metadata(&log).unwrap().len();
    assert!(size <= MAX_LOG_BYTES + 2 * line.len() as u64, "{size}");

    // More crashes than are kept: a start removes the oldest, and nothing that is not a
    // crash folder.
    let recovery = home.path().join(RECOVERY);
    let draft = [(PathBuf::from("/work/a.rs"), Arc::<str>::from("a"))];
    for stamp in 0..KEPT_CRASHES as u64 + 3 {
        write_drafts(home.path(), 1_000 + stamp, &draft).unwrap();
    }
    std::fs::create_dir(recovery.join("mine")).unwrap();
    assert!(take_report(home.path()).is_some());
    let mut left: Vec<String> = std::fs::read_dir(&recovery)
        .unwrap()
        .map(|found| found.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left.len(), KEPT_CRASHES + 1, "{left:?}");
    assert!(left.contains(&"mine".to_owned()));
    assert!(
        left[0].starts_with("1003-"),
        "the three oldest went: {left:?}"
    );
}

#[test]
fn drafts_follow_what_is_still_unsaved() {
    let drafts = drafts_of(&[("/work/a.rs", "a"), ("/work/b.rs", "b")]);
    assert!(drafts.has(Path::new("/work/a.rs"), 0));
    assert!(
        !drafts.has(Path::new("/work/a.rs"), 7),
        "another revision is not kept yet"
    );
    drafts.retain(|path| path.ends_with("b.rs"));
    assert!(!drafts.has(Path::new("/work/a.rs"), 0));
    assert_eq!(drafts.taken().len(), 1);
    drafts.retain(|_| false);
    assert!(drafts.is_empty());
    // A hook on the thread that holds the drafts takes nothing rather than waiting.
    let held = drafts.texts();
    assert!(drafts.taken().is_empty());
    drop(held);
}

#[cfg(unix)]
#[test]
fn kept_text_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;

    let home = tempfile::tempdir().unwrap();
    let draft = [(PathBuf::from("/work/secret.env"), Arc::<str>::from("KEY=1"))];
    let folder = write_drafts(home.path(), 42, &draft).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join("0-secret.env")), 0o600);
}
