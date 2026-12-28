use super::*;
use crate::runtime::engine::cursors::{Registry, SavedWork};
use octocode_io::cancellation::Cancellation;
use octocode_runtime_base::cache::CONTINUATION_RETENTION;
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::id::ToolId;
use octocode_test_support::json_fixture;
use std::time::{Duration, Instant};

#[tokio::test]
async fn changed_plan_expires_disk_handles_before_execution_but_current_handles_reopen() {
    let home = tempfile::tempdir().unwrap();
    let runtime = super::super::construction_tests::runtime(
        home.path(),
        &[("OCTOCODE_STORAGE_MODE", "persistent")],
    );
    let access = page_replay_key("", &[], &[], None);
    let context = ExecutionContext {
        cancellation: Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(30)),
        response_window: None,
        github_credential: None,
    };
    let legacy = octocode_engine::digest::sha256(
        format!(
            "{}:{}:{}",
            runtime.config.identity_digest(),
            runtime.input.cwd.display(),
            octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT
        )
        .as_bytes(),
    );
    let previous = replay_policy(&runtime.config, &runtime.input.cwd, "another-build");
    let current = replay_policy(&runtime.config, &runtime.input.cwd, BUILD_IDENTITY);
    assert_eq!(current, runtime.page_replays.policy);
    let make = |policy| {
        Registry::scoped(
            octocode_runtime_base::cache::CacheConfig::derived(),
            Some(runtime.config.home.join("tmp").join("continuations")),
            String::into(policy),
        )
    };
    let mut expired_tokens = Vec::new();
    for (index, policy) in [legacy, previous, current.clone()].into_iter().enumerate() {
        let writer = make(policy.clone());
        let mut pending = writer.pending(access, None);
        for work in [
            SavedWork::ToolResume { index: Some(0) },
            SavedWork::Rows {
                indices: vec![0, 1],
            },
            SavedWork::ResponsePage {
                shape: Box::default(),
                rows: None,
                cursor: Cursor {
                    key: [1; 32],
                    digest: [2; 32],
                    length: 600,
                    offset: 2,
                },
                index: None,
            },
        ] {
            let token = pending.insert(
                ToolId::LocalFetch,
                json_fixture(r#"{"queries": [{"path": "must-not-be-read"}]}"#),
                work,
            );
            writer.retain(pending, &context).unwrap();
            writer.clear_memory();
            make(policy.clone())
                .open(ToolId::LocalFetch, &token, access)
                .expect("same version reopens from disk");
            pending = writer.pending(access, None);
            if policy == current {
                assert!(
                    runtime
                        .cursors
                        .open(ToolId::LocalFetch, &token, access)
                        .is_ok()
                );
            } else {
                expired_tokens.push(token.clone());
                let result = runtime
                    .execute(
                        runtime.admit(format!("old-plan-{index}-{token}")).unwrap(),
                        "localFetch".into(),
                        json!({"cursor": token}),
                        super::super::Channel::Mcp,
                    )
                    .await;
                let Err(error) = result else {
                    panic!("changed plan must fail before tool execution");
                };
                assert_eq!(error.code, ErrorCode::ResponseSnapshotExpired);
                assert!(runtime.github_services.get().is_none());
            }
        }
    }
    // Current issuance must not make any previously refused token usable.
    for token in expired_tokens {
        let result = runtime
            .execute(
                runtime.admit(format!("reissued-plan-{token}")).unwrap(),
                "localFetch".into(),
                json!({"cursor": token}),
                super::super::Channel::Mcp,
            )
            .await;
        let Err(error) = result else {
            panic!("current issuance resurrected an old plan's handle");
        };
        assert_eq!(error.code, ErrorCode::ResponseSnapshotExpired);
        assert!(runtime.github_services.get().is_none());
    }
    runtime.close().await;
}
#[test]
fn expired_response_guidance_uses_the_retained_page_lifetime() {
    let lifetime = format!("{} seconds", super::CONTINUATION_IDLE.as_secs());
    for persistent in [true, false] {
        {
            let scope = RefusalScope {
                persistent,
                tool: ToolId::LocalFetch,
            };
            let expired = super::snapshot_expired(Refusal::NotRetained, scope);
            assert!(
                expired.message.contains(&lifetime),
                "Recovery guidance must agree with saved-page retention: {}",
                expired.message
            );
            for refusal in [
                Refusal::Malformed,
                Refusal::NotRetained,
                Refusal::OtherTool,
                Refusal::OtherAccess,
                Refusal::IdentityChanged,
                Refusal::RequestChanged,
            ] {
                let error = super::snapshot_expired(refusal, scope);
                let expected = match refusal {
                    Refusal::Malformed | Refusal::OtherTool => ErrorCode::InvalidInput,
                    _ => ErrorCode::ResponseSnapshotExpired,
                };
                assert_eq!(error.code, expected, "{refusal:?}");
                assert!(error.message.contains("No source or provider was called"));
                assert!(error.message.contains("original request without cursor"));
            }
        }
    }
}

/// Retention is bounded by bytes, not by a count: a burst of small saved
/// responses or handles (one per call that pages or continues) never evicts
/// the walk an agent is still reading.
#[test]
fn a_burst_of_small_saved_work_never_evicts_an_active_walk() {
    let store = octocode_runtime_base::cache::Store::<usize>::new(
        octocode_runtime_base::cache::CacheConfig::derived(),
        None,
    );
    let key = |index: usize| octocode_runtime_base::cache::CacheKey {
        namespace: "burst".into(),
        scope: "policy".into(),
        resource: index.to_string(),
    };
    store.put_confirmed(key(0), 0, 1024, CONTINUATION_RETENTION);
    for index in 1..=1024 {
        store.put_confirmed(key(index), index, 1024, CONTINUATION_RETENTION);
    }
    assert!(
        store.get(&key(0)).is_some(),
        "the active walk survives the burst"
    );
}

/// A continuation that expires before the plan it continues is a dead end:
/// every tool's cursor, saved pages and stated expiry share one lifetime, and
/// a clasify cursor is never shorter than its plan.
#[test]
fn a_clasify_continuation_lives_as_long_as_its_plan() {
    use octocode_tool_clasify::clasify::sections::PLAN_RETENTION;
    assert_eq!(retention_of(ToolId::Clasify.as_str()), PLAN_RETENTION);
    for tool in [ToolId::LocalFetch, ToolId::GhSearchCode] {
        assert_eq!(retention_of(tool.as_str()), CONTINUATION_RETENTION);
    }
    assert!(
        retention_of(ToolId::Clasify.as_str()).ttl()
            > retention_of(ToolId::LocalFetch.as_str()).ttl()
    );
    assert_ne!(
        page_expiry(ToolId::Clasify.as_str()),
        page_expiry(ToolId::LocalFetch.as_str())
    );
}

/// Every page states `now + lifetime` as its expiry, so saved work must
/// count its lifetime from its last read: a clasify page saved 31 minutes
/// ago and read a minute ago stated an expiry 29 minutes from now, and is
/// still served (CLS-C29).
#[test]
fn a_saved_clasify_page_lives_its_stated_expiry_from_its_last_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = octocode_runtime_base::cache::Store::<u32>::new(
        octocode_runtime_base::cache::CacheConfig::derived(),
        Some(dir.path().to_path_buf()),
    );
    let key = octocode_runtime_base::cache::CacheKey {
        namespace: "response-pages-v2".into(),
        scope: "policy".into(),
        resource: "page".into(),
    };
    let lifetime = retention_of(ToolId::Clasify.as_str());
    let ttl = lifetime.ttl().expect("a clasify page expires");
    assert!(store.put_confirmed(key.clone(), 7, 8, lifetime).1);
    let file = octocode_runtime_base::cache::Disk::new(dir.path().to_path_buf()).file(&key);
    let bytes = std::fs::read(&file).unwrap();
    let split = bytes.iter().position(|byte| *byte == b'\n').unwrap();
    let mut header: serde_json::Value = serde_json::from_slice(&bytes[..split]).unwrap();
    let saved = octocode_runtime_base::civil_date::unix_secs().unsigned_abs()
        - (ttl + Duration::from_secs(60)).as_secs();
    header["storedAtUnix"] = serde_json::json!(saved);
    let mut rewritten = serde_json::to_vec(&header).unwrap();
    rewritten.extend_from_slice(&bytes[split..]);
    std::fs::write(&file, rewritten).unwrap();
    let last_read = std::time::SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(last_read)
        .unwrap();
    assert_eq!(
        store.get(&key).map(|hit| *hit.value),
        Some(7),
        "a page read a minute ago lives until the expiry that read stated"
    );
}

/// A refused cursor states the lifetime of the tool it was sent to: a
/// clasify cursor lives as long as its plan, any other its idle window.
#[test]
fn a_refusal_states_the_lifetime_of_its_tool() {
    for persistent in [true, false] {
        for tool in [ToolId::Clasify, ToolId::LocalFetch] {
            let seconds = retention_of(tool.as_str()).ttl().unwrap().as_secs();
            let error = snapshot_expired(Refusal::NotRetained, RefusalScope { persistent, tool });
            assert!(
                error
                    .message
                    .contains(&format!("{seconds} seconds after its last read")),
                "{tool:?}: {}",
                error.message
            );
        }
    }
}

#[test]
fn canonical_drop_nulls_replay_key_matches_canonical_json_byte_for_byte() {
    let queries = [CheckedQuery::checked(serde_json::json!({
        "z": 1,
        "dropMe": null,
        "nested": {"b": [null, {"k": "v", "n": null}], "a": true}
    }))];
    let expected = octocode_engine::digest::sha256_digest(
        octocode_engine::digest::canonical_json(
            serde_json::json!({
                "tool": "localSearch",
                "queries": queries,
                "indices": [0, 2],
                "credential": null,
            }),
            octocode_engine::digest::Nulls::Drop,
        )
        .to_string()
        .as_bytes(),
    );
    assert_eq!(
        page_replay_key("localSearch", &queries, &[0, 2], None),
        expected
    );
}

#[cfg(unix)]
#[test]
fn page_replay_insert_distinguishes_write_failure_from_oversized_refusal() {
    use octocode_runtime_base::config::{FileInput, RuntimeSurface};
    use std::collections::BTreeMap;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let cwd = temp.path().join("ws");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let input = octocode_runtime_base::config::ConfigInput {
        env: BTreeMap::from([
            ("OCTOCODE_HOME".into(), home.to_string_lossy().into_owned()),
            ("OCTOCODE_STORAGE_MODE".into(), "persistent".into()),
        ]),
        cwd: cwd.clone(),
        os_home: home.clone(),
        global_env: FileInput::Missing {
            path: home.join(".env"),
        },
        project_env: FileInput::Missing {
            path: cwd.join(".octocode/.env"),
        },
        config_file: FileInput::Missing {
            path: home.join(".octocoderc"),
        },
        project_config_file: FileInput::Missing {
            path: cwd.join(".octocoderc"),
        },
        runtime_surface: RuntimeSurface::Cli,
    };
    let resolved = octocode_runtime_base::config::resolve_config(&input);
    let memo = PageReplayMemo::new(&resolved, &cwd);

    let make_cursor = |offset: usize| Cursor {
        key: [7; 32],
        digest: [offset as u8; 32],
        length: 800,
        offset,
    };
    let make_replay = |text: String| PageReplay {
        access: [1; 32],
        github_identity: None,
        structured: Sanitized::scrubbed(serde_json::json!({"results": [{"data": text}]})),
        response_query: serde_json::json!({"queries": []}),
        failure: None,
        pages: SavedPages::default(),
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(5);

    // 1. Normal insert succeeds and creates `.lock` in `tmp/response-pages`.
    let (_, kept) = memo
        .insert(
            "localSearch",
            &make_cursor(1),
            make_replay("small".into()),
            deadline,
        )
        .expect("initial write");
    assert!(kept);

    // 2. Oversized entry (> disk_bytes) returns `Ok((_, false))` (`NotStored::Refused`).
    let store_limit = octocode_runtime_base::cache::Directory::ResponsePages
        .budget()
        .disk_bytes as usize;
    let (_, oversized_kept) = memo
        .insert(
            "localSearch",
            &make_cursor(2),
            make_replay("x".repeat(store_limit)),
            deadline,
        )
        .expect("oversized entry falls back cleanly without StorageUnavailable");
    assert!(!oversized_kept);

    // 3. A filesystem write/publish fault (`NotStored::Failed`, e.g. a directory
    //    blocking an `.entry` path during `Disk::publish`) surfaces
    //    `Err(ExecutionError::StorageUnavailable(...))` instead of silently
    //    claiming `Ok((_, false))`.
    let pages_dir = octocode_runtime_base::cache::Directory::ResponsePages.path(&home);
    let blocked_entry = octocode_runtime_base::cache::Disk::new(pages_dir.clone()).file(
        &PageReplayMemo::key(&make_cursor(3), memo.scope_of("localSearch")),
    );
    std::fs::create_dir_all(&blocked_entry).unwrap();
    let write_outcome = memo.insert(
        "localSearch",
        &make_cursor(3),
        make_replay("small-2".into()),
        deadline,
    );
    assert!(
        matches!(write_outcome, Err(ExecutionError::StorageUnavailable(_))),
        "expected StorageUnavailable on NotStored::Failed, got: {:?}",
        write_outcome.err()
    );
}

/// A refused cursor call is answered by the rejected-call envelope, which
/// holds no `next`: a `restart` class there would send the caller to a
/// `next.restart` the reply lacks. Every refusal of the cursor store and the
/// page model is `correctInput` (fix the cursor: rerun the original request
/// without it), its error naming the cursor (2026-12-05 truth audit: a
/// cursor mistyped by one character got `restart` with no `next.restart`).
#[test]
fn every_cursor_refusal_is_correct_input_naming_the_cursor() {
    use octocode_runtime_base::id::error_codes::{ErrorClass, as_str};
    let class = |error: &crate::runtime::RuntimeError| {
        octocode_runtime_base::id::error_class(as_str(error.code))
    };
    for persistent in [true, false] {
        for refusal in [
            Refusal::Malformed,
            Refusal::NotRetained,
            Refusal::OtherTool,
            Refusal::OtherAccess,
            Refusal::IdentityChanged,
            Refusal::RequestChanged,
        ] {
            let error = snapshot_expired(
                refusal,
                RefusalScope {
                    persistent,
                    tool: ToolId::LocalFetch,
                },
            );
            assert_eq!(class(&error), ErrorClass::CorrectInput, "{refusal:?}");
            assert!(
                error.message.contains("cursor"),
                "{refusal:?}: {}",
                error.message
            );
        }
    }
    let changed = super::source_changed();
    assert_eq!(
        class(&changed),
        ErrorClass::CorrectInput,
        "{}",
        changed.message
    );
    assert!(
        changed.message.contains("without cursor"),
        "{}",
        changed.message
    );
}

/// A saved response is named by its request, content and page length: a
/// repeat that saves the same response again restarts its lifetime and
/// reuses the retained envelope instead of encoding and writing it anew.
#[tokio::test]
async fn saving_a_retained_response_again_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let runtime = super::super::construction_tests::runtime(
        home.path(),
        &[("OCTOCODE_STORAGE_MODE", "persistent")],
    );
    let memo = &runtime.page_replays;
    let cursor = Cursor {
        key: [4; 32],
        digest: [5; 32],
        length: 800,
        offset: 1,
    };
    let replay = |access: [u8; 32]| PageReplay {
        access,
        github_identity: None,
        structured: Sanitized::scrubbed(serde_json::json!({"results": [{"data": "rows"}]})),
        response_query: serde_json::json!({"queries": [{"path": "src"}]}),
        failure: None,
        pages: SavedPages::default(),
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let (first, kept) = memo
        .insert("localSearch", &cursor, replay([1; 32]), deadline)
        .expect("saved");
    assert!(kept);
    let written = memo.store.disk_writes();
    assert_eq!(written, 1);
    let (again, kept) = memo
        .insert("localSearch", &cursor, replay([1; 32]), deadline)
        .expect("saved again");
    assert!(kept);
    assert!(Arc::ptr_eq(&first, &again), "the retained response answers");
    assert_eq!(memo.store.disk_writes(), written);
    memo.store.clear_memory();
    let (_, kept) = memo
        .insert("localSearch", &cursor, replay([1; 32]), deadline)
        .expect("saved after a restart");
    assert!(kept);
    assert_eq!(memo.store.disk_writes(), written, "found on disk");
    // Another access identity's response is its own and is written.
    memo.insert("localSearch", &cursor, replay([2; 32]), deadline)
        .expect("other access");
    assert_eq!(memo.store.disk_writes(), written + 1);
}
