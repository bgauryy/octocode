//! The saved symbol answers' key, store and workspace fingerprint.
use super::fingerprint::Fingerprint;
use super::*;
use octocode_runtime_base::test_support::Fixture;
use std::time::Duration;

#[tokio::test]
async fn inactive_cache_does_not_install_a_receipt_collector() {
    let inactive = Received::default();
    assert!(
        inactive
            .scope(async { RECEIVED.try_with(|_| ()).is_err() })
            .await
    );
    let active = Received::collecting();
    assert!(
        active
            .scope(async { RECEIVED.try_with(|_| ()).is_ok() })
            .await
    );
}

#[test]
fn only_cacheable_operations_request_a_pool_probe() {
    let dir = Fixture::new();
    let store = SavedSymbols::new(Some(dir.0.clone()));
    let query = |operation: &str| -> LspSearchQuery {
        serde_json::from_value(json!({
            "path": "/repo/a.rs", "line": 1, "symbolName": "item", "operation": operation
        }))
        .expect("query")
    };
    for operation in ["hover", "references"] {
        assert!(
            store
                .request(&query(operation), false, None, (0, 0))
                .is_none()
        );
    }
    let definition = query("definition");
    assert!(matches!(
        store.request(&definition, false, None, (0, 0)),
        Some(Request::Definition(_))
    ));
    assert!(store.request(&definition, true, None, (0, 0)).is_none());
    assert!(
        SavedSymbols::default()
            .request(&definition, false, None, (0, 0))
            .is_none()
    );
}

/// Set `path`'s modification time `ago` before now: a file the fingerprint
/// no longer counts as just written.
fn age(path: &Path, ago: Duration) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(SystemTime::now() - ago)
        .expect("set mtime");
}

/// Write `text` to `relative` under `root`, written long ago.
fn write_old(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(&path, text).expect("write");
    age(&path, Duration::from_secs(3_600));
    path
}

/// A server configuration whose program is an executable file in `root`
/// (never run here).
fn server(root: &Path) -> LspLanguageServerConfig {
    let program = root.join("server");
    crate::lsp_search::tests::write_executable(&program, "#!/bin/sh\n");
    age(&program, Duration::from_secs(3_600));
    serde_json::from_value(json!({
        "command": program.to_string_lossy(),
        "args": ["--stdio"],
        "workspace_root": root.to_string_lossy(),
        "language_id": "plaintext",
    }))
    .expect("server config")
}

fn outline(config: &LspLanguageServerConfig, text: &str) -> Key {
    let identity = server_identity(config).expect("the program is found");
    outline_key(&identity, config, "/w/a.ts", text)
}

/// The key names the server's build, its arguments and options and the
/// file's text, and nothing else changes it: an unchanged request keys
/// alike, any one of these changing keys otherwise.
#[test]
fn the_key_names_the_server_build_its_options_and_the_text() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let config = server(&root);
    let base = outline(&config, "fn a() {}\n");
    assert_eq!(
        outline(&config, "fn a() {}\n"),
        base,
        "an unchanged request"
    );
    assert_ne!(outline(&config, "fn b() {}\n"), base, "the file's text");
    let args = LspLanguageServerConfig {
        args: Some(vec!["--stdio".to_owned(), "--log".to_owned()]),
        ..config.clone()
    };
    assert_ne!(outline(&args, "fn a() {}\n"), base, "the arguments");
    let options = LspLanguageServerConfig {
        initialization_options: Some(json!({"cargo": {"noDeps": true}})),
        ..config.clone()
    };
    assert_ne!(outline(&options, "fn a() {}\n"), base, "the options");
    // A new build of the same program at the same path.
    age(Path::new(&config.command), Duration::from_secs(60));
    assert_ne!(outline(&config, "fn a() {}\n"), base, "the server binary");
    // A script the server runs is part of its build too.
    let script = write_old(&root, "cli.mjs", "export {}\n");
    let scripted = LspLanguageServerConfig {
        args: Some(vec![script.to_string_lossy().into_owned()]),
        ..config.clone()
    };
    let before = outline(&scripted, "fn a() {}\n");
    std::fs::write(&script, "export const changed = 1;\n").expect("rewrite");
    age(&script, Duration::from_secs(60));
    assert_ne!(
        outline(&scripted, "fn a() {}\n"),
        before,
        "the script it runs"
    );
    let missing = LspLanguageServerConfig {
        command: root.join("absent").to_string_lossy().into_owned(),
        ..config
    };
    assert!(server_identity(&missing).is_none(), "no program, no key");
}

/// A saved answer is read back by a later store over the same directory, as
/// another process would, in an owner-only file; a store without a
/// directory (memory storage) keeps and reads nothing.
#[test]
fn a_saved_answer_round_trips_on_disk_and_memory_storage_keeps_nothing() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let config = server(&root);
    let key = outline(&config, "fn a() {}\n");
    let saved = Saved {
        answer: json!([{"name": "a", "kind": 12}]),
        capped_at: Some((128, "narrow symbolName".to_owned())),
    };
    let store_dir = octocode_runtime_base::cache::Directory::LspSymbols.path(&root.join("home"));
    assert!(SavedSymbols::new(Some(store_dir.clone())).save(&key, saved.clone()));
    let restarted = SavedSymbols::new(Some(store_dir.clone()));
    assert_eq!(restarted.load(&key), Some(saved.clone()));
    assert_eq!(restarted.load(&outline(&config, "fn b() {}\n")), None);
    #[cfg(unix)]
    for entry in std::fs::read_dir(&store_dir).expect("store").flatten() {
        use std::os::unix::fs::PermissionsExt;
        let mode = entry.metadata().expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "{} is owner-only", entry.path().display());
    }
    let memory = SavedSymbols::new(None);
    assert!(!memory.save(&key, saved));
    assert_eq!(memory.load(&key), None);
    assert!(memory.directory().is_none());
}

/// An answer whose key is already stored is not written again: the key
/// names all the answer depends on, so the entry stands and only counts as
/// used. A repeated live request costs no encode, compression or write.
#[test]
fn a_stored_key_is_not_rewritten() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let config = server(&root);
    let key = outline(&config, "fn a() {}\n");
    let first = Saved {
        answer: json!([{"name": "a", "kind": 12}]),
        capped_at: None,
    };
    let store_dir = octocode_runtime_base::cache::Directory::LspSymbols.path(&root.join("home"));
    let store = SavedSymbols::new(Some(store_dir.clone()));
    assert!(store.save(&key, first.clone()));
    let entries = |dir: &Path| {
        std::fs::read_dir(dir)
            .expect("store")
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "entry"))
            .map(|entry| {
                (
                    entry.path(),
                    entry.metadata().expect("meta").modified().expect("mtime"),
                )
            })
            .collect::<Vec<_>>()
    };
    let before = entries(&store_dir);
    let second = Saved {
        answer: json!([{"name": "a", "kind": 12}, {"name": "b", "kind": 12}]),
        capped_at: None,
    };
    assert!(store.save(&key, second), "the key stays stored");
    assert_eq!(
        store.load(&key),
        Some(first.clone()),
        "the stored entry stands"
    );
    assert_eq!(
        SavedSymbols::new(Some(store_dir.clone())).load(&key),
        Some(first),
        "and on disk"
    );
    assert_eq!(entries(&store_dir).len(), before.len());
}

/// A saved outline is DEFLATE-framed on disk: a 100-symbol answer's
/// `.entry` file, header included, is at least three times smaller than
/// the answer's JSON, and reads back whole.
#[test]
fn a_saved_outline_entry_is_at_least_three_times_smaller_than_its_json() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let config = server(&root);
    let key = outline(&config, "fn a() {}\n");
    let range = |line: u32| json!({"start": {"line": line, "character": 0}, "end": {"line": line + 9, "character": 1}});
    let saved = Saved {
        answer: (0..100u32)
            .map(|index| {
                json!({
                    "name": format!("symbol_{index}"),
                    "kind": 12,
                    "range": range(index * 10),
                    "selectionRange": range(index * 10),
                    "children": [],
                })
            })
            .collect(),
        capped_at: None,
    };
    let store_dir = octocode_runtime_base::cache::Directory::LspSymbols.path(&root.join("home"));
    assert!(SavedSymbols::new(Some(store_dir.clone())).save(&key, saved.clone()));
    let entries: Vec<_> = std::fs::read_dir(&store_dir)
        .expect("store")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "entry"))
        .collect();
    let [entry] = entries.as_slice() else {
        panic!("one entry, found {entries:?}");
    };
    let on_disk = std::fs::metadata(entry).expect("entry").len() as f64;
    let json = serde_json::to_vec(&saved).expect("json").len() as f64;
    assert!(json / on_disk >= 3.0, "{json} B JSON took {on_disk} B");
    assert_eq!(SavedSymbols::new(Some(store_dir)).load(&key), Some(saved));
}

fn fingerprint(root: &Path) -> Option<Fingerprint> {
    workspace_fingerprint(
        root,
        &["*.ts".to_owned(), "*.js".to_owned()],
        GlobalIgnore::default(),
        &|| false,
    )
}

/// Dependency and build trees and generated files are no part of the
/// workspace fingerprint: changing them changes nothing, while a source
/// file's change, addition or removal does.
#[test]
fn the_workspace_fingerprint_leaves_out_dependencies_and_build_output() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let source = write_old(&root, "src/a.ts", "export const a = 1;\n");
    let dependency = write_old(&root, "node_modules/x/index.ts", "export const x = 1;\n");
    write_old(&root, "target/debug/build.ts", "export const t = 1;\n");
    write_old(&root, "dist/bundle.js", "var b;\n");
    let minified = write_old(&root, "src/vendor.min.js", "var m;\n");
    let base = fingerprint(&root).expect("fingerprint");
    assert!(base.covered.contains(&source), "{:?}", base.covered);
    assert!(!base.covered.contains(&dependency));
    assert!(!base.covered.contains(&minified));
    for changed in [&dependency, &minified] {
        std::fs::write(changed, "changed();\n").expect("rewrite");
        age(changed, Duration::from_secs(120));
    }
    write_old(&root, "target/debug/new.ts", "export const n = 1;\n");
    write_old(&root, "node_modules/y/index.ts", "export const y = 1;\n");
    assert_eq!(
        fingerprint(&root).expect("fingerprint").digest,
        base.digest,
        "dependency and build changes keep the fingerprint"
    );
    std::fs::write(&source, "export const a = 2;\n").expect("edit");
    age(&source, Duration::from_secs(120));
    let edited = fingerprint(&root).expect("fingerprint").digest;
    assert_ne!(edited, base.digest, "a source edit");
    write_old(&root, "src/b.ts", "export const b = 1;\n");
    assert_ne!(
        fingerprint(&root).expect("fingerprint").digest,
        edited,
        "a source added"
    );
}

/// A stopped walk returns `None`, whereas freshly written files are
/// content-hashed so active editing keeps `SavedSymbols` usable without
/// same-tick staleness.
#[test]
fn stopped_walk_returns_none_and_fresh_files_hash_content() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    for name in ["a", "b", "c"] {
        write_old(&root, &format!("src/{name}.ts"), "export {};\n");
    }
    let stopped = workspace_fingerprint(
        &root,
        &["*.ts".to_owned()],
        GlobalIgnore::default(),
        &|| true,
    );
    assert!(stopped.is_none(), "a stopped walk");

    let fresh_path = root.join("src/fresh.ts");
    std::fs::write(&fresh_path, "export const v = 1;\n").expect("write");
    let first_fresh = fingerprint(&root).expect("fresh file hashes content");
    assert!(first_fresh.covered.contains(&fresh_path));
    let second_fresh = fingerprint(&root).expect("repeated fresh fingerprint");
    assert_eq!(first_fresh.digest, second_fresh.digest);

    // Same-length edit within the fresh window changes the content digest.
    std::fs::write(&fresh_path, "export const v = 2;\n").expect("rewrite");
    let edited_fresh = fingerprint(&root).expect("rewritten fresh file");
    assert_ne!(
        edited_fresh.digest, first_fresh.digest,
        "fresh content hash distinguishes same-size edits"
    );
}

/// An answer about a file in a dependency or build tree, or a generated
/// one, is never saved; a source file's is.
#[test]
fn a_file_in_a_dependency_tree_is_never_saved() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let server_root = root.join("packages/app");
    let roots = [root.as_path(), server_root.as_path()];
    let global = GlobalIgnore::default();
    assert!(savable_file(&server_root.join("src/a.ts"), &roots, &global));
    let identical = [root.as_path(), root.as_path()];
    assert!(savable_file(&root.join("a.ts"), &identical, &global));
    let dependency = root.join("node_modules/x");
    for roots in [identical, [dependency.as_path(), root.as_path()]] {
        assert!(!savable_file(&dependency.join("a.ts"), &roots, &global));
    }
    for refused in [
        "node_modules/x/index.d.ts",
        "packages/app/node_modules/x/index.d.ts",
        "target/debug/build/out/gen.rs",
        "packages/app/dist/a.js",
        "packages/app/src/bundle.min.js",
    ] {
        assert!(
            !savable_file(&root.join(refused), &roots, &global),
            "{refused} is not saved"
        );
    }
    let outside = Fixture::new();
    assert!(
        !savable_file(&outside.0.join("a.ts"), &roots, &global),
        "a file under neither root"
    );
}

/// A workspace answer is saved only when every symbol it names lies in a
/// file the fingerprint covers.
#[test]
fn a_workspace_answer_naming_an_uncovered_file_is_not_saved() {
    let covered = std::collections::HashSet::<PathBuf, foldhash::fast::FixedState>::from_iter([
        PathBuf::from("/w/src/a.ts"),
    ]);
    let symbol = |path: &str| json!({"name": "a", "kind": 12, "location": {"uri": format!("file://{path}")}});
    assert!(names_only(&json!([symbol("/w/src/a.ts")]), &covered));
    assert!(names_only(&Value::Null, &covered), "an empty answer");
    assert!(!names_only(
        &json!([
            symbol("/w/src/a.ts"),
            symbol("/w/node_modules/x/index.d.ts")
        ]),
        &covered
    ));
    assert!(
        !names_only(&json!([{"name": "a", "kind": 12}]), &covered),
        "no location"
    );
}

/// An empty workspace answer is never kept: it may come from a project that
/// had not loaded, and would then answer every later request as an absence.
#[test]
fn an_empty_workspace_answer_is_not_a_saved_absence() {
    assert!(no_symbols(&Value::Null));
    assert!(no_symbols(&json!([])));
    assert!(!no_symbols(&json!([{"name": "a", "kind": 12}])));
}

#[test]
fn settled_workspace_fingerprint_shares_covered_set_and_invalidates_on_edit() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let file = write_old(&root, "src/index.ts", "export const v = 1;\n");
    // Wait past 2 * SourceStamp::COARSE_CLOCK_TICK (40ms) so directory stamps are settled.
    std::thread::sleep(Duration::from_millis(60));

    let first = fingerprint(&root).expect("first");
    let second = fingerprint(&root).expect("second");
    assert_eq!(first.digest, second.digest);
    assert!(
        Arc::ptr_eq(&first.covered, &second.covered),
        "warm call reuses Proven<SettledFingerprint> + DERIVED without re-walking"
    );

    std::fs::write(&file, "export const v = 222;\n").expect("edit");
    age(&file, Duration::from_secs(120));
    let third = fingerprint(&root).expect("third");
    assert_ne!(third.digest, first.digest, "stamp change invalidates memo");
}

/// An answer the output gate would change stays off the disk: a secret in
/// a symbol's detail (a constant's initializer) or in the server's cap advice
/// never reaches the saved entry a later process reads back, and the answer
/// is not kept at all, so a hit never differs from the live answer. The same
/// answer without the secret is kept as the server gave it.
#[test]
fn an_answer_holding_a_secret_is_never_saved() {
    let dir = Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let config = server(&root);
    let key = outline(&config, "export const TOKEN = 1;\n");
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let range = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 24}});
    let answer = |detail: String| {
        json!([{
            "name": "TOKEN",
            "kind": 14,
            "detail": detail,
            "range": range,
            "selectionRange": range,
        }])
    };
    let store_dir = octocode_runtime_base::cache::Directory::LspSymbols.path(&root.join("home"));
    for saved in [
        Saved {
            answer: answer(format!("\"{secret}\"")),
            capped_at: None,
        },
        Saved {
            answer: answer("1".into()),
            capped_at: Some((128, format!("narrow symbolName {secret}"))),
        },
    ] {
        assert!(!SavedSymbols::new(Some(store_dir.clone())).save(&key, saved));
        assert!(
            SavedSymbols::new(Some(store_dir.clone()))
                .load(&key)
                .is_none(),
            "nothing is kept"
        );
    }
    let clean = Saved {
        answer: answer("1".into()),
        capped_at: Some((128, "narrow symbolName".into())),
    };
    assert!(SavedSymbols::new(Some(store_dir.clone())).save(&key, clean.clone()));
    let kept = SavedSymbols::new(Some(store_dir))
        .load(&key)
        .expect("the answer is kept");
    assert_eq!(kept, clean);
}
