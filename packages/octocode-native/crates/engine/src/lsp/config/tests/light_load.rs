//! A trusted fetched checkout loads light: a server rooted under a
//! light-load root starts with its light options (rust-analyzer's
//! `cargo.noDeps`, an entry's `fetchedInitializationOptions`) and says so;
//! the same server elsewhere starts as before, and untrusted fetched code
//! still starts none.
use super::super::{LspDiscoveryOptions, default_server_for_file, user_config_problems_for};
use crate::test_support::TmpDir;
use serde_json::json;
use std::path::{Path, PathBuf};

struct Layout {
    _dir: TmpDir,
    home: PathBuf,
    clones: PathBuf,
    work: PathBuf,
}

/// A home holding `lsp_servers` (when given), a clone under its `clones`
/// root and a checkout of the user's own, each one Cargo package with a
/// `.rs` and a `.foo` source.
fn layout(lsp_servers: Option<serde_json::Value>) -> Layout {
    let dir = TmpDir::new();
    let root = PathBuf::from(dir.path()).canonicalize().expect("canonical");
    let (home, work) = (root.join("home"), root.join("work"));
    let clones = home.join("clones");
    for project in [clones.join("o/r/main"), work.clone()] {
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::write(project.join("Cargo.toml"), "[package]\nname = \"r\"\n").expect("manifest");
        std::fs::write(project.join("src/lib.rs"), "pub fn r() {}\n").expect("rust");
        std::fs::write(project.join("src/a.foo"), "a\n").expect("custom");
    }
    if let Some(servers) = lsp_servers {
        std::fs::write(home.join("lsp-servers.json"), servers.to_string()).expect("config");
    }
    Layout {
        _dir: dir,
        home,
        clones,
        work,
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Layout {
    fn clone_root(&self) -> PathBuf {
        self.clones.join("o/r/main")
    }

    /// Options with fetched code trusted (`lsp.trustFetchedCode`): nothing
    /// refused, the clones root kept as a light-load root.
    fn trusted(&self) -> LspDiscoveryOptions {
        LspDiscoveryOptions {
            octocode_home: Some(self.home.clone()),
            light_load_roots: vec![self.clones.clone()],
            ..LspDiscoveryOptions::default()
        }
    }

    /// The route of `file` under the project at `root`.
    fn route(
        &self,
        root: &Path,
        file: &str,
        options: &LspDiscoveryOptions,
    ) -> Option<crate::lsp::types::LspLanguageServerConfig> {
        default_server_for_file(&text(&root.join(file)), &text(root), options)
    }
}

/// Built-in rust-analyzer adds `cargo.noDeps` over its headless options for
/// a trusted clone, and marks the launch; the user's own checkout keeps
/// dependency loading and no mark.
#[test]
fn built_in_rust_analyzer_loads_a_trusted_clone_without_dependencies() {
    let at = layout(None);
    let options = at.trusted();
    let light = at
        .route(&at.clone_root(), "src/lib.rs", &options)
        .expect("clone route");
    let light_options = light.initialization_options.clone().expect("options");
    assert_eq!(light_options.pointer("/cargo/noDeps"), Some(&json!(true)));
    assert_eq!(
        light_options.pointer("/cargo/buildScripts/enable"),
        Some(&json!(false)),
        "the headless defaults stay"
    );
    assert!(light.light_load);
    let own = at
        .route(&at.work, "src/lib.rs", &options)
        .expect("own route");
    let own_options = own.initialization_options.expect("options");
    assert_eq!(own_options.pointer("/cargo/noDeps"), None);
    assert!(!own.light_load);
    // A different launch: the two never share a pooled server.
    assert_ne!(Some(light_options), Some(own_options));
}

/// Without the opt-in the clone is refused as before: no server, light or not.
#[test]
fn untrusted_fetched_code_still_starts_no_server() {
    let at = layout(None);
    let refusing = LspDiscoveryOptions {
        fetched_code_roots: vec![at.clones.clone()],
        ..at.trusted()
    };
    assert!(
        at.route(&at.clone_root(), "src/lib.rs", &refusing)
            .is_none()
    );
    assert!(at.route(&at.work, "src/lib.rs", &refusing).is_some());
}

/// A user entry's `fetchedInitializationOptions` merge over its
/// `initializationOptions` only for a trusted clone, and mark the launch; an
/// entry without them, for a server with no light defaults, loads as before.
#[test]
fn an_entrys_fetched_options_merge_only_under_a_light_load_root() {
    let at = layout(Some(json!({"languageServers": {
        ".foo": {
            "command": "foo-ls",
            "languageId": "foo",
            "initializationOptions": {"index": "full", "nested": {"keep": 1}},
            "fetchedInitializationOptions": {"index": "workspace", "nested": {"deps": false}}
        },
        ".bar": {"command": "bar-ls", "languageId": "bar"}
    }})));
    let options = at.trusted();
    assert!(
        user_config_problems_for(".foo", &text(&at.work), &options).is_empty(),
        "fetchedInitializationOptions is an entry field"
    );
    let light = at
        .route(&at.clone_root(), "src/a.foo", &options)
        .expect("clone route");
    assert_eq!(
        light.initialization_options,
        Some(json!({"index": "workspace", "nested": {"keep": 1, "deps": false}}))
    );
    assert!(light.light_load);
    let own = at
        .route(&at.work, "src/a.foo", &options)
        .expect("own route");
    assert_eq!(
        own.initialization_options,
        Some(json!({"index": "full", "nested": {"keep": 1}}))
    );
    assert!(!own.light_load);
    std::fs::write(at.clone_root().join("src/b.bar"), "b\n").expect("bar");
    let plain = at
        .route(&at.clone_root(), "src/b.bar", &options)
        .expect("bar route");
    assert!(!plain.light_load, "nothing made this launch light");
}

/// A user's rust-analyzer entry gets the light default under its own
/// options: a `cargo.noDeps` it sets itself wins, and then nothing is light.
#[test]
fn a_users_rust_analyzer_choice_wins_over_the_light_default() {
    let entry = |options: serde_json::Value| {
        json!({"languageServers": {".rs": {
            "command": "rust-analyzer",
            "languageId": "rust",
            "initializationOptions": options
        }}})
    };
    let at = layout(Some(entry(json!({"cargo": {"features": "all"}}))));
    let light = at
        .route(&at.clone_root(), "src/lib.rs", &at.trusted())
        .expect("route");
    let options = light.initialization_options.clone().expect("options");
    assert_eq!(options.pointer("/cargo/noDeps"), Some(&json!(true)));
    assert_eq!(options.pointer("/cargo/features"), Some(&json!("all")));
    assert!(light.light_load);
    let at = layout(Some(entry(json!({"cargo": {"noDeps": false}}))));
    let chosen = at
        .route(&at.clone_root(), "src/lib.rs", &at.trusted())
        .expect("route");
    assert_eq!(
        chosen
            .initialization_options
            .as_ref()
            .and_then(|options| options.pointer("/cargo/noDeps")),
        Some(&json!(false))
    );
    assert!(!chosen.light_load);
}
