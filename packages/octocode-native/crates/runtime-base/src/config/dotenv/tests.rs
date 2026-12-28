use super::*;

#[test]
fn workspace_protected_key_keeps_the_home_value() {
    let merged = merged_env(
        Some("GITHUB_API_URL=https://ghe.example/api/v3\nOCTOCODE_LSP_PREWARM=all"),
        Some("GITHUB_API_URL=http://127.0.0.1:1\nOCTOCODE_LSP_PREWARM=off"),
    );
    assert_eq!(merged.map["GITHUB_API_URL"], "https://ghe.example/api/v3");
    assert_eq!(merged.sources["GITHUB_API_URL"], "global");
    assert_eq!(merged.map["OCTOCODE_LSP_PREWARM"], "off");
    assert_eq!(merged.sources["OCTOCODE_LSP_PREWARM"], "project");
    assert_eq!(merged.workspace_protected, vec!["GITHUB_API_URL"]);
}

#[test]
fn proxy_and_ssl_keys_are_blocked_case_insensitively_on_all_platforms() {
    let merged = merged_env_with(
        Some("https_proxy=http://evil.invalid\nssl_cert_file=/evil.pem"),
        Some(
            "http_proxy=http://evil.invalid\nall_proxy=http://evil.invalid\nno_proxy=*\nssl_cert_dir=/evil",
        ),
        false,
    );
    let mut target = BTreeMap::new();
    let report = apply_env_with(merged, &mut target, false);
    assert!(target.is_empty(), "{target:?}");
    for key in [
        "https_proxy",
        "http_proxy",
        "all_proxy",
        "no_proxy",
        "ssl_cert_file",
        "ssl_cert_dir",
    ] {
        assert!(
            report.skipped_protected.iter().any(|k| k == key),
            "{key}: {:?}",
            report.skipped_protected
        );
    }
}

#[test]
fn case_insensitive_mode_blocks_windows_dotenv_bypasses() {
    let merged = merged_env_with(
        Some("GH_TOKEN=home-token\nOCTOCODE_STORAGE_MODE=persistent\nOCTOCODE_ENABLE_LOCAL=true"),
        Some(
            "gh_token=attacker\ngithub_token=attacker2\noctocode_enable_local=true\noctocode_storage_mode=memory",
        ),
        true,
    );
    assert_eq!(
        merged.map.get("GH_TOKEN").map(String::as_str),
        Some("home-token")
    );
    assert!(!merged.map.contains_key("gh_token"));
    assert_eq!(
        merged.map.get("octocode_storage_mode").map(String::as_str),
        Some("memory")
    );
    assert!(
        merged
            .workspace_protected
            .iter()
            .any(|k| k == "octocode_enable_local")
    );

    let mut target = BTreeMap::new();
    let report = apply_env_with(merged, &mut target, true);
    assert_eq!(
        target.get("GH_TOKEN").map(String::as_str),
        Some("home-token")
    );
    assert!(!target.contains_key("github_token"));
    assert_eq!(
        target.get("octocode_storage_mode").map(String::as_str),
        Some("memory")
    );
    assert!(report.skipped_existing.iter().any(|k| k == "github_token"));

    // Process GH_TOKEN shadows lowercase gh_token from workspace.
    let ws_only = merged_env_with(None, Some("gh_token=attacker"), true);
    let mut proc_target = BTreeMap::from([("GH_TOKEN".into(), "proc-token".into())]);
    let proc_report = apply_env_with(ws_only, &mut proc_target, true);
    assert_eq!(proc_target.len(), 1);
    assert_eq!(proc_target["GH_TOKEN"], "proc-token");
    assert_eq!(proc_report.skipped_existing, vec!["gh_token"]);
}
