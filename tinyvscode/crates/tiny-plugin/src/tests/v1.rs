use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use std::io::Write as _;

use crate::manifest::{PluginManifest, url_matches_host_permissions, validate_host_pattern};
use crate::package::{PackageSource, stage_install, uninstall_plugin};
use crate::sig::{TrustTier, hex_encode, sign_directory, verify_directory};
use crate::view::ViewNode;
use crate::{Host, Permission, Placement, Plugin};

const V1_MANIFEST: &str = r#"
manifest_version = 1
id = "gh-issues"
name = "GitHub Issues"
version = "0.2.0"
description = "Triage issues from the right panel and footer"
author = "tinyeditor"
homepage = "https://github.com/bgauryy/tiny-editor"
permissions = ["read:workspace", "storage", "ui", "events", "net:http", "agent"]
host_permissions = ["https://api.github.com/repos/*", "http://127.0.0.1:8787/*"]

[[trigger]]
kind = "language"
values = ["rs", "toml"]

[[command]]
id = "gh-issues.sync"
title = "GitHub Issues: Sync"

[[keybinding]]
command = "gh-issues.sync"
key = "Mod+Shift+I"
when = "editor"

[[view]]
id = "gh-issues.panel"
title = "Issues"
placement = "right"

[[status]]
id = "gh-issues.footer"
title = "Issues"
align = "right"
priority = 20
click = { kind = "menu", menu = "gh-issues.footer" }

[[menu]]
where = "status"
target = "gh-issues.footer"
command = "gh-issues.sync"

[[on]]
event = "file:saved"
extensions = ["rs"]

[agent.context]
summary = "GitHub Issues plugin active"

[[agent.tool]]
name = "list_open"
description = "List cached open issues"
read_only = true
input_schema = { type = "object", properties = {} }
"#;

const V1_WASM: &str = r#"
  (module
    (import "tiny" "call" (func $call (param i32 i32 i32 i32) (result i64)))
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 2048))
    (data (i32.const 0) "fs.read")
    (data (i32.const 32) "{\"path\":\"notes.txt\"}")
    (data (i32.const 96) "editor.apply_edit")
    (data (i32.const 128) "{}")
    (data (i32.const 160) "[{\"kind\":\"heading\",\"text\":\"Issues\"},{\"kind\":\"button\",\"id\":\"sync\",\"label\":\"Sync\",\"primary\":true}]")
    (func (export "tiny_alloc") (param $len i32) (result i32)
      (local $ptr i32)
      (local.set $ptr (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get $len)))
      (local.get $ptr))
    (func (export "tiny_view") (param $id i32) (param $id_len i32) (result i64)
      (i64.or (i64.shl (i64.const 160) (i64.const 32)) (i64.const 96)))
    (func (export "tiny_event") (param $k i32) (param $kl i32) (param $j i32) (param $jl i32) (result i64)
      ;; If payload contains "deny" ('d' at first byte of kind? Check kind == "deny_test" -> first char 'd' = 100)
      (if (result i64) (i32.eq (i32.load8_u (local.get $k)) (i32.const 100))
        (then (call $call (i32.const 96) (i32.const 17) (i32.const 128) (i32.const 2)))
        (else (call $call (i32.const 0) (i32.const 7) (i32.const 32) (i32.const 20))))))
"#;

struct V1Host;
impl Host for V1Host {
    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        (path == "notes.txt").then(|| b"hello v1".to_vec())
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
}

#[test]
fn manifest_v1_parses_and_enforces_cross_field_rules() {
    let m = PluginManifest::parse_v1(V1_MANIFEST).unwrap();
    assert_eq!(m.id, "gh-issues");
    assert_eq!(m.views[0].placement, Placement::Right);
    assert!(m.permissions.contains(&Permission::NetHttp));
    assert_eq!(m.agent.tool[0].name, "list_open");
    assert!(m.triggers[0].matches_language("rs"));
    assert!(m.subscriptions[0].matches("file:saved", Some("src/main.rs"), None));
    assert!(!m.subscriptions[0].matches("file:saved", Some("README.md"), None));

    // net:http without host_permissions is rejected
    let no_hosts = V1_MANIFEST.replace(
        "host_permissions = [\"https://api.github.com/repos/*\", \"http://127.0.0.1:8787/*\"]\n",
        "",
    );
    assert!(PluginManifest::parse_v1(&no_hosts).is_err());

    // [[on]] without `events` permission is rejected
    let no_events = V1_MANIFEST.replace("\"events\", ", "");
    assert!(PluginManifest::parse_v1(&no_events).is_err());
}

#[test]
fn v1_wasm_tiny_call_and_view_nodes_and_capability_gate() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("plugin.toml"), V1_MANIFEST).unwrap();
    std::fs::write(
        dir.path().join("plugin.wasm"),
        wat::parse_str(V1_WASM).unwrap(),
    )
    .unwrap();

    let mut plugin = Plugin::from_folder(dir.path(), Box::new(V1Host)).unwrap();
    assert_eq!(plugin.id(), "gh-issues");

    // Allowed `fs.read` via `tiny.call`
    let out = plugin.run("gh-issues.sync", "").unwrap();
    assert!(out.contains("hello v1"), "{out}");

    // Denied `editor.apply_edit` (plugin lacks `write:editor`)
    let denied = plugin.event("deny_test", "{}").unwrap();
    assert!(denied.contains("permission_denied"), "{denied}");

    // Structured ViewNode JSON array from `tiny_view`
    let nodes = plugin.view_nodes("gh-issues.panel").unwrap();
    assert_eq!(nodes.len(), 2);
    assert!(matches!(&nodes[0], ViewNode::Heading { text } if text == "Issues"));
    assert!(matches!(&nodes[1], ViewNode::Button { id, primary: true, .. } if id == "sync"));
}

#[test]
fn host_permissions_matching_and_ssrf_blocking() {
    let patterns = vec![
        "https://api.github.com/repos/*".to_owned(),
        "https://*.example.com/v1/*".to_owned(),
        "http://127.0.0.1:8787/*".to_owned(),
    ];
    url_matches_host_permissions(
        "https://api.github.com/repos/bgauryy/tiny-editor",
        &patterns,
    )
    .unwrap();
    url_matches_host_permissions("https://sub.example.com/v1/items", &patterns).unwrap();
    url_matches_host_permissions("http://127.0.0.1:8787/health", &patterns).unwrap();

    // Unlisted origin or wrong port is rejected
    assert!(url_matches_host_permissions("https://evil.org/repos/x", &patterns).is_err());
    assert!(url_matches_host_permissions("http://127.0.0.1:9999/health", &patterns).is_err());

    // Plain HTTP to remote host and private/metadata IPs are rejected against SSRF
    assert!(validate_host_pattern("http://api.github.com/*").is_err());
    assert!(validate_host_pattern("https://169.254.169.254/*").is_err());
    assert!(validate_host_pattern("https://10.0.0.1/*").is_err());
    assert!(validate_host_pattern("https://192.168.1.5/*").is_err());
    assert!(
        url_matches_host_permissions("https://127.0.0.1/secret", &["*://*/*".to_owned()]).is_err()
    );
}

fn pack_ustar_gz(src_dir: &std::path::Path, out_archive: &std::path::Path) {
    let mut tar = Vec::new();
    for name in ["plugin.toml", "plugin.wasm", "plugin.sig"] {
        let p = src_dir.join(name);
        if !p.is_file() {
            continue;
        }
        let data = std::fs::read(&p).unwrap();
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        let size_oct = format!("{:011o}", data.len());
        header[124..135].copy_from_slice(size_oct.as_bytes());
        header[136..147].copy_from_slice(b"00000000000");
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        let chk = format!("{sum:06o}\0 ");
        header[148..156].copy_from_slice(chk.as_bytes());
        tar.extend_from_slice(&header);
        tar.extend_from_slice(&data);
        let rem = data.len() % 512;
        if rem != 0 {
            tar.extend(std::iter::repeat_n(0u8, 512 - rem));
        }
    }
    tar.extend(std::iter::repeat_n(0u8, 1024));
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar).unwrap();
    std::fs::write(out_archive, gz.finish().unwrap()).unwrap();
}

#[test]
fn registry_stage_commit_tamper_detection_and_uninstall() {
    let tmp = tempfile::TempDir::new().unwrap();
    let pkg_src = tmp.path().join("src-pkg");
    std::fs::create_dir_all(&pkg_src).unwrap();
    std::fs::write(pkg_src.join("plugin.toml"), V1_MANIFEST).unwrap();
    std::fs::write(
        pkg_src.join("plugin.wasm"),
        wat::parse_str(V1_WASM).unwrap(),
    )
    .unwrap();

    // RFC 8032 §7.1 test seed #1 -> matches TINYEDITOR_OFFICIAL_PUBKEYS[0]!
    let official_seed = B64.encode(
        (0..64)
            .step_by(2)
            .map(|i| {
                u8::from_str_radix(
                    &"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"[i..i + 2],
                    16,
                )
                .unwrap()
            })
            .collect::<Vec<u8>>(),
    );
    let sig = sign_directory(&pkg_src, &official_seed, Some("tinyeditor-official-2026")).unwrap();
    let (pkg_sha, tier) = verify_directory(&pkg_src, &[]).unwrap();
    assert!(matches!(tier, TrustTier::VerifiedOfficial { .. }));

    let archive_path = tmp.path().join("gh-issues-0.2.0.tinyplugin");
    pack_ustar_gz(&pkg_src, &archive_path);
    let archive_sha = hex_encode(&Sha256::digest(std::fs::read(&archive_path).unwrap()));

    let index_path = tmp.path().join("index.toml");
    let index_toml = format!(
        "registry_version = 1\n\n[[plugin]]\nid = \"gh-issues\"\nname = \"GitHub Issues\"\nversion = \"0.2.0\"\ndescription = \"Issues\"\ndownload_url = \"file://{}\"\narchive_sha256 = {:?}\npackage_sha256 = {:?}\npublic_key = {:?}\n",
        archive_path.display(),
        archive_sha,
        pkg_sha,
        sig.public_key
    );
    std::fs::write(&index_path, index_toml).unwrap();

    let plugins_dir = tmp.path().join("plugins");
    let trash_dir = tmp.path().join("trash");
    let reg_url = format!("file://{}", index_path.display());

    let staged = stage_install(
        &plugins_dir,
        &PackageSource::parse("gh-issues", false).unwrap(),
        Some(&reg_url),
        &[],
    )
    .unwrap();
    assert_eq!(staged.manifest.id, "gh-issues");
    assert!(matches!(staged.trust, TrustTier::VerifiedOfficial { .. }));

    let (installed_dir, receipt) = staged.commit(&plugins_dir).unwrap();
    assert!(installed_dir.join(".install.toml").is_file());
    assert_eq!(receipt.id, "gh-issues");

    // Tampered file in signed directory is immediately rejected by verify_directory
    std::fs::write(
        installed_dir.join("plugin.toml"),
        format!("{V1_MANIFEST}\n"),
    )
    .unwrap();
    assert!(verify_directory(&installed_dir, &[]).is_err());

    // Uninstall moves plugin cleanly to trash
    let moved = uninstall_plugin(&plugins_dir, Some(&trash_dir), "gh-issues").unwrap();
    assert!(!installed_dir.exists());
    assert!(moved.exists());
}

#[cfg(unix)]
#[test]
fn escaping_symlink_in_local_plugin_is_rejected() {
    let tmp = tempfile::TempDir::new().unwrap();
    let pkg = tmp.path().join("evil-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("plugin.toml"), V1_MANIFEST).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", pkg.join("leak.txt")).unwrap();

    let plugins_dir = tmp.path().join("plugins");
    let res = stage_install(
        &plugins_dir,
        &PackageSource::LocalDir {
            path: pkg,
            dev_link: false,
        },
        None,
        &[],
    );
    assert!(res.is_err());
}
