//! Bundled JS/TS adapter, extracted off-thread and served on an owned loopback endpoint.
use super::{Session, read_events, transport};
use anyhow::{Context, Result, ensure};
use std::io::{BufRead, BufReader, Cursor};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const COMMON: &[u8] = include_bytes!("../../assets/js-debug-1.140.1-common.zip");
#[cfg(all(windows, target_arch = "x86_64"))]
const NATIVE: &[u8] = include_bytes!("../../assets/js-debug-1.140.1-win32-x64.zip");
#[cfg(all(windows, target_arch = "aarch64"))]
const NATIVE: &[u8] = include_bytes!("../../assets/js-debug-1.140.1-win32-arm64.zip");
struct Adapter(Child);
impl Drop for Adapter {
    fn drop(&mut self) {
        crate::process::stop(&mut self.0);
    }
}

impl Session {
    pub(super) fn javascript(root: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        let home = std::env::var_os("TINYEDITOR_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join(".tinyeditor")))
            .context("Cannot locate debugger cache home")?;
        let (outbox, queue) = transport::Outbox::new();
        let (stop, stopped) = mpsc::channel();
        let (events, receiver) = mpsc::sync_channel(64);
        let endpoint = Arc::new(Mutex::new(None));
        let published = endpoint.clone();
        let reader_stop = stop.clone();
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                let script = materialize(&home)?;
                let mut command = Command::new("node");
                command
                    .arg(script)
                    .args(["0", "127.0.0.1"])
                    .current_dir(root)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                let mut child = Adapter(
                    crate::process::own_group(&mut command)
                        .spawn()
                        .context("JS/TS debugging requires Node.js on PATH")?,
                );
                if let Some(stderr) = child.0.stderr.take() {
                    let errors = events.clone();
                    let wake = wake.clone();
                    std::thread::spawn(move || {
                        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                            let event = serde_json::json!({"type":"event","event":"output",
                                "body":{"category":"stderr","output":format!("{line}\n")}});
                            if errors.send(Ok(event)).is_err() {
                                break;
                            }
                            wake();
                        }
                    });
                }
                let mut stdout = BufReader::new(child.0.stdout.take().context("adapter stdout")?);
                let mut line = String::new();
                stdout.read_line(&mut line)?;
                let address: SocketAddr = line
                    .trim()
                    .strip_prefix("Debug server listening at ")
                    .context("JavaScript adapter did not publish its endpoint")?
                    .parse()?;
                ensure!(
                    address.ip().is_loopback(),
                    "Adapter endpoint must be loopback"
                );
                *published
                    .lock()
                    .map_err(|_| anyhow::anyhow!("endpoint lock"))? = Some(address);
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut stdout, &mut std::io::sink());
                });
                let socket = TcpStream::connect(address)?;
                socket.set_nodelay(true)?;
                let input = socket.try_clone()?;
                let output = socket.try_clone()?;
                let writer_stop = reader_stop.clone();
                std::thread::spawn(move || {
                    transport::write_loop(input, queue, || {
                        let _ = writer_stop.send(());
                    });
                });
                read_events(output, events.clone(), wake.clone(), reader_stop);
                let _ = stopped.recv();
                let _ = socket.shutdown(Shutdown::Both);
                Ok(())
            };
            if let Err(error) = run() {
                let _ = events.send(Err(format!("{error:#}")));
                wake();
            }
        });
        Ok(Self {
            outbox,
            stop,
            events: receiver,
            sequence: 0,
            endpoint,
        })
    }
}

fn materialize(home: &Path) -> Result<PathBuf> {
    let base = home.join("debuggers/javascript");
    let dest = base.join("1.140.1");
    let script = dest.join("js-debug/src/dapDebugServer.js");
    if dest.join(".complete").is_file() && script.is_file() {
        return Ok(script);
    }
    std::fs::create_dir_all(&base)?;
    let stage = base.join(format!(
        ".partial-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&stage)?;
    let result = (|| -> Result<()> {
        unpack(COMMON, &stage)?;
        std::fs::write(
            stage.join("js-debug/package.json"),
            br#"{"type":"commonjs"}"#,
        )?;
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
        unpack(NATIVE, &stage)?;
        std::fs::write(stage.join(".complete"), b"v1.140.1")?;
        if let Err(error) = std::fs::rename(&stage, &dest) {
            ensure!(
                dest.join(".complete").is_file(),
                "Installing bundled debugger: {error}"
            );
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result?;
    Ok(script)
}
fn unpack(bytes: &[u8], dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let path = entry
            .enclosed_name()
            .context("Unsafe bundled adapter path")?;
        let full = dest.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut entry, &mut std::fs::File::create(full)?)?;
    }
    Ok(())
}
