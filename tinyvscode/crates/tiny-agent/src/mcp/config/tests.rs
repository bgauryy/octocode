use super::*;
use serde_json::json;
use std::fs;

fn scratch() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-workspace-mcp-tests");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn discovery_is_passive_and_approval_binds_root_origin_and_exact_arguments() {
    let dir = scratch();
    let path = dir.path().join("mcp.json");
    let first=json!({"servers":{"files":{"command":"a-command-which-does-not-exist", "args":["fixture-one"]},"remote":{"type":"http","url":"https://example.invalid/private-path"}}}).to_string();
    fs::write(&path, &first).unwrap();
    let catalog = discover(dir.path()).unwrap();
    assert_eq!(catalog.len(), 2);
    assert!(!catalog[0].http);
    assert!(catalog[1].http);
    assert!(
        catalog[0]
            .preview
            .contains(r#"["a-command-which-does-not-exist","fixture-one"]"#)
    );
    assert!(
        catalog[1]
            .preview
            .contains("https://example.invalid/private-path")
    );
    let approved = &catalog[0].revision;
    let Launch::Stdio { args, .. } = resolve(dir.path(), "files", approved).unwrap() else {
        panic!()
    };
    assert_eq!(args, ["fixture-one"]);
    let other = scratch();
    fs::write(other.path().join("mcp.json"), &first).unwrap();
    assert!(resolve(other.path(), "files", approved).is_err());
    fs::write(&path, first.replace("fixture-one", "fixture-two")).unwrap();
    assert!(resolve(dir.path(), "files", approved).is_err());
    fs::create_dir(dir.path().join(".agent")).unwrap();
    fs::write(dir.path().join(".agent/mcp.json"), first).unwrap();
    assert!(resolve(dir.path(), "files", approved).is_err());
    let rebound = discover(dir.path()).unwrap();
    let Launch::Stdio { args, .. } = resolve(dir.path(), "files", &rebound[0].revision).unwrap()
    else {
        panic!()
    };
    assert_eq!(args, ["fixture-one"]);
}

#[test]
fn invalid_overrides_never_fall_back_or_echo_values() {
    let dir = scratch();
    fs::write(dir.path().join("mcp.json"),json!({"mcpServers":{"valid":{"command":"fixture"},"keep":{"command":"keep"},"disabled":{"command":"old"}}}).to_string()).unwrap();
    fs::create_dir(dir.path().join(".agent")).unwrap();
    fs::write(
        dir.path().join(".agent/mcp.json"),
        json!({"mcpServers":{
            "valid":{"command":"fixture","env":{"KEY":"private-value"}},
            "auth":{"url":"https://user:private-value@example.invalid"},
            "headers":{"url":"https://example.invalid","headers":{"Authorization":"private-value"}},
            "q":{"url":"https://example.invalid/?key=private-value"},
            "subst":{"command":"fixture","args":["${input:private-value}"]},
            "token":{"command":"fixture","args":["--token","private-value"]},
            "windows_subst":{"command":"fixture","args":["%WORKSPACE_TOKEN%"]},
            "embedded_secret":{"command":"fixture","args":["--endpoint=https://user:private-value@example.invalid"]},
            "shell_flag":{"command":"sh","args":["-c","run --client_secret private-value"]},
            "disabled":{"command":"ignored","disabled":true}
        }})
        .to_string(),
    )
    .unwrap();
    let catalog = inspect(dir.path()).unwrap();
    assert_eq!(catalog.servers.len(), 1);
    assert_eq!(catalog.servers[0].id, "keep");
    assert_eq!(catalog.notices.len(), 9);
    assert!(catalog.notices.iter().all(|e| !e.contains("private-value")));
}

#[cfg(unix)]
#[test]
fn symlinked_file_or_parent_is_rejected_without_reading_outside() {
    use std::os::unix::fs::symlink;
    let dir = scratch();
    let outside = scratch();
    fs::write(
        outside.path().join("mcp.json"),
        r#"{"servers":{"outside":{"command":"fixture"}}}"#,
    )
    .unwrap();
    let file = dir.path().join("mcp.json");
    symlink(outside.path().join("mcp.json"), &file).unwrap();
    assert!(discover(dir.path()).is_err());
    fs::remove_file(file).unwrap();
    symlink(outside.path(), dir.path().join(".agent")).unwrap();
    assert!(discover(dir.path()).is_err());
}

#[test]
fn model_recommendations_merge_per_profile_without_requiring_a_server() {
    let dir = scratch();
    fs::write(
        dir.path().join("mcp.json"),
        json!({"tinyeditor":{"models":{
            "work":["old"], "unchanged":["vendor/model:tag","vendor/model:tag"],"cleared":["old"]
        }}})
        .to_string(),
    )
    .unwrap();
    let empty = inspect(dir.path()).unwrap();
    assert!(empty.servers.is_empty() && empty.notices.is_empty());
    fs::create_dir(dir.path().join(".agent")).unwrap();
    fs::write(
        dir.path().join(".agent/mcp.json"),
        json!({"servers":{"docs":{"command":"never-start"}},"tinyeditor":{"models":{
            "work":["second","first","second"],"cleared":[]
        }}})
        .to_string(),
    )
    .unwrap();
    let picks = model_preferences(dir.path()).unwrap();
    assert_eq!(picks["work"], ["second", "first"]);
    assert_eq!(picks["unchanged"], ["vendor/model:tag"]);
    assert!(picks["cleared"].is_empty());
    assert_eq!(inspect(dir.path()).unwrap().servers[0].id, "docs");
}

#[test]
fn model_suggestions_reject_connection_definitions_and_dynamic_strings_without_echoing_them() {
    let dir = scratch();
    for invalid in [
        json!({"host":"https://private-value.invalid","apiKey":"private-value"}),
        json!(["https://private-value.invalid"]),
        json!(["${private-value}"]),
        json!(["!private-value"]),
        json!(["hello\nprivate-value"]),
    ] {
        fs::write(
            dir.path().join("mcp.json"),
            json!({"tinyeditor":{"models":{"my-profile":invalid}}}).to_string(),
        )
        .unwrap();
        let error = model_preferences(dir.path()).unwrap_err().to_string();
        assert!(!error.contains("private-value"));
    }
}

#[test]
fn workspace_provider_import_sources_merge_whole_definitions_and_need_no_servers() {
    let dir = scratch();
    fs::write(dir.path().join("mcp.json"),json!({"tinyeditor":{"providers":{"keep":{"api":"one"},"replace":{"api":"old","apiKey":"unused"}}}}).to_string()).unwrap();
    fs::create_dir(dir.path().join(".agent")).unwrap();
    fs::write(
        dir.path().join(".agent/mcp.json"),
        json!({"tinyeditor":{"providers":{"replace":{"api":"new"}}}}).to_string(),
    )
    .unwrap();
    assert!(inspect(dir.path()).unwrap().servers.is_empty());
    assert_eq!(
        provider_definitions(dir.path()).unwrap(),
        json!({"keep":{"api":"one"},"replace":{"api":"new"}})
    );
    fs::write(
        dir.path().join(".agent/mcp.json"),
        r#"{"tinyeditor":{"providers":"private-value"}}"#,
    )
    .unwrap();
    let error = provider_definitions(dir.path()).unwrap_err().to_string();
    assert!(!error.contains("private-value"));
}
