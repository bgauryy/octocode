use super::*;
use octocode_runtime_base::test_support::workspace_policy;
use octocode_test_support::json_fixture;

mod answer_gaps;
mod code_use_memo;
mod fingerprints;
mod listing;
mod module_reach;
mod poisoned_locks;
mod question;
mod reach;
mod text_scans;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("canonical");
    (dir, root)
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write");
}

/// Dates `path` an hour ahead of the settle clock: no settle check on any
/// clock reading of this process proves it unchanged, however slow the
/// machine, so a test that needs an unsettled file never races the window.
pub(super) fn date_ahead(path: &Path) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(octocode_engine::stamp::settle_clock() + std::time::Duration::from_secs(3600))
        .expect("future mtime");
}

fn resolve(file: &Path, server_root: &Path, policy_root: &Path, id: &str) -> Scope {
    Scope::resolve(
        &file.to_string_lossy(),
        &server_root.to_string_lossy(),
        None,
        &workspace_policy(policy_root),
        Some(id),
        &Arc::default(),
    )
}

#[test]
fn family_includes_all_server_routes_even_without_a_parser() {
    for id in ["cpp", "c", "cuda"] {
        let globs = paths::family_include(Some(id), Path::new("main.cpp"));
        for extension in octocode_lsp::config::ROUTED_EXTENSIONS.iter() {
            let file = format!("fixture{extension}");
            let language = octocode_lsp::config::detect_language_id(&file);
            assert_eq!(
                globs.contains(&format!("*{extension}")),
                octocode_lsp::family::is_c_family(language.as_deref()),
                "{id} {extension}"
            );
        }
    }
    assert_eq!(
        paths::family_include(Some("custom"), Path::new("main.custom")),
        ["*.custom"]
    );
}

#[test]
fn scope_prefers_vcs_root_over_nearest_package() {
    let (_dir, root) = fixture();
    std::fs::create_dir_all(root.join(".git")).expect("git");
    write(
        &root.join("package.json"),
        r#"{"workspaces":["packages/*"]}"#,
    );
    write(&root.join("packages/a/package.json"), "{}");
    let file = root.join("packages/a/src/x.ts");
    write(&file, "export const x = 1;\n");
    let scope = resolve(&file, &root.join("packages/a"), &root, "typescript");
    assert_eq!(scope.root, root.to_string_lossy());
    for glob in ["*.ts", "*.tsx", "*.js", "*.mts", "*.cjs"] {
        assert!(
            scope.include.iter().any(|g| g == glob),
            "{glob}: {:?}",
            scope.include
        );
    }
    assert!(!scope.include.iter().any(|g| g == "*.rs"));
}

#[test]
fn scope_without_vcs_uses_outermost_cargo_workspace() {
    let (_dir, root) = fixture();
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"tokio\"]\n",
    );
    write(
        &root.join("tokio/Cargo.toml"),
        "[package]\nname = \"tokio\"\n",
    );
    let file = root.join("tokio/src/lib.rs");
    write(&file, "pub fn spawn_blocking() {}\n");
    let scope = resolve(&file, &root.join("tokio"), &root, "rust");
    assert_eq!(scope.root, root.to_string_lossy());
    assert_eq!(scope.include, vec!["*.rs".to_owned()]);
}

#[test]
fn scope_is_clamped_to_policy_root_and_never_cwd() {
    let (_dir, root) = fixture();
    std::fs::create_dir_all(root.join("repo/.git")).expect("git");
    let file = root.join("repo/packages/a/x.ts");
    write(&file, "x\n");
    let packages = root.join("repo/packages");
    let scope = resolve(
        &file,
        &root.join("repo/packages/a"),
        &packages,
        "typescript",
    );
    assert_eq!(scope.root, packages.to_string_lossy());
    // No marker anywhere and a server root outside the policy: the
    // widest authorized directory on the file's path, not the cwd.
    let lone = root.join("lone/deep/y.py");
    write(&lone, "y = 1\n");
    let cwd = std::env::current_dir().expect("cwd");
    let scope = resolve(&lone, &cwd, &root.join("lone"), "python");
    assert_eq!(scope.root, root.join("lone").to_string_lossy());
    assert_eq!(scope.include, vec!["*.py".to_owned(), "*.pyi".to_owned()]);
}

#[test]
fn fingerprint_changes_on_edit_add_delete() {
    let (_dir, root) = fixture();
    write(&root.join("a.ts"), "export const a = 1;\n");
    write(&root.join("notes.md"), "notes\n");
    let include = ["*.ts".to_owned()];
    let walked = fingerprint::FingerprintScope {
        root: &root,
        server_root: Some(&root),
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: Default::default(),
    };
    let scope = |stopped: &(dyn Fn() -> bool + Sync)| {
        fingerprint::fingerprint(&walked, SystemTime::now(), stopped)
    };
    let never = || false;
    let first = scope(&never).expect("fingerprint");
    assert_eq!(scope(&never).as_ref(), Some(&first));
    // An unrelated extension does not change it.
    write(&root.join("notes.md"), "other notes\n");
    assert_eq!(scope(&never).as_ref(), Some(&first));
    // A same-length edit within the mtime granularity still does.
    write(&root.join("a.ts"), "export const a = 2;\n");
    let edited = scope(&never).expect("edited");
    assert_ne!(edited, first);
    write(&root.join("b.ts"), "export const b = 1;\n");
    let added = scope(&never).expect("added");
    assert_ne!(added, edited);
    std::fs::remove_file(root.join("b.ts")).expect("remove");
    assert_eq!(scope(&never).as_ref(), Some(&edited));
    // A project file edit changes it too.
    write(&root.join("tsconfig.json"), "{}");
    assert_ne!(scope(&never).as_ref(), Some(&edited));
    // A stopped walk reports no fingerprint.
    assert_eq!(scope(&|| true), None);
}

#[test]
fn fingerprint_changes_after_same_size_edit_with_restored_old_mtime() {
    let (_dir, root) = fixture();
    let path = root.join("a.ts");
    write(&path, "export const a = 1;\n");
    let old_time = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let set_old_time = || {
        std::fs::File::open(&path)
            .expect("file")
            .set_times(std::fs::FileTimes::new().set_modified(old_time))
            .expect("mtime");
    };
    set_old_time();
    let include = ["*.ts".to_owned()];
    let walked = fingerprint::FingerprintScope {
        root: &root,
        server_root: Some(&root),
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: Default::default(),
    };
    let digest =
        || fingerprint::fingerprint(&walked, SystemTime::now(), &|| false).expect("fingerprint");
    let first = digest();
    write(&path, "export const a = 2;\n");
    set_old_time();
    assert_ne!(digest(), first);
}

/// A fingerprint is the scope as of an instant, never of the walk's clock:
/// a file modified just before `observed` digests its content at every walk
/// observing that instant, however long after it the walk runs, so a
/// continuation observing its first page's instant again sees an unchanged
/// scope unchanged after the file ages. A later instant settles the file.
#[test]
fn a_fingerprint_observed_at_one_instant_does_not_change_as_files_age() {
    let (_dir, root) = fixture();
    let path = root.join("a.ts");
    write(&path, "export const a = 1;\n");
    let modified = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    std::fs::File::open(&path)
        .expect("file")
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .expect("mtime");
    let include = ["*.ts".to_owned()];
    let walked = fingerprint::FingerprintScope {
        root: &root,
        server_root: Some(&root),
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: Default::default(),
    };
    let digest =
        |observed| fingerprint::fingerprint(&walked, observed, &|| false).expect("fingerprint");
    let observed = modified + FRESH_MTIME / 2;
    let first = digest(observed);
    assert_eq!(
        digest(observed),
        first,
        "the same instant, an unchanged scope"
    );
    assert_ne!(digest(modified + FRESH_MTIME * 2), first, "a later instant");
}

/// Queries that ask for one scope's fingerprint while its walk runs (a
/// batch's rows start together) share that one walk and its digest; a
/// request asking after it ends walks again and sees an edit made since.
#[test]
fn concurrent_requests_own_their_fingerprint_walks() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const REQUESTS: usize = 5;
    let (_dir, root) = fixture();
    for index in 0..40 {
        write(&root.join(format!("m{index}.ts")), "export const x = 1;\n");
    }
    let include = ["*.ts".to_owned()];
    let walked_scope = fingerprint::FingerprintScope {
        root: &root,
        server_root: Some(&root),
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: Default::default(),
    };
    let walked = (0..REQUESTS)
        .map(|_| AtomicUsize::new(0))
        .collect::<Vec<_>>();
    let started = std::sync::Barrier::new(REQUESTS);
    let digests = std::thread::scope(|threads| {
        let requests = walked.iter().map(|calls| {
            let (scope, started) = (&walked_scope, &started);
            threads.spawn(move || {
                started.wait();
                let stopped = || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    false
                };
                fingerprint::fingerprint(scope, SystemTime::now(), &stopped).expect("fingerprint")
            })
        });
        requests
            .collect::<Vec<_>>()
            .into_iter()
            .map(|request| request.join().expect("request"))
            .collect::<Vec<_>>()
    });
    assert!(digests.iter().all(|digest| digest.0 == digests[0].0));
    let walkers = walked
        .iter()
        .filter(|calls| calls.load(Ordering::SeqCst) > 0)
        .count();
    assert_eq!(
        walkers, REQUESTS,
        "every request proves its own source revision"
    );
    write(&root.join("m0.ts"), "export const x = 22;\n");
    let after =
        fingerprint::fingerprint(&walked_scope, SystemTime::now(), &|| false).expect("again");
    assert_ne!(after.0, digests[0].0, "a later request walks again");
}

/// The widest authorized directory on a path: the policy root for a
/// file under it, nothing for a path outside every root.
#[test]
fn the_widest_authorized_dir_is_the_policy_root_on_the_path() {
    let (_dir, root) = fixture();
    write(&root.join("ws/crates/a/src/lib.rs"), "fn f() {}\n");
    let policy = workspace_policy(&root.join("ws/crates"));
    let canonical_crates = root.join("ws/crates").to_string_lossy().into_owned();
    assert_eq!(
        widest_authorized_dir(&root.join("ws/crates/a/src"), &policy),
        Some(canonical_crates)
    );
    assert_eq!(widest_authorized_dir(&root.join("ws"), &policy), None);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canonical_paths_are_memoized_per_request() {
    let (_dir, root) = fixture();
    write(&root.join("one/x.ts"), "x\n");
    write(&root.join("two/x.ts"), "x\n");
    let link = root.join("link");
    std::os::unix::fs::symlink(root.join("one"), &link).expect("link");
    let spelled = link.join("x.ts").to_string_lossy().into_owned();
    let first = root.join("one/x.ts").to_string_lossy().into_owned();
    let second = root.join("two/x.ts").to_string_lossy().into_owned();
    let seen = with_canonical_memo(async {
        let before = canonical(&spelled);
        std::fs::remove_file(&link).expect("unlink");
        std::os::unix::fs::symlink(root.join("two"), &link).expect("relink");
        (before, canonical(&spelled))
    })
    .await;
    // One request resolves a spelling once; the next request sees the
    // repointed link.
    assert_eq!(seen, (first.clone(), first));
    assert_eq!(
        with_canonical_memo(async { canonical(&spelled) }).await,
        second
    );
    assert_eq!(canonical(&spelled), second);
}

#[test]
fn an_explicit_workspace_root_holding_the_anchor_bounds_the_scope() {
    let (_dir, root) = fixture();
    std::fs::create_dir_all(root.join(".git")).expect("git");
    let package = root.join("packages/a");
    let file = package.join("src/x.ts");
    write(&file, "export const x = 1;\n");
    let policy = workspace_policy(&root);
    let scoped = |workspace_root: Option<&Path>| {
        let workspace_root = workspace_root.map(|root| root.to_string_lossy().into_owned());
        Scope::resolve(
            &file.to_string_lossy(),
            &package.to_string_lossy(),
            workspace_root.as_deref(),
            &policy,
            Some("typescript"),
            &Arc::default(),
        )
    };
    let inner = scoped(Some(&package));
    assert_eq!(inner.root, package.to_string_lossy());
    assert!(inner.narrowed, "narrower than the repository root");
    let whole = scoped(Some(&root));
    assert_eq!(whole.root, root.to_string_lossy());
    assert!(!whole.narrowed);
    let default = scoped(None);
    assert_eq!(default.root, root.to_string_lossy());
    assert!(!default.narrowed);
    // A root that does not hold the anchor leaves the default scope.
    let elsewhere = root.join("packages/b");
    std::fs::create_dir_all(&elsewhere).expect("b");
    let other = scoped(Some(&elsewhere));
    assert_eq!(other.root, root.to_string_lossy());
    assert!(!other.narrowed);
}

/// A request's fingerprint walk gives the fingerprint, and one its request
/// cancelled gives none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_fingerprint_walk_gives_no_fingerprint() {
    struct Cancelled(bool);
    impl CancellationCheck for Cancelled {
        fn check(&self) -> Result<(), String> {
            if self.0 {
                Err("cancelled".to_owned())
            } else {
                Ok(())
            }
        }
    }
    let (_dir, root) = fixture();
    write(&root.join("a.ts"), "export const a = 1;\n");
    let scope = resolve(&root.join("a.ts"), &root, &root, "typescript");
    let found = scope
        .walk_fingerprint(SystemTime::now(), &Cancelled(false))
        .await;
    assert!(found.expect("walked").is_some());
    let stopped = scope
        .walk_fingerprint(SystemTime::now(), &Cancelled(true))
        .await;
    assert!(!matches!(stopped, Ok(Some(_))));
}

/// The fingerprint covers the files the ignore rules admit, under the scope
/// and the server's root alike: an ignored file (a generated source, a cloned
/// fixture tree) is not walked, and its edit changes nothing.
#[test]
fn the_fingerprint_walks_no_ignored_file() {
    let (_dir, root) = fixture();
    std::fs::create_dir_all(root.join(".git")).expect("git");
    write(&root.join(".gitignore"), "gen/\nclones/\n");
    write(&root.join("app/src/lib.rs"), "pub fn a() {}\n");
    write(&root.join("app/gen/out.rs"), "pub fn g() {}\n");
    write(&root.join("clones/other/x.rs"), "pub fn x() {}\n");
    let include = ["*.rs".to_owned()];
    let server = root.join("app");
    let scope = fingerprint::FingerprintScope {
        root: &root,
        server_root: Some(&server),
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: Default::default(),
    };
    let (first, entries) =
        fingerprint::fingerprint(&scope, SystemTime::now(), &|| false).expect("fingerprint");
    let walked = entries.keys().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(walked, ["app/src/lib.rs"], "{walked:?}");
    write(
        &root.join("clones/other/x.rs"),
        "pub fn x() { changed() }\n",
    );
    assert_eq!(
        fingerprint::fingerprint(&scope, SystemTime::now(), &|| false)
            .expect("again")
            .0,
        first
    );
    write(&root.join("app/src/lib.rs"), "pub fn a() { changed() }\n");
    assert_ne!(
        fingerprint::fingerprint(&scope, SystemTime::now(), &|| false)
            .expect("again")
            .0,
        first
    );
}

/// The projects beside a root are the parent's other children that hold a
/// project marker themselves: not the root, not a marker-less directory, not a
/// hidden one, not a file.
#[test]
fn sibling_projects_are_the_parents_other_marked_directories() {
    let (dir, root) = fixture();
    let parent = root.join("work");
    for (name, marker) in [
        ("a", "go.mod"),
        ("b", "go.mod"),
        ("plain", "notes.txt"),
        (".hid", "go.mod"),
    ] {
        write(&parent.join(name).join(marker), "x\n");
    }
    write(&parent.join("file.txt"), "x\n");
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let found = super::paths::sibling_projects(&parent.join("a"), &policy, &[], None, &|| false);
    let canonical = parent.canonicalize().expect("parent");
    assert_eq!(found, [canonical.join("b").to_string_lossy().into_owned()]);
    drop(dir);
}

/// A sibling the anchor's language server could not use (no file of its family)
/// is no project beside the root that may use the name.
#[test]
fn siblings_hold_files_of_the_anchors_language() {
    let (_dir, root) = fixture();
    let parent = root.join("work");
    write(&parent.join("a/go.mod"), "x\n");
    write(&parent.join("a/a.go"), "package a\n");
    write(&parent.join("b/go.mod"), "x\n");
    write(&parent.join("b/deep/b.go"), "package b\n");
    write(&parent.join("web/package.json"), "{}\n");
    write(&parent.join("web/index.ts"), "export {};\n");
    let scope = resolve(&parent.join("a/a.go"), &parent.join("a"), &root, "go");
    assert!(scope.unbounded, "no project boundary above the anchor");
    let canonical = parent.canonicalize().expect("parent");
    assert!(
        scope.siblings().is_empty(),
        "resolving the scope does not walk the siblings"
    );
    let stopped = resolve(&parent.join("a/a.go"), &parent.join("a"), &root, "go");
    stopped.resolve_siblings(None, &|| true);
    assert!(
        stopped.siblings().is_empty(),
        "a walk the request stopped is not kept"
    );
    scope.resolve_siblings(None, &|| false);
    assert_eq!(
        scope.siblings(),
        [canonical.join("b").to_string_lossy().into_owned()]
    );
}

/// Build scripts off, spelled nested (`cargo: {buildScripts: {enable}}`) or
/// as the flat dotted key a configuration section lookup also finds, leaves
/// the Cargo cache directories unloaded; anything else does not.
#[test]
fn cargo_caches_are_unloaded_for_either_spelling_of_build_scripts_off() {
    let (_dir, root) = fixture();
    write(&root.join("src/lib.rs"), "pub fn a() {}\n");
    let unloaded = |language: &str, options: Option<serde_json::Value>| {
        let scope = resolve(&root.join("src/lib.rs"), &root, &root, "rust");
        let mut config = octocode_lsp::types::LspLanguageServerConfig {
            command: "rust-analyzer".into(),
            args: None,
            workspace_root: root.to_string_lossy().into_owned(),
            language_id: Some(language.into()),
            document_language_ids: Default::default(),
            initialization_options: options,
            env: None,
            max_memory_mb: None,
            source: Default::default(),
            light_load: false,
        };
        config.language_id = Some(language.into());
        scope.serve_with(&config).cargo_caches_unloaded
    };
    let off = json_fixture(r#"{"cargo": {"buildScripts": {"enable": false}}}"#);
    let flat_off = json_fixture(r#"{"cargo.buildScripts.enable": false}"#);
    assert!(unloaded("rust", Some(off)));
    assert!(unloaded("rust", Some(flat_off)));
    assert!(!unloaded(
        "rust",
        Some(json_fixture(r#"{"cargo.buildScripts.enable": true}"#))
    ));
    assert!(!unloaded("rust", None));
    assert!(!unloaded(
        "python",
        Some(json_fixture(r#"{"cargo.buildScripts.enable": false}"#))
    ));
}
