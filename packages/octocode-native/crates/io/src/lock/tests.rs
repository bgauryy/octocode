use super::*;
use std::time::{Duration, Instant};

const UNBOUNDED: Duration = Duration::from_secs(600);

fn take(gate: &Turnstile, poll: Duration, wait: Duration) -> Result<Turn<'_>, ()> {
    let deadline = Instant::now() + wait;
    gate.take(deadline, poll, || {
        if Instant::now() >= deadline {
            Err(())
        } else {
            Ok(())
        }
    })
}

/// With a poll far longer than the test, only the release can wake it.
#[test]
fn a_release_wakes_the_waiter_without_waiting_for_the_poll() {
    let gate = Turnstile::new();
    let held = take(&gate, UNBOUNDED, UNBOUNDED).expect("free");
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| take(&gate, UNBOUNDED, UNBOUNDED).is_ok());
        std::thread::sleep(Duration::from_millis(50));
        drop(held);
        assert!(waiter.join().expect("woken"));
    });
}

#[test]
fn a_turn_held_past_the_deadline_cuts_the_wait() {
    let gate = Turnstile::new();
    let _held = take(&gate, UNBOUNDED, UNBOUNDED).expect("free");
    let started = Instant::now();
    assert!(take(&gate, UNBOUNDED, Duration::from_millis(30)).is_err());
    assert!(started.elapsed() < Duration::from_secs(60));
}

/// A turn's check is seen within the poll, for what no release signals.
#[test]
fn a_check_ends_the_wait_within_the_poll() {
    let gate = Turnstile::new();
    let _held = take(&gate, UNBOUNDED, UNBOUNDED).expect("free");
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            gate.take(Instant::now() + UNBOUNDED, Duration::from_millis(5), || {
                if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                    Err("cancelled")
                } else {
                    Ok(())
                }
            })
            .map(|_| ())
        });
        std::thread::sleep(Duration::from_millis(30));
        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(waiter.join().expect("ended"), Err("cancelled"));
    });
}

/// A panicking holder frees its turn.
#[test]
fn a_holder_that_panics_frees_the_turn() {
    let gate = Turnstile::new();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _held = take(&gate, UNBOUNDED, UNBOUNDED).expect("free");
        panic!("holder");
    }));
    assert!(unwound.is_err());
    assert!(take(&gate, UNBOUNDED, Duration::from_millis(100)).is_ok());
}

fn open(path: &std::path::Path) -> std::fs::File {
    open_lock_file(path).unwrap()
}

#[cfg(unix)]
#[test]
fn a_lock_file_is_owner_only_and_keeps_its_contents() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    std::fs::write(&path, b"held").unwrap();
    open_lock_file(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"held");
    let created = dir.path().join("b.lock");
    open_lock_file(&created).unwrap();
    let mode = std::fs::metadata(&created).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_uncontended_lock_is_taken_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    let started = Instant::now();
    let held = lock_within(
        open(&path),
        Duration::from_secs(5),
        Duration::from_millis(10),
    )
    .expect("an uncontended lock");
    assert!(started.elapsed() < Duration::from_secs(1));
    // The guard holds the lock: another holder is turned away.
    assert!(matches!(
        lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)),
        Err(LockError::Busy)
    ));
    drop(held);
}

#[test]
fn a_held_lock_is_waited_for_until_its_holder_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    let held = lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
    });
    let started = Instant::now();
    let taken = lock_within(
        open(&path),
        Duration::from_secs(5),
        Duration::from_millis(10),
    )
    .expect("taken once the holder lets go");
    release.join().unwrap();
    // It waited for the holder rather than failing or skipping the lock.
    assert!(started.elapsed() >= Duration::from_millis(100));
    assert!(matches!(
        lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)),
        Err(LockError::Busy)
    ));
    drop(taken);
}

#[test]
fn a_lock_held_past_the_wait_is_busy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    let _held = lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)).unwrap();
    let result = lock_within(
        open(&path),
        Duration::from_millis(60),
        Duration::from_millis(10),
    );
    assert!(matches!(result, Err(LockError::Busy)));
}

#[test]
fn try_lock_hands_the_file_back_when_busy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    let TryLock::Locked(held) = try_lock(open(&path)).unwrap() else {
        panic!("an uncontended try_lock takes the lock");
    };
    let TryLock::Busy(file) = try_lock(open(&path)).unwrap() else {
        panic!("a held lock is busy");
    };
    drop(held);
    assert!(matches!(try_lock(file).unwrap(), TryLock::Locked(_)));
}

#[test]
fn dropping_the_guard_releases_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.lock");
    drop(lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)).unwrap());
    let again = lock_within(open(&path), Duration::ZERO, Duration::from_millis(10))
        .expect("released by the drop");
    assert!(matches!(
        lock_within(open(&path), Duration::ZERO, Duration::from_millis(10)),
        Err(LockError::Busy)
    ));
    drop(again);
}

#[cfg(unix)]
#[test]
fn symlink_lock_paths_are_refused_on_open_and_remove_unheld() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.txt");
    std::fs::write(&target, b"keep").unwrap();
    let link = dir.path().join("linked.lock");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    assert!(open_lock_file(&link).is_err());
    assert!(matches!(
        lock_path_within(&link, Duration::ZERO, Duration::from_millis(5)),
        Err(LockError::Io(_))
    ));
    assert!(!remove_unheld(&link, || true));
    assert!(link.symlink_metadata().is_ok());
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn remove_unheld_removes_idle_regular_lock_and_respects_held_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("entry.lock");
    let held = lock_path_within(&path, Duration::from_secs(1), Duration::from_millis(5)).unwrap();
    assert!(!remove_unheld(&path, || true));
    assert!(path.exists());
    drop(held);
    assert!(!remove_unheld(&path, || false));
    assert!(path.exists());
    assert!(remove_unheld(&path, || true));
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn lock_path_within_respects_its_deadline_under_continuous_path_churn() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("churn.lock");
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let path_ref = &path;
        let stop_ref = &stop;
        let churner = scope.spawn(move || {
            while !stop_ref.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(path_ref);
            }
        });
        let started = Instant::now();
        for _ in 0..8 {
            let outcome =
                lock_path_within(&path, Duration::from_millis(20), Duration::from_millis(5));
            assert!(matches!(outcome, Ok(_) | Err(LockError::Busy)));
        }
        stop.store(true, Ordering::Relaxed);
        churner.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
    });
}
