//! A prewarm start downloads nothing: no call asked for its server.
use super::*;

/// The value `command` sets for `name`, when it sets one.
fn env_of(command: &tokio::process::Command, name: &str) -> Option<String> {
    command
        .as_std()
        .get_envs()
        .find(|(key, _)| *key == std::ffi::OsStr::new(name))
        .and_then(|(_, value)| value)
        .map(|value| value.to_string_lossy().into_owned())
}

/// A server a call asks for keeps the module source the call carries (Go
/// fetches what its project needs, as `go` would); a prewarm start runs with
/// module downloads off whatever the call carries, and the pool's prewarm
/// acquire is such a start.
#[tokio::test]
async fn a_prewarm_launch_turns_module_downloads_off() {
    if !node_available() {
        return;
    }
    let (_tmp, _root, mut config) = configurable_server("prewarm-launch", &[], None);
    let proxy = "https://proxy.example".to_owned();
    config.env = Some(std::collections::HashMap::from([
        ("PATH".to_owned(), std::env::var("PATH").unwrap_or_default()),
        (NO_MODULE_DOWNLOAD.0.to_owned(), proxy.clone()),
    ]));
    let asked = lifecycle::server_command(&config, None, Launch::Asked)
        .await
        .expect("asked command");
    assert_eq!(env_of(&asked, NO_MODULE_DOWNLOAD.0), Some(proxy));
    let prewarm = lifecycle::server_command(&config, None, Launch::Prewarm)
        .await
        .expect("prewarm command");
    assert_eq!(
        env_of(&prewarm, NO_MODULE_DOWNLOAD.0).as_deref(),
        Some(NO_MODULE_DOWNLOAD.1)
    );
    assert_eq!(NativeLspClient::new(config.clone()).launch(), Launch::Asked);

    let pool = crate::pool::LspClientPool::default();
    let warmed = pool
        .prewarm(config.clone())
        .await
        .expect("prewarm acquire")
        .expect("a started server");
    assert_eq!(warmed.launch(), Launch::Prewarm);
    pool.clear_all().await;
}
