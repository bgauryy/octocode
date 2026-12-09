//! Isolated execution sandboxes for `python` and `node` codemods:
//! 1. macOS: native kernel Seatbelt (`/usr/bin/sandbox-exec`) denying all network & workspace writes.
//! 2. Linux: `bwrap` (`bubblewrap --unshare-all`) read-only mount + network namespace isolation.
//! 3. Fallback: local rootless/read-only `--network=none` Docker container when configured.

use super::super::ensure_active;
use super::State;
use anyhow::{Context, Result, anyhow, bail, ensure};
#[cfg(not(target_os = "macos"))]
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
#[cfg(not(target_os = "macos"))]
use std::io::Write;
use std::{
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: u64 = 64 * 1024;
const DEADLINE: Duration = Duration::from_secs(30);

pub(super) fn run(
    runtime: &str,
    source: &str,
    input: &Value,
    state: &Mutex<State>,
) -> Result<Value> {
    #[cfg(target_os = "macos")]
    {
        run_macos_seatbelt(runtime, source, input, state)
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(target_os = "linux")]
        if std::env::var_os("TINYEDITOR_CODEMOD_DOCKER").is_none()
            && let Some(bwrap) = find_binary("bwrap")
        {
            return run_linux_bwrap(&bwrap, runtime, source, input, state);
        }
        run_docker(runtime, source, input, state)
    }
}

fn runtime_spec(runtime: &str) -> Result<(&'static str, &'static [&'static str])> {
    match runtime {
        "python" => Ok(("python3", &["-I", "-B"])),
        "node" => Ok(("node", &[])),
        _ => bail!("Unsupported script runtime"),
    }
}

fn find_binary(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for fallback in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        dirs.push(PathBuf::from(fallback));
    }
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".volta/bin"));
        dirs.push(home.join(".local/bin"));
    }
    dirs.into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(target_os = "macos")]
fn seatbelt_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

#[cfg(target_os = "macos")]
fn run_macos_seatbelt(
    runtime: &str,
    source: &str,
    input: &Value,
    state: &Mutex<State>,
) -> Result<Value> {
    let (bin_name, flags) = runtime_spec(runtime)?;
    let interpreter = find_binary(bin_name)
        .with_context(|| format!("Codemod runtime `{bin_name}` was not found in PATH"))?;
    let temp = tempfile::Builder::new().prefix("tiny-codemod-").tempdir()?;
    let scratch = temp.path().canonicalize()?;
    let script = scratch.join("transform.script");
    std::fs::write(&script, source.as_bytes())?;
    let mut stdin_file = tempfile::tempfile_in(&scratch)?;
    serde_json::to_writer(&mut stdin_file, input)?;
    stdin_file.rewind()?;

    let mut profile = format!(
        "(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n(allow file-write* (literal \"/dev/null\") (subpath {}))\n",
        seatbelt_quote(&scratch)
    );
    if let Some(home) = std::env::home_dir().and_then(|h| h.canonicalize().ok()) {
        for secret_dir in [".ssh", ".aws", ".gnupg", ".tinyeditor"] {
            use std::fmt::Write as _;
            let _ = writeln!(
                profile,
                "(deny file-read* (subpath {}))",
                seatbelt_quote(&home.join(secret_dir))
            );
        }
    }

    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    crate::child_env::baseline(&mut cmd);
    crate::proc_group::own_group(&mut cmd);
    cmd.current_dir(&scratch)
        .env("TMPDIR", &scratch)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("NO_PROXY", "*")
        .args(["-p", &profile])
        .arg(&interpreter)
        .args(flags)
        .arg(&script);
    let bytes = command(cmd, stdin_file.into(), state, DEADLINE)?;
    serde_json::from_slice(&bytes).context("Codemod must write one valid JSON value to stdout")
}

#[cfg(target_os = "linux")]
fn run_linux_bwrap(
    bwrap: &Path,
    runtime: &str,
    source: &str,
    input: &Value,
    state: &Mutex<State>,
) -> Result<Value> {
    let (bin_name, flags) = runtime_spec(runtime)?;
    let interpreter = find_binary(bin_name)
        .with_context(|| format!("Codemod runtime `{bin_name}` was not found in PATH"))?;
    let temp = tempfile::Builder::new().prefix("tiny-codemod-").tempdir()?;
    let script = temp.path().join("transform.script");
    std::fs::write(&script, source.as_bytes())?;
    let mut stdin_file = tempfile::tempfile_in(temp.path())?;
    serde_json::to_writer(&mut stdin_file, input)?;
    stdin_file.rewind()?;

    let mut cmd = Command::new(bwrap);
    crate::child_env::baseline(&mut cmd);
    crate::proc_group::own_group(&mut cmd);
    cmd.args([
        "--unshare-all",
        "--die-with-parent",
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind-try",
        "/lib",
        "/lib",
        "--ro-bind-try",
        "/lib64",
        "/lib64",
        "--ro-bind-try",
        "/bin",
        "/bin",
        "--ro-bind-try",
        "/etc/alternatives",
        "/etc/alternatives",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ])
    .arg("--ro-bind")
    .arg(&script)
    .arg("/tmp/transform")
    .arg(&interpreter)
    .args(flags)
    .arg("/tmp/transform");
    let bytes = command(cmd, stdin_file.into(), state, DEADLINE)?;
    serde_json::from_slice(&bytes).context("Codemod must write one valid JSON value to stdout")
}

#[cfg(not(target_os = "macos"))]
fn run_docker(runtime: &str, source: &str, input: &Value, state: &Mutex<State>) -> Result<Value> {
    const BOOT: &str = "set -eu\nIFS= read -r encoded\nprintf '%s' \"$encoded\" | base64 -d > /tmp/transform\nexec \"$@\" /tmp/transform";
    let (program, options) = runtime_spec(runtime)?;
    let image = if runtime == "python" {
        "python:3.13-slim-bookworm"
    } else {
        "node:22-bookworm-slim"
    };
    let mut data = tempfile::tempfile()?;
    writeln!(data, "{}", STANDARD.encode(source))?;
    serde_json::to_writer(&mut data, input)?;
    data.rewind()?;
    let mut cmd = Command::new("docker");
    crate::proc_group::own_group(&mut cmd);
    cmd.args([
        "run",
        "--interactive",
        "--pull=never",
        "--rm",
        "--network=none",
        "--read-only",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,noexec,size=8m,mode=1777",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--user=65534:65534",
        "--pids-limit=32",
        "--memory=128m",
        "--memory-swap=128m",
        "--cpus=1",
        "--ulimit",
        "cpu=10:10",
        "--log-driver=none",
        "--entrypoint",
        "/usr/bin/timeout",
        image,
        "-s",
        "KILL",
        "20",
        "/bin/sh",
        "-c",
        BOOT,
        "codemod",
        program,
    ])
    .args(options);
    let bytes = command(cmd, data.into(), state, DEADLINE).with_context(|| {
        format!(
            "Codemod fallback requires a local sandbox (`sandbox-exec`/`bwrap`) or Docker image {image}"
        )
    })?;
    serde_json::from_slice(&bytes).context("Codemod must return one JSON value")
}

fn command(
    mut cmd: Command,
    stdin: Stdio,
    state: &Mutex<State>,
    deadline: Duration,
) -> Result<Vec<u8>> {
    ensure_active(state)?;
    let mut child = cmd
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not spawn codemod sandbox process")?;
    let pid = child.id();
    let stdout = child.stdout.take().context("Sandbox stdout unavailable")?;
    let stderr = child.stderr.take().context("Sandbox stderr unavailable")?;
    let started = Instant::now();
    std::thread::scope(|threads| {
        let out = threads.spawn(|| capture(stdout));
        let err = threads.spawn(|| capture(stderr));
        let status = loop {
            if let Err(error) = ensure_active(state).and_then(|()| {
                ensure!(started.elapsed() < deadline, "Codemod timed out");
                Ok(())
            }) {
                crate::proc_group::kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let out = out
            .join()
            .map_err(|_| anyhow!("Sandbox output reader stopped"))??;
        let err = err
            .join()
            .map_err(|_| anyhow!("Sandbox error reader stopped"))??;
        ensure!(
            status.success(),
            "Codemod exited with {status}: {}",
            String::from_utf8_lossy(&err).trim()
        );
        Ok(out)
    })
}

fn capture(reader: impl Read) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    reader.take(OUTPUT_LIMIT + 1).read_to_end(&mut result)?;
    ensure!(
        result.len() as u64 <= OUTPUT_LIMIT,
        "Codemod exceeded its 64 KiB output limit"
    );
    Ok(result)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn seatbelted_python_and_node_transform_json_and_block_network_and_workspace_writes() {
        let state = Mutex::new(State::default());
        let workspace_probe = std::env::current_dir()
            .unwrap()
            .join("target/seatbelt-forbidden-write.tmp");
        let probe_str = workspace_probe.to_string_lossy().into_owned();

        if find_binary("python3").is_some() {
            assert_eq!(
                run(
                    "python",
                    "import json, sys; print(json.dumps(json.load(sys.stdin)[::-1]))",
                    &json!(["λ", 42]),
                    &state,
                )
                .unwrap(),
                json!([42, "λ"])
            );
            // Kernel must deny writes outside ephemeral scratch dir.
            let write_denied = run(
                "python",
                &format!("open({probe_str:?}, 'w').write('x')"),
                &json!({}),
                &state,
            );
            assert!(write_denied.is_err(), "expected Seatbelt file-write deny");
            assert!(!workspace_probe.exists());

            // Kernel must deny outbound network sockets.
            let net_denied = run(
                "python",
                "import socket; s = socket.socket(); s.connect(('1.1.1.1', 80))",
                &json!({}),
                &state,
            );
            assert!(net_denied.is_err(), "expected Seatbelt network deny");
        }

        if find_binary("node").is_some() {
            assert_eq!(
                run(
                    "node",
                    "const fs=require('fs'); const d=JSON.parse(fs.readFileSync(0,'utf8')); console.log(JSON.stringify(d.reverse()));",
                    &json!(["λ", 42]),
                    &state,
                )
                .unwrap(),
                json!([42, "λ"])
            );
            let write_denied = run(
                "node",
                &format!("require('fs').writeFileSync({probe_str:?}, 'x'); console.log('null');"),
                &json!({}),
                &state,
            );
            assert!(write_denied.is_err(), "expected Seatbelt file-write deny");
        }
    }
}
