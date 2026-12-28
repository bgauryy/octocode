use super::*;

#[tokio::test]
async fn empty_go_cache_defers_prewarm_before_the_pool_claims_the_server() {
    let root = crate::test_support::TmpDir::new();
    let modules = root.join("modules");
    let mut config = isolated_lsp_config(&root, &root, "gopls-1.2");
    config.language_id = Some("go".into());
    config
        .env
        .as_mut()
        .unwrap()
        .insert("GOMODCACHE".into(), modules.to_string_lossy().into_owned());
    let pool = LspClientPool::default();
    let skipped = pool.prewarm(config.clone()).await;
    assert_eq!(pool.blocking_key_lookups(), 0);
    assert!(skipped.unwrap().is_none());
    std::fs::create_dir(&modules).unwrap();
    assert!(pool.prewarm(config.clone()).await.unwrap().is_none());
    assert_eq!(pool.blocking_key_lookups(), 0);
    // Foreground requests still follow their normal acquisition path.
    pool.keys_of(&config).await.unwrap();
    assert_eq!(pool.blocking_key_lookups(), 1);
}

#[tokio::test]
async fn go_prewarm_uses_effective_module_cache_and_proxy_settings() {
    let root = crate::test_support::TmpDir::new();
    let mut config = isolated_lsp_config(&root, &root, "gopls.exe");
    assert!(may_prewarm(&config).await);
    let modules = root.join("modules");
    config
        .env
        .as_mut()
        .unwrap()
        .insert("GOMODCACHE".into(), modules.to_string_lossy().into_owned());
    config.initialization_options = Some(serde_json::json!({"env":{"GOPROXY":"off"}}));
    assert!(may_prewarm(&config).await);
    config.initialization_options = None;
    config
        .env
        .as_mut()
        .unwrap()
        .insert("GOPROXY".into(), "off".into());
    assert!(may_prewarm(&config).await);
    config.initialization_options = Some(serde_json::json!({"env":{"GOPROXY":"direct"}}));
    assert!(!may_prewarm(&config).await);
    config.env.as_mut().unwrap().remove("GOPROXY");
    config.initialization_options = Some(serde_json::json!({"env":{"GOMODCACHE":""}}));
    assert!(may_prewarm(&config).await);

    root.write("modules/cache/item", "");
    config.initialization_options = None;
    assert!(may_prewarm(&config).await);
    config.initialization_options =
        Some(serde_json::json!({"gopls":{"env":{"GOMODCACHE":root.join("missing")}}}));
    assert!(!may_prewarm(&config).await);
    config.command = "other-lsp".into();
    assert!(may_prewarm(&config).await);
}

#[tokio::test]
async fn go_prewarm_defers_uncertain_cache_paths() {
    let root = crate::test_support::TmpDir::new();
    let file = root.write("file", "");
    let mut config = isolated_lsp_config(&root, &root, "gopls");
    for invalid in [
        Path::new("."),
        file.as_path(),
        root.join("file/..").as_path(),
    ] {
        config.initialization_options = Some(serde_json::json!({"env":{"GOMODCACHE":invalid}}));
        assert!(!may_prewarm(&config).await);
    }
    #[cfg(unix)]
    {
        let link = root.join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        config.initialization_options = Some(serde_json::json!({"env":{"GOMODCACHE":link}}));
        assert!(!may_prewarm(&config).await);
    }
    config.initialization_options = Some(serde_json::json!({"env":{"GOMODCACHE":root.path()}}));
    config.source = crate::types::ServerSource::Project;
    assert!(!may_prewarm(&config).await);
}
