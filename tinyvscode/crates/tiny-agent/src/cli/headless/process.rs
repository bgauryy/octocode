use super::reader;
use super::{Event, Request};
use anyhow::{Context, Result};
use std::{
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

pub struct Run {
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}
impl Run {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(request: Request, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Run> {
    let (tx, events) = mpsc::sync_channel(64);
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&cancel);
    std::thread::Builder::new()
        .name("headless-cli".into())
        .spawn(move || {
            let result = execute(request, &tx, &stop, &wake);
            if let Err(error) = result {
                let _ = tx.send(Event::Error(format!("{error:#}")));
            }
            wake();
        })?;
    Ok(Run { events, cancel })
}
struct ManagedChild(std::process::Child);
impl Drop for ManagedChild {
    fn drop(&mut self) {
        crate::proc_group::kill_group(self.0.id());
        let _ = self.0.wait();
    }
}

fn execute(
    request: Request,
    tx: &mpsc::SyncSender<Event>,
    cancel: &AtomicBool,
    wake: &Arc<dyn Fn() + Send + Sync>,
) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        let _ = tx.send(Event::Finished {
            success: false,
            cancelled: true,
        });
        return Ok(());
    }
    let mut command = Command::new(&request.program);
    command.args(request.provider.subcommand());
    let _config = super::config::configure(&request, &mut command)?;
    let names: Vec<String> = request
        .servers
        .iter()
        .map(|server| server.name.clone())
        .chain(
            crate::acp::editor_servers(&request.launcher, request.socket.as_deref())
                .into_iter()
                .map(|server| server.name),
        )
        .collect();
    command
        .current_dir(&request.root)
        .args(request.provider.access_args(request.access, &names))
        .args(&request.extra_args)
        .args(
            request
                .provider
                .args(&request.prompt, request.session.as_deref()),
        )
        .envs(request.env)
        .stdin(if request.provider.prompt_on_stdin() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::proc_group::own_group(&mut command);
    let mut child = ManagedChild(command.spawn().context("Could not start CLI")?);
    if let Some(mut stdin) = child.0.stdin.take() {
        // The whole prompt, then end of input: the CLI reads to the end before it starts.
        use std::io::Write as _;
        stdin
            .write_all(request.prompt.as_bytes())
            .context("Could not send the prompt to the CLI")?;
    }
    let stdout = child.0.stdout.take().context("CLI stdout unavailable")?;
    let stderr = child.0.stderr.take().context("CLI stderr unavailable")?;
    // Set when the CLI stopped to ask something it cannot be answered here: the turn ends.
    let abandon = Arc::new(AtomicBool::new(false));
    let executable = request.provider.executable();
    let spawn = |reader: Box<dyn std::io::Read + Send>, structured| {
        let shared = (tx.clone(), Arc::clone(wake), Arc::clone(&abandon));
        reader::spawn(reader, structured, shared, executable)
    };
    let out = spawn(Box::new(stdout), true);
    let err = spawn(Box::new(stderr), false);
    let status = loop {
        if cancel.load(Ordering::Acquire) || abandon.load(Ordering::Acquire) {
            crate::proc_group::kill_group(child.0.id());
        }
        if let Some(status) = child.0.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    crate::proc_group::kill_group(child.0.id());
    let _ = out.join();
    let reason = err.join().unwrap_or_default();
    let cancelled = cancel.load(Ordering::Acquire);
    if !status.success() && !cancelled && !reason.is_empty() {
        // An error the stream already named stays first; this one fills an empty reason.
        let _ = tx.send(Event::Error(reason));
    }
    let _ = tx.send(Event::Finished {
        success: status.success(),
        cancelled: cancel.load(Ordering::Acquire),
    });
    wake();
    Ok(())
}
