//! Project manifests: the built-in project markers and the `rootMarkers` of
//! `lsp-servers.json` entries name the source extensions of the server they
//! start, for any language server.
use super::super::{LspDiscoveryOptions, ProjectManifests};
use crate::test_support::TmpDir;
use std::path::Path;

fn sorted(mut extensions: Vec<&str>) -> Vec<&str> {
    extensions.sort_unstable();
    extensions
}

/// A built-in marker names its language's sources: `Cargo.toml` the Rust
/// files, `package.json` every TypeScript and JavaScript spelling, a
/// solution glob the C# files. A file no route marks names none.
#[test]
fn built_in_markers_name_their_servers_sources() {
    let manifests = ProjectManifests::load("/w", &LspDiscoveryOptions::default());
    assert_eq!(manifests.sources_of(Path::new("/w/Cargo.toml")), ["rs"]);
    assert_eq!(
        manifests.sources_of(Path::new("/w/crates/a/Cargo.toml")),
        ["rs"]
    );
    let typescript = sorted(manifests.sources_of(Path::new("/w/package.json")));
    assert!(
        ["ts", "tsx", "js", "jsx"]
            .iter()
            .all(|extension| typescript.contains(extension)),
        "{typescript:?}"
    );
    assert_eq!(manifests.sources_of(Path::new("/w/app.sln")), ["cs"]);
    assert_eq!(manifests.sources_of(Path::new("/w/go.mod")), ["go"]);
    for none in ["/w/README.md", "/w/src/lib.rs", "/w/Cargo.lock", "/w/sln"] {
        assert!(manifests.sources_of(Path::new(none)).is_empty(), "{none}");
    }
}

/// A user entry's `rootMarkers` are manifests of its server: a language no
/// built-in route knows starts from its own marker, and its family
/// siblings count as its sources.
#[test]
fn user_root_markers_name_their_entrys_sources() {
    let home = TmpDir::new();
    std::fs::write(
        home.join("lsp-servers.json"),
        r#"{"languageServers":{
            ".zig":{"command":"zls","languageId":"zig","rootMarkers":["build.zig"]},
            ".py":{"command":"pylsp","languageId":"python","rootMarkers":["tox.ini"]},
            ".go":{"command":"gopls","languageId":"go"}
        }}"#,
    )
    .expect("config");
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.to_path_buf()),
        ..LspDiscoveryOptions::default()
    };
    let manifests = ProjectManifests::load("/w", &options);
    assert_eq!(manifests.sources_of(Path::new("/w/build.zig")), ["zig"]);
    assert_eq!(
        sorted(manifests.sources_of(Path::new("/w/tool/tox.ini"))),
        ["py", "pyi"]
    );
    // An entry without markers adds none; the built-in ones still apply.
    assert_eq!(manifests.sources_of(Path::new("/w/go.mod")), ["go"]);
    assert!(manifests.sources_of(Path::new("/w/zls.json")).is_empty());
    // Without the user file, the marker is no manifest.
    let built_in = ProjectManifests::load("/w", &LspDiscoveryOptions::default());
    assert!(built_in.sources_of(Path::new("/w/build.zig")).is_empty());
}
