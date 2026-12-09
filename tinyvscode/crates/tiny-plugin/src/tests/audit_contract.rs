//! Contract, archive-format parity, GitHub source parsing, and showcase plugin tests.

use std::io::{Read, Write};
use std::net::TcpListener;

use sha2::{Digest, Sha256};

use crate::manifest::KNOWN_V1_EVENTS;
use crate::package::{PackageSource, stage_install};
use crate::sig::{TrustTier, hex_encode, verify_directory};
use crate::view::ViewNode;
use crate::{Host, NoHost, Plugin};

#[test]
fn wasm_contract_rejects_empty_or_wrong_signature_modules_eagerly() {
    let manifest = r#"
manifest_version = 1
id = "broken"
name = "Broken"
version = "0.1.0"
description = "Declares runtime contributions without ABI exports"
permissions = ["ui", "events", "agent"]

[[command]]
id = "broken.run"
title = "Run"

[[view]]
id = "broken.panel"
title = "Panel"
placement = "right"

[[on]]
event = "file:saved"

[[agent.tool]]
name = "probe"
description = "Probe"
input_schema = { type = "object" }
"#;
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("plugin.toml"), manifest).unwrap();
    // 8-byte valid empty `(module)` with zero exports: must fail `validate_module_imports` (`--plugin check` / `stage_install`).
    std::fs::write(dir.path().join("plugin.wasm"), b"\0asm\x01\0\0\0").unwrap();
    let plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    let err = format!("{:#}", plugin.validate_module_imports().unwrap_err());
    assert!(err.contains("memory"), "{err}");

    // Exports `memory` and `tiny_alloc` with wrong signature `() -> i32`, missing `tiny_view`/`tiny_event`.
    let bad_sig = wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (func (export "tiny_alloc") (result i32) i32.const 0)
        )"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), bad_sig).unwrap();
    let plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    let err = format!("{:#}", plugin.validate_module_imports().unwrap_err());
    assert!(err.contains("tiny_alloc"), "{err}");
}

#[test]
fn github_urls_and_zip_catalog_archives_without_zip_extension_unpack_cleanly() {
    assert_eq!(
        PackageSource::parse(
            "https://github.com/octo/demo/releases/download/v1.2.0/demo.zip",
            false
        )
        .unwrap(),
        PackageSource::ArchiveUrl {
            url: "https://github.com/octo/demo/releases/download/v1.2.0/demo.zip".to_owned(),
        }
    );
    assert_eq!(
        PackageSource::parse("https://github.com/octo/demo/releases/tag/v1.2.0", false).unwrap(),
        PackageSource::GitHub {
            owner: "octo".to_owned(),
            repo: "demo".to_owned(),
            git_ref: Some("v1.2.0".to_owned()),
        }
    );
    assert_eq!(
        PackageSource::parse("https://github.com/octo/demo/tree/main", false).unwrap(),
        PackageSource::GitHub {
            owner: "octo".to_owned(),
            repo: "demo".to_owned(),
            git_ref: Some("main".to_owned()),
        }
    );

    // Build an in-memory `.zip` archive of signed `examples/plugin-polyglot` and serve it at a
    // catalog `download_url` ending in `.tinyplugin` so magic-byte zip sniffing is exercised.
    let polyglot_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-polyglot");
    let (pkg_sha, tier) = verify_directory(&polyglot_dir, &[]).unwrap();
    let TrustTier::VerifiedAuthor { public_key, .. } = tier else {
        panic!("expected VerifiedAuthor on polyglot");
    };

    let mut zip_bytes = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
        let opts = zip::write::SimpleFileOptions::default();
        for file in ["plugin.toml", "plugin.sig"] {
            zw.start_file(format!("plugin-polyglot/{file}"), opts)
                .unwrap();
            zw.write_all(&std::fs::read(polyglot_dir.join(file)).unwrap())
                .unwrap();
        }
        zw.finish().unwrap();
    }
    let archive_sha = hex_encode(&Sha256::digest(&zip_bytes));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dl_url = format!("http://127.0.0.1:{port}/assets/polyglot.tinyplugin");
    let index_toml = format!(
        "registry_version = 1\n\n[[plugin]]\nid = \"polyglot\"\nname = \"Polyglot Grammars\"\nversion = \"1.0.0\"\ndescription = \"Grammars\"\ndownload_url = \"{dl_url}\"\narchive_sha256 = \"{archive_sha}\"\npackage_sha256 = \"{pkg_sha}\"\npublic_key = \"{public_key}\"\n"
    );

    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 1024];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let (ctype, body): (&str, &[u8]) = if req.contains("/index.toml") {
                ("text/plain", index_toml.as_bytes())
            } else {
                ("application/octet-stream", zip_bytes.as_slice())
            };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        }
    });

    let scratch = tempfile::TempDir::new().unwrap();
    let staged = stage_install(
        scratch.path(),
        &PackageSource::Registry {
            id: "polyglot".to_owned(),
        },
        Some(&format!("http://127.0.0.1:{port}/index.toml")),
        std::slice::from_ref(&public_key),
    )
    .unwrap();
    server.join().unwrap();
    assert_eq!(staged.manifest.id, "polyglot");
    assert!(matches!(staged.trust, TrustTier::VerifiedOfficial { .. }));
    let _ = std::fs::remove_dir_all(&staged.staging_dir);
}

#[derive(Default)]
struct WorkbenchMockHost {
    kv: std::collections::BTreeMap<String, String>,
    /// The workspace's files, sorted; empty: the two of the small fixture.
    files: Vec<String>,
}

impl Host for WorkbenchMockHost {
    fn read_file(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn changes(&mut self) -> String {
        String::new()
    }
    fn diff(&mut self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn storage_get(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn storage_set(&mut self, _: &str, _: &[u8]) -> bool {
        true
    }
    fn run_in_terminal(&mut self, _: &str) {}
    fn notify(&mut self, _: &str) -> bool {
        true
    }
    fn call(&mut self, op: &str, req_json: &str) -> String {
        let v: serde_json::Value = serde_json::from_str(req_json).unwrap_or_default();
        let scope = v.get("scope").and_then(|s| s.as_str()).unwrap_or("global");
        match op {
            "fs.list" if self.files.is_empty() => {
                r#"{"ok":true,"data":{"files":["src/lib.rs","Cargo.toml"],"truncated":false,"next_after":null,"total_matched":2}}"#.to_owned()
            }
            // Pages as the app's host does: sorted, after a cursor, at most `limit`.
            "fs.list" => {
                let after = v.get("after").and_then(|s| s.as_str()).unwrap_or("");
                let limit = v.get("limit").and_then(serde_json::Value::as_u64).unwrap_or(5000);
                let limit = usize::try_from(limit).unwrap_or(5000).min(5000);
                let start = self.files.partition_point(|item| item.as_str() <= after);
                let rest = &self.files[start..];
                let page = &rest[..rest.len().min(limit)];
                let truncated = rest.len() > limit;
                serde_json::json!({"ok":true,"data":{
                    "files": page,
                    "truncated": truncated,
                    "next_after": truncated.then(|| page.last()).flatten(),
                    "total_matched": self.files.len(),
                }})
                .to_string()
            }
            "git.status" => r#"{"ok":true,"data":{"branch":"main","staged":[],"changed":[]}}"#.to_owned(),
            "config.get" => r#"{"ok":true,"data":{"value":"// Custom Banner"}}"#.to_owned(),
            "editor.active" => r#"{"ok":true,"data":{"path":"src/lib.rs","revision":3,"dirty":false,"cursor":0}}"#.to_owned(),
            "editor.read" => r#"{"ok":true,"data":{"path":"src/lib.rs","text":"fn main() {}\n","revision":3,"dirty":false}}"#.to_owned(),
            "editor.apply_edit" => r#"{"ok":true,"data":{"revision":4}}"#.to_owned(),
            "storage.get" => {
                let k = format!("{scope}:{}", v.get("key").and_then(|s| s.as_str()).unwrap_or(""));
                match self.kv.get(&k) {
                    Some(val) => serde_json::json!({"ok":true,"data":{"value":val}}).to_string(),
                    None => r#"{"ok":true,"data":{"value":null}}"#.to_owned(),
                }
            }
            "storage.set" => {
                let k = format!("{scope}:{}", v.get("key").and_then(|s| s.as_str()).unwrap_or(""));
                let val = v.get("value").and_then(|s| s.as_str()).unwrap_or("");
                self.kv.insert(k, val.to_owned());
                r#"{"ok":true}"#.to_owned()
            }
            "storage.delete" => {
                let k = format!("{scope}:{}", v.get("key").and_then(|s| s.as_str()).unwrap_or(""));
                let removed = self.kv.remove(&k).is_some();
                serde_json::json!({"ok":true,"data":{"deleted":removed}}).to_string()
            }
            "storage.list" => {
                let prefix = format!("{scope}:");
                let keys: Vec<String> = self
                    .kv
                    .keys()
                    .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
                    .collect();
                serde_json::json!({"ok":true,"data":{"keys":keys}}).to_string()
            }
            _ => r#"{"ok":true}"#.to_owned(),
        }
    }
}

#[test]
fn polyglot_and_workbench_showcase_examples_verify_and_exercise_all_16_events() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");

    // 1. Data-only `plugin-polyglot`: signed, zero Wasm, 3 languages, 2 LSP servers.
    let polyglot_dir = base.join("plugin-polyglot");
    let (_, poly_tier) = verify_directory(&polyglot_dir, &[]).unwrap();
    assert!(matches!(poly_tier, TrustTier::VerifiedAuthor { .. }));
    let poly = Plugin::from_folder(&polyglot_dir, Box::new(NoHost)).unwrap();
    assert!(!polyglot_dir.join("plugin.wasm").exists());
    assert_eq!(poly.languages().len(), 3);
    assert_eq!(poly.servers().len(), 2);

    // 2. Full-surface `plugin-workbench`: signed, 3 views + 2 status items + 16 events + 2 MCP tools.
    let wb_dir = base.join("plugin-workbench");
    let (_, wb_tier) = verify_directory(&wb_dir, &[]).unwrap();
    assert!(matches!(wb_tier, TrustTier::VerifiedAuthor { .. }));

    let mut wb = Plugin::from_folder(&wb_dir, Box::new(WorkbenchMockHost::default())).unwrap();
    assert_eq!(wb.manifest().subscriptions.len(), KNOWN_V1_EVENTS.len());

    // Deliver every one of the 16 canonical named events.
    for &ev in KNOWN_V1_EVENTS {
        let reply = wb
            .event(
                ev,
                r#"{"path":"src/lib.rs","branch":"main","id":"profile","value":"strict","banner_prefix":"// Strict","profile":"strict"}"#,
            )
            .unwrap();
        assert!(reply.contains("\"ok\":true"), "{ev} -> {reply}");
    }

    // Verify all 3 structured `ViewNode[]` views and both footer status items parse cleanly.
    for view_id in ["workbench.rail", "workbench.inspector", "workbench.events"] {
        let nodes = wb.view_nodes(view_id).unwrap();
        assert!(
            nodes.iter().any(|n| matches!(n, ViewNode::Heading { .. })),
            "missing heading in {view_id}"
        );
    }
    let left_status = wb.view("workbench.status_left").unwrap();
    let right_status = wb.view("workbench.status_right").unwrap();
    assert!(!left_status.is_empty() && !right_status.is_empty());

    // Run command + mutating & read-only MCP tools.
    let stamped = wb.run("workbench.stamp_header", "").unwrap();
    assert!(stamped.contains("Stamped src/lib.rs"), "{stamped}");

    let saved = wb
        .agent_tool("record_note", &serde_json::json!({ "note": "Ship v1" }))
        .unwrap();
    assert!(saved.contains("Ship v1"), "{saved}");

    let inspected: serde_json::Value = serde_json::from_str(
        &wb.agent_tool("inspect_workspace", &serde_json::json!({}))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inspected["ok"], true);
    assert_eq!(inspected["files"], 2);
    assert_eq!(inspected["note"], "Ship v1");
    assert_eq!(inspected["total_events"], KNOWN_V1_EVENTS.len() as u64);
    assert_eq!(
        inspected["event_counts"]
            .as_object()
            .map(serde_json::Map::len),
        Some(KNOWN_V1_EVENTS.len())
    );
}

#[test]
fn workbench_replies_reuse_guest_memory_after_warm_up() {
    let wb_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-workbench");
    let mut wb = Plugin::from_folder(&wb_dir, Box::new(WorkbenchMockHost::default())).unwrap();
    let (warm, end) = super::buffers::pages_across_repeats(&mut wb, |p| {
        format!("{:?}", p.view_nodes("workbench.inspector").unwrap())
    });
    assert_eq!(
        end, warm,
        "workbench view: guest pages grew from {warm} to {end}"
    );
    let large_args = serde_json::json!({ "prefix": "src/" });
    let (warm, end) = super::buffers::pages_across_repeats(&mut wb, |p| {
        p.agent_tool("inspect_workspace", &large_args).unwrap()
    });
    assert_eq!(
        end, warm,
        "workbench agent_tool: guest pages grew from {warm} to {end}"
    );
}

/// The views of the Workbench example cost the same in a large workspace as in a small one:
/// they ask the host for a count and a few names, never for every path. Listing 5,000 paths
/// to count them used up the call's instruction budget ("all fuel consumed").
#[test]
fn workbench_views_render_in_a_workspace_of_many_files() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-workbench");
    let files: Vec<String> = (0..20_000)
        .map(|at| format!("packages/native/crates/runtime/src/module_{at:06}/file.rs"))
        .collect();
    let host = WorkbenchMockHost {
        files,
        ..Default::default()
    };
    let mut plugin = Plugin::from_folder(&dir, Box::new(host)).unwrap();
    for view in ["workbench.rail", "workbench.inspector"] {
        let nodes = plugin
            .view_nodes(view)
            .unwrap_or_else(|err| panic!("{view}: {err:#}"));
        let text = format!("{nodes:?}");
        assert!(
            text.contains("20000"),
            "{view} shows the file count: {text}"
        );
    }
}
