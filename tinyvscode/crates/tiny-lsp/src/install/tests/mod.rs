//! Installs against fake package managers and a local release server.

mod release;

use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

use release::entry_with_release;

use super::*;
use crate::catalog::Catalog;
use crate::detect::How;
use crate::process::{POLL, join_paths};
use crate::test_dir::TestDir;

fn no_wake() -> Wake {
    Box::new(|| {})
}

/// The bound a test waits for an install that should end promptly.
const WAIT: Duration = Duration::from_secs(30);

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The fake tools first, then this machine's `PATH` (for `sh`, `curl`, `tar`, …).
fn installer(fake_bin: &Path) -> Installer {
    let system = std::env::var_os("PATH").unwrap_or_default();
    let path =
        join_paths(std::iter::once(fake_bin.to_path_buf()).chain(std::env::split_paths(&system)));
    Installer::new(path)
}

fn entry(recipes: &str) -> ServerEntry {
    let catalog = Catalog::parse(&format!(
        "[[language]]\nname = \"x\"\nextensions = [\"x\"]\n[[server]]\nname = \"xls\"\nlanguages = [\"x\"]\ncommand = \"xls --stdio\"\nruntime = \"none\"\n{recipes}"
    ))
    .unwrap();
    catalog.servers[0].clone()
}

/// Every event up to `Done`, and the result.
fn finish(handle: &Handle) -> (Vec<Event>, Result<InstalledCommand, Failure>) {
    let mut events = Vec::new();
    loop {
        match handle
            .events()
            .recv_timeout(WAIT)
            .expect("the install ended in time")
        {
            Event::Done(result) => return (events, result),
            event => events.push(event),
        }
    }
}

fn lines(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Line(line) => Some(line.as_str()),
            _ => None,
        })
        .collect()
}

const FAKE_NPM: &str = r#"while [ $# -gt 0 ]; do case "$1" in --prefix) prefix="$2"; shift;; esac; shift; done
printf 'resolving\033[1m bold\033[0m\n'
echo "added 1 package" >&2
mkdir -p "$prefix/node_modules/.bin"
printf '#!/bin/sh\n' > "$prefix/node_modules/.bin/xls"
chmod +x "$prefix/node_modules/.bin/xls""#;

#[test]
fn a_package_manager_install_streams_lines_and_returns_the_command() {
    let dir = TestDir::new("npm");
    let fake = dir.path().join("fake");
    script(&fake.join("npm"), FAKE_NPM);
    let entry = entry("[[server.install]]\nkind = \"npm\"\npackage = \"xls\"\n");
    let home = entry.home_in(&dir.path().join("servers"));
    let handle = installer(&fake).spawn(&entry, &entry.install[0], &home, no_wake());
    let (events, result) = finish(&handle);
    let installed = result.unwrap();
    assert_eq!(installed.program, home.join("node_modules/.bin/xls"));
    assert_eq!(
        installed.command_line(),
        format!("{} --stdio", home.join("node_modules/.bin/xls").display())
    );
    let mut seen = lines(&events);
    seen.sort_unstable();
    assert_eq!(seen, ["added 1 package", "resolving bold"]);
    assert!(
        matches!(events[0], Event::Progress { total: None, .. }),
        "indeterminate first"
    );
}

#[test]
fn cancel_kills_the_installer_and_its_children() {
    let dir = TestDir::new("cancel");
    let fake = dir.path().join("fake");
    let pid_file = dir.path().join("sleep.pid");
    // The PID is written whole (to a side file, then renamed) before "started" is
    // printed, so the file is complete once that line arrives.
    script(
        &fake.join("npm"),
        &format!(
            "sleep 60 &\necho $! > '{pid}.part'\nmv '{pid}.part' '{pid}'\necho started\nwait",
            pid = pid_file.display()
        ),
    );
    let entry = entry("[[server.install]]\nkind = \"npm\"\npackage = \"xls\"\n");
    let home = entry.home_in(&dir.path().join("servers"));
    let handle = installer(&fake).spawn(&entry, &entry.install[0], &home, no_wake());
    // Wait for the child to be running.
    loop {
        match handle.events().recv_timeout(WAIT).unwrap() {
            Event::Line(line) if line == "started" => break,
            Event::Done(result) => panic!("ended early: {result:?}"),
            _ => {}
        }
    }
    let sleeper: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let started = Instant::now();
    handle.cancel();
    let (_, result) = finish(&handle);
    let failure = result.unwrap_err();
    assert!(failure.cancelled, "{failure}");
    assert!(started.elapsed() < WAIT);
    // The grandchild is gone too (it may linger as a zombie of init for a moment).
    let deadline = Instant::now() + WAIT;
    while crate::process::alive(sleeper) && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
    assert!(
        !crate::process::alive(sleeper),
        "the installer's child survived the cancel"
    );
    assert!(!home.join(PARTIAL).exists());
}

#[test]
fn the_wake_callback_fires_once_per_event() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = TestDir::new("wake");
    let fake = dir.path().join("fake");
    script(&fake.join("npm"), FAKE_NPM);
    let entry = entry("[[server.install]]\nkind = \"npm\"\npackage = \"xls\"\n");
    let woken = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&woken);
    let wake: Wake = Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let handle = installer(&fake).spawn(&entry, &entry.install[0], &dir.path().join("home"), wake);
    let (events, result) = finish(&handle);
    assert!(result.is_ok());
    let sent = events.len() + 1; // and Done
    // The wake for Done follows its send on the install's thread.
    let deadline = Instant::now() + WAIT;
    while woken.load(Ordering::SeqCst) < sent && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
    assert_eq!(woken.load(Ordering::SeqCst), sent, "one wake per event");
    assert!(sent >= 3, "progress, two lines and Done: {events:?}");
}

#[test]
fn a_failed_install_reports_its_last_lines() {
    let dir = TestDir::new("fail");
    let fake = dir.path().join("fake");
    let count = TAIL_LINES * 2;
    script(
        &fake.join("npm"),
        &format!("i=1; while [ $i -le {count} ]; do echo \"line $i\"; i=$((i+1)); done; exit 3"),
    );
    let entry = entry("[[server.install]]\nkind = \"npm\"\npackage = \"xls\"\n");
    let handle = installer(&fake).spawn(
        &entry,
        &entry.install[0],
        &dir.path().join("home"),
        no_wake(),
    );
    let (_, result) = finish(&handle);
    let failure = result.unwrap_err();
    assert!(!failure.cancelled);
    assert!(
        failure.message.contains("npm") && failure.message.contains('3'),
        "{}",
        failure.message
    );
    assert_eq!(failure.last_lines.len(), TAIL_LINES);
    assert_eq!(failure.last_lines.last().unwrap(), &format!("line {count}"));
    assert_eq!(
        failure.last_lines[0],
        format!("line {}", count - TAIL_LINES + 1)
    );
}

#[test]
fn a_missing_tool_or_an_unpinned_release_is_refused_before_running() {
    let dir = TestDir::new("refuse");
    let empty = Installer::new(join_paths([dir.path().join("nothing")]));
    let entry = entry("[[server.install]]\nkind = \"uv\"\npackage = \"xls\"\n");
    let (_, result) =
        finish(&empty.spawn(&entry, &entry.install[0], &dir.path().join("a"), no_wake()));
    assert_eq!(result.unwrap_err().message, "`uv` is not installed");

    let entry = entry_with_release("tool.bin", "raw", "xls", "", 0);
    let mut installer = installer(&dir.path().join("fake"));
    installer.download_base = format!("file://{}", dir.path().display());
    let (events, result) =
        finish(&installer.spawn(&entry, &entry.install[0], &dir.path().join("b"), no_wake()));
    assert!(result.unwrap_err().message.contains("not pinned"));
    assert!(events.is_empty(), "nothing ran");
}
