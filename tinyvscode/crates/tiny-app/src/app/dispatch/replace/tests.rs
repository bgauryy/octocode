use super::worker::Work;
use super::*;
use crate::app::Msg;
use crate::editor::files::Editor;
use eframe::egui;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use tiny_core::search::Query;

fn scratch() -> tempfile::TempDir {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../.octocode/tmp/tiny-leftovers");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}
fn work(root: &Path, query: Query) -> (Work, Receiver<Msg>, Sender<Decision>) {
    let (tx, rx) = channel();
    let (decisions, receiver) = channel();
    (
        Work {
            roots: vec![(root.to_owned(), false)],
            snapshots: BTreeMap::new(),
            query,
            replacement: "new".into(),
            token: Arc::new(AtomicBool::new(false)),
            decisions: receiver,
            tx,
            ctx: egui::Context::default(),
        },
        rx,
        decisions,
    )
}
fn drive(
    work: Work,
    rx: &Receiver<Msg>,
    decisions: &Sender<Decision>,
    mut on_candidate: impl FnMut(&Candidate) -> Decision,
) -> Outcome {
    let worker = std::thread::spawn(move || work.run());
    let outcome = loop {
        match rx
            .recv_timeout(Duration::from_secs(30))
            .expect("replacement worker progress")
        {
            Msg::ReplaceCandidate(candidate) => {
                decisions.send(on_candidate(&candidate)).unwrap();
            }
            Msg::Replaced { outcome, .. } => break outcome,
            _ => panic!("unexpected worker message"),
        }
    };
    worker.join().unwrap();
    outcome
}
fn query() -> Query {
    Query {
        text: "old".into(),
        ..Query::default()
    }
}

#[test]
fn entire_scope_is_replaced_beyond_display_limit_and_ignore_rules_hold() {
    let dir = scratch();
    std::fs::write(dir.path().join(".ignore"), "ignored.txt\n").unwrap();
    std::fs::write(dir.path().join("ignored.txt"), "old").unwrap();
    std::fs::write(dir.path().join("excluded.txt"), "old").unwrap();
    std::fs::write(dir.path().join("binary.dat"), b"old\0binary").unwrap();
    let count = tiny_core::search::MAX_MATCHES + 1;
    for i in 0..count {
        std::fs::write(dir.path().join(format!("{i}.txt")), "old").unwrap();
    }
    let mut query = query();
    query.exclude_globs.push("excluded.txt".into());
    let (work, rx, decisions) = work(dir.path(), query);
    let result = drive(work, &rx, &decisions, |_| Decision::Write);
    assert_eq!(result.saved, count);
    assert_eq!(result.hits, count);
    assert_eq!(result.skipped, 1);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(
        std::fs::read_to_string(dir.path().join(format!("{}.txt", count - 1))).unwrap(),
        "new"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("ignored.txt")).unwrap(),
        "old"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("excluded.txt")).unwrap(),
        "old"
    );
}

#[test]
fn changed_disk_and_cancelled_operations_preserve_source() {
    let dir = scratch();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let (work, rx, decisions) = work(dir.path(), query());
    let result = drive(work, &rx, &decisions, |_| {
        std::fs::write(&path, "concurrent edit").unwrap();
        Decision::Write
    });
    assert_eq!(result.saved, 0);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "concurrent edit");
    std::fs::write(&path, "old").unwrap();
    let (work, rx, decisions) = self::work(dir.path(), query());
    let result = drive(work, &rx, &decisions, |_| Decision::Cancel);
    assert!(result.cancelled);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
}

#[test]
fn unsaved_source_is_used_and_newer_edits_are_never_overwritten() {
    let dir = scratch();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "disk").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    editor.text = "unsaved old".into();
    editor.changed(Instant::now());
    let origin = Origin::Editor {
        id: editor.id,
        revision: editor.revision,
    };
    let candidate = Candidate {
        token: Arc::new(AtomicBool::new(false)),
        path: path.clone(),
        original: editor.text.clone(),
        updated: "unsaved new".into(),
        origin,
    };
    let mut tabs = vec![Tab::Editor(editor)];
    assert!(matches!(
        apply_candidate(&mut tabs, &candidate),
        Decision::Applied
    ));
    let Tab::Editor(ed) = &mut tabs[0] else {
        unreachable!()
    };
    assert_eq!(ed.text, "unsaved new");
    ed.undo(Instant::now());
    assert_eq!(ed.text, "unsaved old");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "disk");
    assert!(matches!(
        apply_candidate(&mut tabs, &candidate),
        Decision::Refused(_)
    ));
    tabs.clear();
    assert!(matches!(
        apply_candidate(&mut tabs, &candidate),
        Decision::Refused(_)
    ));
}

#[test]
fn nested_restricted_root_and_symlinks_are_not_modified() {
    let dir = scratch();
    let nested = dir.path().join("private");
    std::fs::create_dir(&nested).unwrap();
    let path = nested.join("a.txt");
    std::fs::write(&path, "old").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path, dir.path().join("link.txt")).unwrap();
    let (mut work, rx, decisions) = work(dir.path(), query());
    work.roots.push((nested, true));
    let result = drive(work, &rx, &decisions, |_| panic!("restricted candidate"));
    assert_eq!(result.saved, 0);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "old");
}

#[test]
fn read_only_write_failure_is_reported_without_losing_content() {
    let dir = scratch();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let original_permissions = std::fs::metadata(&path).unwrap().permissions();
    let mut readonly = original_permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&path, readonly).unwrap();
    let (work, rx, decisions) = work(dir.path(), query());
    let result = drive(work, &rx, &decisions, |_| Decision::Write);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
    std::fs::set_permissions(path, original_permissions).unwrap();
}

#[test]
fn invalid_include_filter_never_broadens_the_write_scope() {
    let dir = scratch();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let mut query = query();
    query.exclude_globs.push("+[".into());
    let (work, rx, decisions) = work(dir.path(), query);
    let result = drive(work, &rx, &decisions, |_| {
        panic!("invalid glob must fail before any edit")
    });
    assert_eq!(result.errors.len(), 1);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "old");
}

#[test]
fn worker_uses_unsaved_source_and_leaves_disk_for_normal_save() {
    let dir = scratch();
    let path = dir.path().join("source.txt");
    std::fs::write(&path, "disk without a match").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    editor.text = "old unsaved".into();
    editor.changed(Instant::now());
    let (mut work, rx, decisions) = work(dir.path(), query());
    work.snapshots.insert(
        path.clone(),
        Snapshot {
            id: editor.id,
            revision: editor.revision,
            text: editor.text.clone(),
        },
    );
    let mut tabs = vec![Tab::Editor(editor)];
    let outcome = drive(work, &rx, &decisions, |candidate| {
        apply_candidate(&mut tabs, candidate)
    });
    assert_eq!((outcome.buffers, outcome.saved, outcome.hits), (1, 0, 1));
    assert!(outcome.errors.is_empty());
    assert_eq!(
        tabs::editor_mut(&mut tabs, &path).unwrap().text,
        "new unsaved"
    );
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "disk without a match"
    );
}

#[test]
fn overlapping_trusted_roots_edit_each_source_once() {
    let dir = scratch();
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let path = nested.join("source.txt");
    std::fs::write(&path, "old").unwrap();
    let (mut work, rx, decisions) = work(dir.path(), query());
    work.roots.push((nested, false));
    work.replacement = "old old".into();
    let outcome = drive(work, &rx, &decisions, |_| Decision::Write);
    assert_eq!((outcome.saved, outcome.hits), (1, 1));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "old old");
}
