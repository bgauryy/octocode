//! Supervise managed stdio transports for the lifetime of their personal grant.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use tiny_config::{ConfigFile, McpServerSpec};

const CONFIG_CHECK_INTERVAL: Duration = Duration::from_millis(100);

pub(super) fn supervise(
    mut command: Command,
    home: &Path,
    id: &str,
    expected: &McpServerSpec,
) -> Result<()> {
    let mut watcher = ConfigFile::new(home);
    verify(&mut watcher, id, expected)?;
    let mut child = ManagedChild(Some(
        command
            .spawn()
            .context("Cannot start the managed MCP process")?,
    ));
    loop {
        verify(&mut watcher, id, expected)?;
        if let Some(status) = child.0.as_mut().expect("managed MCP process").try_wait()? {
            child.0.take();
            ensure!(
                status.success(),
                "Managed MCP process exited unsuccessfully"
            );
            return Ok(());
        }
        std::thread::sleep(CONFIG_CHECK_INTERVAL);
    }
}

fn verify(watcher: &mut ConfigFile, id: &str, expected: &McpServerSpec) -> Result<()> {
    if let Some(result) = watcher.poll() {
        let (config, _) = result?;
        ensure!(
            config.mcp.servers.get(id) == Some(expected),
            "The managed MCP grant was revoked or edited",
        );
    }
    Ok(())
}

struct ManagedChild(Option<Child>);

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn revocation_ends_a_running_managed_server_without_more_input() {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-live-stdio-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let directory = tempfile::tempdir_in(scratch).unwrap();
        let home = directory.path();
        let mut settings = tiny_config::PersonalSettings::load(home).unwrap();
        let server = McpServerSpec {
            command: "/bin/sh".to_owned(),
            args: vec!["-c".into(), "touch ready; exec /bin/sleep 10".into()],
            enabled: Some(true),
            ..McpServerSpec::default()
        };
        settings.save_server("example", &server).unwrap();
        let expected = settings.config.mcp.servers["example"].clone();
        let child_home = home.to_path_buf();
        let (sender, result) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut cmd = Command::new(&expected.command);
            cmd.current_dir(&child_home).args(&expected.args);
            sender
                .send(supervise(cmd, &child_home, "example", &expected))
                .unwrap();
        });
        let start = std::time::Instant::now();
        while !home.join("ready").is_file() && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            home.join("ready").is_file(),
            "managed connector did not start"
        );
        settings.remove_server("example").unwrap();
        let error = result
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap_err();
        assert!(error.to_string().contains("grant was revoked"));
        worker.join().unwrap();
    }
}
