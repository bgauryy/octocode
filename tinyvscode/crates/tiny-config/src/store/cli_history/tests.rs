use std::path::Path;

use super::{
    CliHistoryEntry, CliHistoryTurn, MAX_CLI_ENTRY_BYTES, MAX_CLI_HISTORY, MAX_CLI_TEXT_BYTES,
};
use crate::Store;

fn entry(id: &str, folder: &Path, updated: u64) -> CliHistoryEntry {
    CliHistoryEntry {
        id: id.into(),
        workspace: CliHistoryEntry::workspace_key(folder),
        cwd: folder.into(),
        provider: "claude".into(),
        resume: Some(format!("resume-{id}")),
        title: format!("title {id}"),
        turns: vec![CliHistoryTurn {
            prompt: "ping".into(),
            reply: "pong".into(),
            outcome: "done".into(),
        }],
        created: updated,
        updated,
        archived: false,
    }
}

#[test]
fn cli_history_round_trips_archive_restore_delete_and_reopen() {
    let home = tempfile::tempdir().unwrap();
    let (a, b) = (Path::new("/work/a"), Path::new("/work/b"));
    {
        let (store, _) = Store::open(home.path()).unwrap();
        store.save_cli_history(&entry("1", a, 10)).unwrap();
        store.save_cli_history(&entry("2", a, 20)).unwrap();
        store.save_cli_history(&entry("3", b, 30)).unwrap();
        let mut changed = entry("1", a, 40);
        changed.turns[0].reply = "pong again".into();
        store.save_cli_history(&changed).unwrap();
        let ids: Vec<_> = store.cli_history(a).unwrap();
        assert_eq!(
            ids.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            ["1", "2"],
            "one folder, newest first, upsert by id"
        );
        assert_eq!(ids[0].turns[0].reply, "pong again");
        assert!(store.set_cli_history_archived("2", true).unwrap());
        assert!(!store.set_cli_history_archived("missing", true).unwrap());
    }
    let (store, _) = Store::open(home.path()).unwrap();
    let saved = store.cli_history(a).unwrap();
    assert_eq!(saved.len(), 2, "entries survive reopening the store");
    assert!(saved.iter().any(|e| e.id == "2" && e.archived));
    assert_eq!(saved[0].resume.as_deref(), Some("resume-1"));
    assert!(store.set_cli_history_archived("2", false).unwrap());
    assert!(store.cli_history(a).unwrap().iter().all(|e| !e.archived));
    assert!(store.remove_cli_history("2").unwrap());
    assert!(!store.remove_cli_history("2").unwrap());
    assert_eq!(store.cli_history(a).unwrap().len(), 1);
    assert_eq!(store.cli_history(b).unwrap().len(), 1);
}

#[test]
fn cli_history_keeps_its_count_bound_and_drops_unarchived_oldest_first() {
    let home = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(home.path()).unwrap();
    let folder = Path::new("/work/a");
    let mut oldest = entry("old", folder, 0);
    oldest.archived = true;
    store.save_cli_history(&oldest).unwrap();
    for n in 1..=MAX_CLI_HISTORY as u64 + 5 {
        store
            .save_cli_history(&entry(&n.to_string(), folder, n))
            .unwrap();
    }
    let kept = store.cli_history(folder).unwrap();
    assert_eq!(kept.len(), MAX_CLI_HISTORY);
    assert!(kept.iter().any(|e| e.id == "old"), "archived survives");
    assert!(
        !kept.iter().any(|e| e.id == "1"),
        "oldest unarchived pruned"
    );
    assert_eq!(kept[0].id, (MAX_CLI_HISTORY as u64 + 5).to_string());
}

#[test]
fn a_saved_entry_fits_its_byte_bounds_and_keeps_the_newest_turn() {
    let home = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(home.path()).unwrap();
    let folder = Path::new("/work/a");
    let mut big = entry("big", folder, 1);
    let long = "é\0\"".repeat(MAX_CLI_TEXT_BYTES);
    big.turns = (0..20)
        .map(|n| CliHistoryTurn {
            prompt: format!("turn {n}"),
            reply: long.clone(),
            outcome: "done".into(),
        })
        .collect();
    store.save_cli_history(&big).unwrap();
    let saved = &store.cli_history(folder).unwrap()[0];
    assert!(serde_json::to_vec(saved).unwrap().len() <= MAX_CLI_ENTRY_BYTES);
    let bytes: usize = saved
        .turns
        .iter()
        .map(|t| t.prompt.len() + t.reply.len() + t.outcome.len())
        .sum();
    assert!(bytes <= MAX_CLI_ENTRY_BYTES, "{bytes}");
    assert!(
        saved
            .turns
            .iter()
            .all(|t| t.reply.len() <= MAX_CLI_TEXT_BYTES)
    );
    assert_eq!(saved.turns.last().unwrap().prompt, "turn 19");
}
