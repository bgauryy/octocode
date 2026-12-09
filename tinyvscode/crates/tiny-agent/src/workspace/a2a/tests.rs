use std::path::Path;

use serde_json::json;

use super::*;
use crate::memory::{MemoryKind, RepoMemoryStore, SearchInput, UpsertInput};
use crate::tools::validate;

fn temp_dir() -> tempfile::TempDir {
    let parent =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-a2a-tests");
    fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

#[test]
fn git_worktree_shares_a2a_hub_and_repo_memory_while_isolating_other_repos() {
    let base = temp_dir();
    let home = base.path().join("home");
    let main_repo = base.path().join("repo-main");
    let wt_slot = base.path().join("sandboxes/bucket/slot-a/tree");
    let other_repo = base.path().join("repo-other");

    let git_common = main_repo.join(".git");
    let git_wt_dir = git_common.join("worktrees/slot-a");
    fs::create_dir_all(&git_wt_dir).unwrap();
    fs::write(git_common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(git_wt_dir.join("commondir"), "../..\n").unwrap();
    fs::create_dir_all(&wt_slot).unwrap();
    fs::write(
        wt_slot.join(".git"),
        format!("gitdir: {}\n", git_wt_dir.display()),
    )
    .unwrap();
    fs::create_dir_all(other_repo.join(".git")).unwrap();
    fs::write(other_repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();

    // Seed source file in both main and worktree to verify live per-tree citation check + shared DB.
    fs::write(main_repo.join("lib.rs"), "pub fn run() {}\n").unwrap();
    fs::write(wt_slot.join("lib.rs"), "pub fn run() {}\n").unwrap();

    let hub_main = A2AHub::open(&home, &main_repo).unwrap();
    let hub_wt = A2AHub::open(&home, &wt_slot).unwrap();
    let hub_other = A2AHub::open(&home, &other_repo).unwrap();

    let lead = PeerContext {
        id: "lead",
        role: "main-agent",
        model: Some("claude-sonnet"),
        secret: Some("TOP_SECRET_KEY"),
    };
    let worker = PeerContext {
        id: "wt-worker",
        role: "worktree-agent",
        model: Some("gpt-5"),
        secret: None,
    };

    hub_main
        .execute(
            &lead,
            &json!({"action": "peers", "status": "busy", "task": "Coordinate API refactor", "paths": ["src/api"]}),
        )
        .unwrap();
    let wt_peers = hub_wt
        .execute(
            &worker,
            &json!({"action": "peers", "status": "available", "task": "Verify tests"}),
        )
        .unwrap();
    assert_eq!(wt_peers["self"]["worktree"], "worktree:slot-a");
    assert_eq!(wt_peers["peers"].as_array().unwrap().len(), 2);

    // Other repo stays 100% isolated.
    let other_digest = hub_other.context_digest("outsider").unwrap();
    assert!(other_digest["peers"].as_array().unwrap().is_empty());

    // RepoMemoryStore also shares verified chunks across main + linked worktree!
    let mem_main = RepoMemoryStore::open(&home, &main_repo).unwrap();
    mem_main
        .upsert(&UpsertInput {
            id: "api-entry",
            kind: MemoryKind::Architecture,
            topic: "Entry point",
            fact: "`run` in `lib.rs:1` owns startup.",
            citations: &["lib.rs:1".to_owned()],
            secret: None,
        })
        .unwrap();
    let mem_wt = RepoMemoryStore::open(&home, &wt_slot).unwrap();
    let found = mem_wt
        .search(&SearchInput {
            query: "startup run",
            kind: None,
            path: None,
            limit: 5,
        })
        .unwrap();
    assert_eq!(found["chunks"][0]["id"], "api-entry");
    assert_eq!(found["chunks"][0]["citationStatus"], "verified");
}

#[test]
fn a2a_enforces_schema_request_kpis_idempotency_once_delivery_reply_and_shared_dag() {
    let base = temp_dir();
    let hub = A2AHub::open(&base.path().join("home"), &base.path().join("ws")).unwrap();
    let a2a_schema = schema();

    let lead = PeerContext {
        id: "lead",
        role: "orchestrator",
        model: None,
        secret: Some("MY_API_SECRET"),
    };
    let sub = PeerContext {
        id: "reviewer",
        role: "specialist",
        model: None,
        secret: None,
    };

    // Request WITHOUT goals/KPIs is rejected!
    let bad_req = json!({
        "action": "send",
        "to": "reviewer",
        "kind": "request",
        "summary": "Check auth"
    });
    assert!(validate(&a2a_schema, &bad_req, "args").is_ok());
    assert!(hub.execute(&lead, &bad_req).is_err());

    // Secret in summary is rejected!
    assert!(
        hub.execute(
            &lead,
            &json!({"action": "send", "to": "reviewer", "kind": "finding", "summary": "Key MY_API_SECRET"})
        )
        .is_err()
    );

    // Valid structured request with plan, goals, kpis, references + idempotency key:
    let req_args = json!({
        "action": "send",
        "to": "reviewer",
        "kind": "request",
        "summary": "Audit token expiry edge cases",
        "plan": "1. Read auth.rs:1-80; 2. Check clock skew handling; do not edit.",
        "goals": "Confirm zero panic or bypass on expired tokens",
        "kpis": ["100% of token branches cited by path:line", "Explicit pass/fail on clock skew"],
        "references": ["src/auth.rs:12", "src/auth.rs:44"],
        "key": "req-auth-1"
    });
    assert!(validate(&a2a_schema, &req_args, "args").is_ok());
    let sent1 = hub.execute(&lead, &req_args).unwrap();
    let sent2 = hub.execute(&lead, &req_args).unwrap();
    assert_eq!(sent2["deduplicated"], true);
    let msg_id = sent1["message"]["id"].as_u64().unwrap();
    let ctx_id = sent1["message"]["contextId"].as_str().unwrap().to_owned();

    // Between-round `drain_undelivered` delivers once without re-delivering on subsequent rounds,
    // while keeping `replyRequired` unread in `inbox` until `reply` completes it!
    let drained1 = hub.drain_undelivered("reviewer").unwrap();
    assert_eq!(drained1.len(), 1);
    assert!(hub.drain_undelivered("reviewer").unwrap().is_empty());
    assert_eq!(hub.context_digest("reviewer").unwrap()["unreadCount"], 1);

    // Reviewer replies with outcome + KPI results -> atomically acks parent & inherits contextId!
    let reply_args = json!({
        "action": "reply",
        "replyTo": msg_id,
        "outcome": "completed",
        "summary": "Clock skew checked; 30s leeway enforced.",
        "kpis": ["met: 2/2 branches cited", "met: skew capped at 30s"],
        "references": ["src/auth.rs:48"]
    });
    assert!(validate(&a2a_schema, &reply_args, "args").is_ok());
    let rep = hub.execute(&sub, &reply_args).unwrap();
    assert_eq!(rep["message"]["contextId"], ctx_id);
    assert_eq!(hub.context_digest("reviewer").unwrap()["unreadCount"], 0);
    assert_eq!(hub.context_digest("lead").unwrap()["unreadCount"], 1);

    // Shared persistent DAG: set -> claim -> complete -> downstream ready!
    let set_dag = json!({
        "action": "tasks",
        "taskAction": "set",
        "tasks": [
            {"id": "t1", "title": "Define trait", "paths": ["src/trait.rs"], "kpis": ["compiles"], "status": "pending"},
            {"id": "t2", "title": "Implement consumer", "paths": ["src/consumer.rs"], "dependsOn": ["t1"], "status": "pending"}
        ]
    });
    assert!(validate(&a2a_schema, &set_dag, "args").is_ok());
    let snap = hub.execute(&lead, &set_dag).unwrap();
    assert_eq!(snap["ready"], json!(["t1"]));
    assert_eq!(snap["blocked"], json!(["t2"]));

    let claimed = hub
        .execute(&sub, &json!({"action": "tasks", "taskAction": "claim"}))
        .unwrap();
    assert_eq!(claimed["claimed"], "t1");
    // Second claim while t1 is in_progress and t2 is blocked fails cleanly:
    assert!(
        hub.execute(&lead, &json!({"action": "tasks", "taskAction": "claim"}))
            .is_err()
    );
    let done = hub
        .execute(
            &sub,
            &json!({"action": "tasks", "taskAction": "update", "taskId": "t1", "taskStatus": "completed"}),
        )
        .unwrap();
    assert_eq!(done["ready"], json!(["t2"]));
}
