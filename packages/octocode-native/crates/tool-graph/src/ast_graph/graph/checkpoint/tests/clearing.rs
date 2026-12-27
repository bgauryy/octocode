//! A cache clear beside running builds: it removes every job no build holds,
//! and no build fails for it, wherever in the build it lands.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Clears the checkpoints at the given check of the build, once.
struct ClearAt {
    base: PathBuf,
    at: usize,
    checks: AtomicUsize,
}

impl ClearAt {
    fn new(base: &Path, at: usize) -> Self {
        Self {
            base: base.to_path_buf(),
            at,
            checks: AtomicUsize::new(0),
        }
    }

    fn reached(&self) -> bool {
        self.checks.load(Ordering::SeqCst) > self.at
    }
}

impl CancellationCheck for ClearAt {
    fn check(&self) -> Result<(), String> {
        if self.checks.fetch_add(1, Ordering::SeqCst) == self.at {
            clear_jobs(&self.base).map_err(|error| format!("clear failed: {error}"))?;
        }
        Ok(())
    }
}

fn generation(built: &BuiltGraph) -> &str {
    built.construction.checkpoint_generation.as_deref().unwrap()
}

/// The jobs folder's entries, by name.
fn left_in(base: &Path) -> Vec<String> {
    std::fs::read_dir(state::jobs_dir(base))
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// With no retention budget every file's facts live only on disk until
/// linking, so a clear that took them would leave the build nothing to link.
#[test]
fn a_clear_at_any_check_of_a_build_leaves_it_equal_to_a_clean_one() {
    let (_dir, mut scan) = fixture();
    scan.limits.retained_bytes = 0;
    let base = scan.checkpoint.clone().unwrap();
    let job_dir = job_path(&base, &scan.root);
    let mut at = 0;
    loop {
        clear_jobs(&base).unwrap();
        let cancel = ClearAt::new(&base, at);
        let built = build(&scan, &cancel)
            .unwrap_or_else(|error| panic!("cleared at check {at}: {error:?}"));
        settle(&job_dir, generation(&built)).unwrap();
        if !cancel.reached() {
            break;
        }
        equivalent(built, build(&scan, &NeverCancel).unwrap());
        at += 1;
    }
    assert!(at > 0, "the clear ran inside a build");
}

#[test]
fn a_job_cleared_after_its_build_published_has_nothing_to_settle() {
    let (_dir, scan) = fixture();
    let base = scan.checkpoint.clone().unwrap();
    let job_dir = job_path(&base, &scan.root);
    let built = build(&scan, &NeverCancel).unwrap();
    let cleared = clear_jobs(&base).unwrap();
    assert_eq!(cleared.removed, std::slice::from_ref(&job_dir));
    assert!(cleared.in_use.is_empty());
    settle(&job_dir, generation(&built)).unwrap();
    assert!(!job_dir.exists());
    // The whole folder may go too, by another hand than this clear.
    std::fs::remove_dir_all(&base).unwrap();
    settle(&job_dir, generation(&built)).unwrap();
    assert!(!base.exists(), "settling nothing creates nothing");
}

/// Only a job that is gone settles as nothing: a lock file that cannot be
/// opened is a write failure the build reports.
#[test]
fn a_job_whose_lock_cannot_be_opened_still_fails_to_settle() {
    let (_dir, scan) = fixture();
    let job_dir = job_path(scan.checkpoint.as_ref().unwrap(), &scan.root);
    let built = build(&scan, &NeverCancel).unwrap();
    let lock_path = lock::job_lock_path(&job_dir);
    let _ = std::fs::remove_file(&lock_path);
    std::fs::create_dir(&lock_path).unwrap();
    let error = settle(&job_dir, generation(&built)).unwrap_err();
    assert_eq!(error.code, ErrorCode::FileAccessFailed);
    assert!(
        error
            .hints
            .iter()
            .any(|hint| hint == octocode_runtime_base::response::rows::WRITE_ACCESS_HINT),
        "{error:?}"
    );
}

#[test]
fn a_held_job_is_reported_in_use_and_goes_once_its_holder_ends() {
    let (_dir, scan) = fixture();
    let base = scan.checkpoint.clone().unwrap();
    let job_dir = job_path(&base, &scan.root);
    build(&scan, &NeverCancel).unwrap();
    let free = job_path(&base, Path::new("/another/root"));
    std::fs::create_dir(&free).unwrap();
    let facts = std::fs::read_dir(&job_dir).unwrap().count();
    let held = lock::try_job(&lock::job_lock_path(&job_dir))
        .unwrap()
        .expect("unheld");

    let cleared = clear_jobs(&base).unwrap();
    assert_eq!(cleared.in_use, std::slice::from_ref(&job_dir));
    assert_eq!(cleared.removed, std::slice::from_ref(&free));
    assert!(!free.exists());
    assert_eq!(std::fs::read_dir(&job_dir).unwrap().count(), facts);
    assert!(held.still_at(&lock::job_lock_path(&job_dir)));

    // A build that ended, or crashed, holds no lock: its unfinished job goes.
    drop(held);
    let cleared = clear_jobs(&base).unwrap();
    assert_eq!(cleared.removed, [job_dir]);
    assert!(cleared.in_use.is_empty());
    #[cfg(unix)]
    assert_eq!(left_in(&base), Vec::<String>::new());
    assert!(clear_jobs(&base).unwrap().removed.is_empty());
}

/// What an interrupted clear moved aside, and anything else that is no job,
/// goes with the next clear; a link goes, never what it names.
#[test]
fn a_clear_removes_what_an_interrupted_one_left() {
    let (dir, scan) = fixture();
    let base = scan.checkpoint.clone().unwrap();
    build(&scan, &NeverCancel).unwrap();
    let jobs = state::jobs_dir(&base);
    let aside = octocode_io::atomic::unique_sibling(&jobs, "trash").unwrap();
    std::fs::rename(job_path(&base, &scan.root), &aside).unwrap();
    std::fs::write(jobs.join("stray.txt"), b"").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&scan.root, jobs.join("link")).unwrap();
    let cleared = clear_jobs(&base).unwrap();
    assert!(cleared.removed.contains(&aside));
    assert_eq!(
        std::fs::read_dir(&base)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>(),
        [jobs]
    );
    #[cfg(unix)]
    assert_eq!(left_in(&base), Vec::<String>::new());
    assert!(dir.0.join("f00.ts").is_file());
}

/// A build waiting for a job opened its lock file before the clear removed
/// it: its lock must be on the file the path names, or it excludes nobody.
#[cfg(unix)]
#[test]
fn a_lock_opened_before_its_file_was_removed_is_taken_on_the_new_file() {
    let (_dir, scan) = fixture();
    let base = scan.checkpoint.clone().unwrap();
    std::fs::create_dir_all(state::jobs_dir(&base)).unwrap();
    let path = lock::job_lock_path(&job_path(&base, &scan.root));

    let opened = octocode_io::lock::open_lock_file(&path).unwrap();
    let clearing = lock::try_job(&path).unwrap().expect("unheld");
    assert!(clearing.remove_held(&path));
    let held = lock::try_opened(&path, opened)
        .unwrap()
        .expect("no build holds the job");
    assert!(held.still_at(&path));
    assert!(
        lock::try_job(&path).unwrap().is_none(),
        "it excludes others"
    );

    // The same for a build that waits: it polls the old file, then the new.
    struct Polled(std::sync::mpsc::SyncSender<()>);
    impl CancellationCheck for Polled {
        fn check(&self) -> Result<(), String> {
            let _ = self.0.try_send(());
            Ok(())
        }
    }
    let (polled, polls) = std::sync::mpsc::sync_channel(0);
    std::thread::scope(|threads| {
        let waiter = threads.spawn(|| lock::job(&path, &Polled(polled)).ok());
        polls.recv().unwrap();
        assert!(held.remove_held(&path));
        let waited = waiter.join().unwrap().expect("the lock was released");
        assert!(waited.still_at(&path));
        assert!(lock::try_job(&path).unwrap().is_none());
    });
}
