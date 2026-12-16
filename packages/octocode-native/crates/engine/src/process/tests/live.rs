//! Real process trees: CPU clocks, the tree walk and teardown.

use super::super::metrics::memory_bytes;
use super::*;
use crate::process::identity::ProcessTable;
use std::time::{Duration, Instant};

fn python_available() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn wait_for_pid_file(path: &std::path::Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(pid) = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "pid file never written");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn process_gone(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // SAFETY: signal 0 only checks existence.
        let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
        if !alive || memory_bytes(pid).is_none() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn spawn_shell(script: &str) -> std::process::Child {
    use std::os::unix::process::CommandExt;
    std::process::Command::new("sh")
        .args(["-c", script])
        .process_group(0)
        .spawn()
        .expect("spawn sh")
}

/// The OS read behind the clock: this thread's own work shows in this
/// process's tree. How a tree's processes add up is `cpu_clock`'s, on samples.
#[test]
fn tree_cpu_clock_reads_this_process_work() {
    let clock = TreeCpuClock::new(std::process::id());
    let before = clock.read().expect("this process is readable");
    let started = octocode_test_support::cpu::thread_cpu_time();
    let mut spin = 0u64;
    while octocode_test_support::cpu::thread_cpu_time() - started < Duration::from_millis(30) {
        spin = std::hint::black_box(spin.wrapping_add(1));
    }
    let after = clock.read().expect("still readable");
    assert!(after > before, "{after:?} after {before:?}");
}

/// A child of the root is read with it: an idle one adds its own time, which
/// `cpu_clock`'s samples prove is counted.
#[test]
fn tree_cpu_clock_reads_a_child_of_its_root() {
    let mut child = spawn_shell("sleep 30");
    let clock = TreeCpuClock::new(std::process::id());
    let read = clock.read();
    let walked = descendants(std::process::id())
        .iter()
        .any(|process| process.pid == child.id());
    kill_tree(child.id());
    let _ = child.wait();
    assert!(read.is_some(), "the root and its child are readable");
    assert!(walked, "the clock's walk reaches the child");
}

#[test]
fn tree_cpu_clock_is_none_for_a_gone_process() {
    let mut child = spawn_shell("exit 0");
    let pid = child.id();
    let _ = child.wait();
    assert!(TreeCpuClock::new(pid).read().is_none());
}

#[test]
fn tree_walk_and_kill_reach_a_setsid_grandchild() {
    if !python_available() {
        return;
    }
    let dir = tempfile::tempdir().expect("dir");
    let pid_file = dir.path().join("grandchild.pid");
    let script = "import os,sys,time\nif os.fork()==0:\n    os.setsid()\n    open(sys.argv[1],'w').write(str(os.getpid()))\n    time.sleep(60)\nelse:\n    time.sleep(60)\n";
    let mut child = {
        use std::os::unix::process::CommandExt;
        std::process::Command::new("python3")
            .args(["-c", script])
            .arg(&pid_file)
            .process_group(0)
            .spawn()
            .expect("spawn python")
    };
    let grandchild = wait_for_pid_file(&pid_file);
    let found = descendants(child.id());
    let seen = found
        .iter()
        .find(|process| process.pid == grandchild)
        .expect("the setsid grandchild is a descendant");
    assert_eq!(
        identity::LiveTable.start(grandchild),
        Some(seen.start),
        "the walk reads the same start time a signal is checked against"
    );
    assert!(tree_memory_bytes(child.id()).is_some_and(|bytes| bytes > 0));
    kill_tree(child.id());
    let _ = child.wait();
    assert!(
        process_gone(grandchild),
        "the setsid grandchild must die with the tree"
    );
}

#[test]
fn parent_pid_of_this_process_is_a_positive_pid() {
    let parent = parent_pid(std::process::id());
    assert!(parent.is_some_and(|pid| pid > 0), "{parent:?}");
}

#[test]
fn contain_spawns_isolated_process_group_signals_and_reaps_cleanly() {
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", "sleep 60"]);
    crate::process::contain(&mut cmd);
    let mut child = cmd.spawn().expect("spawn contained child");
    let child_pid = child.id();
    let raw_pid = libc::pid_t::try_from(child_pid).expect("pid fits pid_t");
    // SAFETY: `getpgid` reads the process group ID of `raw_pid` without side effects.
    let pgid = unsafe { libc::getpgid(raw_pid) };
    assert_eq!(
        pgid, raw_pid,
        "contain() must place the child in its own process group"
    );
    assert!(
        descendants(std::process::id())
            .iter()
            .any(|process| process.pid == child_pid),
        "contained child must be visible in parent's descendants"
    );
    kill_tree(child_pid);
    let status = child.wait().expect("reap contained child");
    assert!(!status.success(), "killed child should not exit 0");
    assert!(process_gone(child_pid), "contained child must be gone");
}

#[test]
fn contain_long_lived_isolates_process_group_and_survives_spawning_thread_exit() {
    let mut child = std::thread::spawn(|| {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", "sleep 60"]);
        crate::process::contain_long_lived(&mut cmd);
        cmd.spawn().expect("spawn long-lived contained child")
    })
    .join()
    .expect("spawning thread joins");

    // Give the kernel time to deliver any thread-bound death signal if one had
    // been armed on the exiting spawning thread.
    std::thread::sleep(Duration::from_millis(100));

    let child_pid = child.id();
    let raw_pid = libc::pid_t::try_from(child_pid).expect("pid fits pid_t");
    // SAFETY: `getpgid` reads the process group ID of `raw_pid` without side effects.
    let pgid = unsafe { libc::getpgid(raw_pid) };
    assert_eq!(
        pgid, raw_pid,
        "contain_long_lived() must place the child in its own process group"
    );
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "long-lived child must remain alive after its spawning OS thread exits"
    );

    kill_tree(child_pid);
    let status = child.wait().expect("reap long-lived child");
    assert!(!status.success(), "killed child should not exit 0");
    assert!(process_gone(child_pid), "long-lived child must be gone");
}

#[cfg(target_os = "linux")]
#[test]
fn contained_child_terminates_when_middle_parent_receives_sigkill() {
    const HELPER_ENV: &str = "OCTOCODE_TEST_CONTAIN_PDEATHSIG_PID_FILE";
    if let Some(pid_file) = std::env::var_os(HELPER_ENV) {
        let pid_file = std::path::PathBuf::from(pid_file);
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", "sleep 60"]);
        crate::process::contain(&mut cmd);
        let _grandchild = cmd.spawn().expect("spawn contained grandchild");
        let tmp_file = pid_file.with_extension("tmp");
        std::fs::write(&tmp_file, _grandchild.id().to_string()).expect("write tmp pid");
        std::fs::rename(&tmp_file, &pid_file).expect("publish pid file");
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let exe = std::env::current_exe().expect("current test executable");
    let mut middle = std::process::Command::new(exe)
        .args([
            "contained_child_terminates_when_middle_parent_receives_sigkill",
            "--nocapture",
        ])
        .env(HELPER_ENV, &pid_file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn middle parent");

    let grandchild_pid = wait_for_pid_file(&pid_file);
    middle.kill().expect("abrupt SIGKILL to middle parent");
    let middle_status = middle.wait().expect("reap middle parent");
    assert!(!middle_status.success());

    let gone = process_gone(grandchild_pid);
    if !gone {
        kill_tree(grandchild_pid);
    }
    assert!(
        gone,
        "PR_SET_PDEATHSIG must terminate contained grandchild on abrupt parent SIGKILL"
    );
}
