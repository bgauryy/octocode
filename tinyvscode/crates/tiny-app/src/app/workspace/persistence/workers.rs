//! Shutdown owns every submitted worker, including workspaces removed from the warm pool.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread::JoinHandle,
};
type Workers = Mutex<HashMap<PathBuf, Vec<JoinHandle<()>>>>;
static WORKERS: OnceLock<Workers> = OnceLock::new();
fn registry() -> &'static Workers {
    WORKERS.get_or_init(Mutex::default)
}
pub(in crate::app) fn spawn(home: &Path, task: impl FnOnce() + Send + 'static) {
    submit(registry(), home, task);
}
fn submit(workers: &Workers, home: &Path, task: impl FnOnce() + Send + 'static) {
    let mut entries = workers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let handles = entries.entry(home.to_path_buf()).or_default();
    let mut index = 0;
    while index < handles.len() {
        if handles[index].is_finished() {
            if handles.swap_remove(index).join().is_err() {
                report("terminal persistence worker panicked");
            }
        } else {
            index += 1;
        }
    }
    handles.push(std::thread::spawn(task));
}
pub(in crate::app) fn wait(home: &Path) {
    drain(registry(), home);
}
fn drain(workers: &Workers, home: &Path) {
    loop {
        let handles = workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(home);
        let Some(handles) = handles else {
            return;
        };
        for handle in handles {
            if handle.join().is_err() {
                report("terminal persistence worker panicked");
            }
        }
    }
}
#[expect(
    clippy::print_stderr,
    reason = "persistence workers can outlive their workspace UI; shutdown failures must remain visible"
)]
pub(super) fn report(message: impl std::fmt::Display) {
    eprintln!("tinyeditor: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};
    #[test]
    fn submission_returns_while_worker_waits_and_shutdown_joins_removed_workspaces() {
        let workers = Workers::default();
        let home = Path::new("removed-workspace-home");
        let (release, released) = mpsc::channel();
        let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&completed);
        submit(&workers, home, move || {
            released.recv().unwrap();
            flag.store(true, std::sync::atomic::Ordering::Release);
        });
        assert!(!completed.load(std::sync::atomic::Ordering::Acquire));
        release.send(()).unwrap();
        drain(&workers, home);
        assert!(completed.load(std::sync::atomic::Ordering::Acquire));
        assert!(workers.lock().unwrap().is_empty());
    }
}
