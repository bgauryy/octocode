use super::*;
use octocode_lsp::config::LspDiscoveryOptions;
use octocode_runtime_base::policy::path::PathPolicyConfig;
use serde_json::json;

#[test]
fn batch_prewarm_deduplicates_five_rows_in_one_workspace_to_single_anchor_and_manifest() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .expect("write Cargo.toml");
    std::fs::create_dir_all(dir.path().join("src/sub")).expect("mkdir src/sub");
    for name in [
        "src/lib.rs",
        "src/a.rs",
        "src/b.rs",
        "src/sub/c.rs",
        "src/sub/d.rs",
    ] {
        std::fs::write(dir.path().join(name), "pub fn item() {}\n").expect("write rs");
    }
    std::fs::write(dir.path().join("src/index.ts"), "export const x = 1;\n").expect("write ts");

    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(dir.path().to_path_buf()),
        ..Default::default()
    })
    .expect("policy");
    let discovery = LspDiscoveryOptions {
        invocation_dir: Some(dir.path().to_path_buf()),
        ..Default::default()
    };
    let batch = BatchPrewarm::default();

    let scheduled_rs: usize = [
        "src/lib.rs",
        "src/a.rs",
        "src/b.rs",
        "src/sub/c.rs",
        "src/sub/d.rs",
    ]
    .into_iter()
    .filter(|rel| batch.should_schedule_anchor(&dir.path().join(rel), &discovery))
    .count();
    assert_eq!(
        scheduled_rs, 1,
        "five Rust files in one Cargo workspace must schedule anchor prewarm once"
    );

    assert!(
        batch.should_schedule_anchor(&dir.path().join("src/index.ts"), &discovery),
        "a distinct language extension in the same workspace still schedules its own server"
    );

    let manifest_batches: Vec<Vec<Value>> = (0..5)
        .map(|row| {
            batch.unseen_manifest_paths(
                &paths,
                &json!({"path": "Cargo.toml"}),
                &json!({"files": [{"path": "Cargo.toml"}, {"path": format!("src/row_{row}.rs")}]}),
            )
        })
        .collect();
    let cargo_mentions: usize = manifest_batches
        .iter()
        .flatten()
        .filter(|entry| entry.as_str() == Some("Cargo.toml"))
        .count();
    assert_eq!(
        cargo_mentions, 1,
        "repeated Cargo.toml references across a 5-row batch must schedule manifest prewarm once"
    );
}

#[test]
fn batch_prewarm_schedules_root_files_once_in_either_order() {
    let dir = tempfile::tempdir().expect("workspace");
    std::fs::write(dir.path().join("package.json"), "{}").expect("manifest");
    std::fs::create_dir(dir.path().join("src")).expect("src");
    for file in ["a.ts", "b.ts", "src/c.ts"] {
        std::fs::write(dir.path().join(file), "export const a = 1;").expect("source");
    }
    let discovery = LspDiscoveryOptions {
        invocation_dir: Some(dir.path().to_path_buf()),
        ..Default::default()
    };
    for files in [["a.ts", "b.ts", "src/c.ts"], ["src/c.ts", "a.ts", "b.ts"]] {
        let batch = BatchPrewarm::default();
        assert_eq!(
            files.map(|file| batch.should_schedule_anchor(&dir.path().join(file), &discovery)),
            [true, false, false]
        );
    }
}
