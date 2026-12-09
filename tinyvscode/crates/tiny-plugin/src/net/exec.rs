//! Process-group-isolated `curl` invocation and `0700` request-body scratch files.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

use super::{MAX_RESPONSE_BODY_BYTES, parse_http_response};

static NEXT_REQ_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct HopSpec<'a> {
    pub url: &'a str,
    pub connect_to: &'a str,
    pub method: &'a str,
    pub headers: &'a BTreeMap<String, String>,
    pub body: Option<&'a [u8]>,
    pub max_secs: u64,
    pub scratch_dir: Option<&'a Path>,
}

struct TempReqGuard(PathBuf);

impl Drop for TempReqGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) fn run_curl_once(
    hop: &HopSpec<'_>,
    cancel: Option<&AtomicBool>,
) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    let tmp_guard = if let Some(bytes) = hop.body {
        let dir = prepare_scratch_dir(hop.scratch_dir)?;
        let pid = std::process::id();
        let seq = NEXT_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("tinyeditor-net-{pid}-{seq}.req"));
        write_private_temp(&path, bytes)?;
        Some(TempReqGuard(path))
    } else {
        None
    };

    exec_curl_process(hop, tmp_guard.as_ref().map(|g| g.0.as_path()), cancel)
}

fn prepare_scratch_dir(custom: Option<&Path>) -> Result<PathBuf> {
    let dir = if let Some(d) = custom {
        d.to_path_buf()
    } else {
        let user = std::env::var("USER").unwrap_or_else(|_| "u".to_owned());
        std::env::temp_dir().join(format!("tinyeditor-net-{user}"))
    };
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("could not create net scratch dir {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

fn escape_curl_config_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 2);
    out.push('"');
    for ch in val.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\0' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn exec_curl_process(
    hop: &HopSpec<'_>,
    tmp_body: Option<&Path>,
    cancel: Option<&AtomicBool>,
) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    use std::fmt::Write as _;
    let mut cfg = String::new();
    let _ = writeln!(&mut cfg, "url = {}", escape_curl_config_value(hop.url));
    let _ = writeln!(
        &mut cfg,
        "connect-to = {}",
        escape_curl_config_value(hop.connect_to)
    );
    let _ = writeln!(
        &mut cfg,
        "request = {}",
        escape_curl_config_value(hop.method)
    );
    for (k, v) in hop.headers {
        if k.contains(':') || k.contains('\n') || k.contains('\r') {
            bail!("invalid HTTP header name `{k}`");
        }
        let _ = writeln!(
            &mut cfg,
            "header = {}",
            escape_curl_config_value(&format!("{k}: {v}"))
        );
    }
    if let Some(path) = tmp_body {
        let _ = writeln!(
            &mut cfg,
            "data-binary = {}",
            escape_curl_config_value(&format!("@{}", path.display()))
        );
    }

    let mut cmd = Command::new("curl");
    own_group(&mut cmd);
    let mut child = cmd
        .args([
            "--proto",
            "=https,http",
            "--compressed",
            "--silent",
            "--show-error",
            "--include",
            "--max-redirs",
            "0",
            "--connect-timeout",
            "5",
            "--max-time",
            &hop.max_secs.to_string(),
            "--max-filesize",
            &MAX_RESPONSE_BODY_BYTES.to_string(),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start `curl` for `net.fetch`")?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }

    let deadline = Instant::now() + Duration::from_secs(hop.max_secs.saturating_add(2));
    let output = wait_bounded(&mut child, deadline, cancel)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`net.fetch` failed: {}", stderr.trim());
    }
    parse_http_response(&output.stdout)
}

#[cfg(unix)]
fn write_private_temp(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("could not create temp payload {}", path.display()))?;
    f.write_all(bytes)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private_temp(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes)
        .with_context(|| format!("could not create temp payload {}", path.display()))
}

fn own_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0200);
    }
}

fn kill_group(pid: u32) {
    if pid <= 1 {
        return;
    }
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let _ = Command::new(root.join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn wait_bounded(
    child: &mut Child,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<Output> {
    let pid = child.id();
    let mut stdout_pipe = child.stdout.take().context("missing curl stdout")?;
    let mut stderr_pipe = child.stderr.take().context("missing curl stderr")?;

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout_pipe)
            .take((MAX_RESPONSE_BODY_BYTES + 65_536) as u64)
            .read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr_pipe).take(16_384).read_to_end(&mut buf);
        buf
    });

    let status = loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            kill_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            bail!("`net.fetch` cancelled");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            kill_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            bail!("`net.fetch` timed out");
        }
        std::thread::sleep(Duration::from_millis(15));
    };

    let stdout = out_handle
        .join()
        .map_err(|_| anyhow!("stdout reader panicked"))?;
    let stderr = err_handle
        .join()
        .map_err(|_| anyhow!("stderr reader panicked"))?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}
