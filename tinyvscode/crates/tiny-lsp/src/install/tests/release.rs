//! Release downloads: verified, unpacked, marked, or refused.

use std::process::Command;

use super::*;
use crate::detect::{FindContext, find_server, which};
use crate::install::files::{content_length, sha256_of};
use crate::install::step::strip_ansi;
use crate::process::is_executable;

pub(super) fn entry_with_release(
    name: &str,
    archive: &str,
    bin: &str,
    sha256: &str,
    size: u64,
) -> ServerEntry {
    entry(&format!(
        "[[server.install]]\nkind = \"release\"\nrepo = \"o/r\"\ntag = \"v1.0\"\n[[server.install.asset]]\nplatform = \"any\"\nname = \"{name}\"\narchive = \"{archive}\"\nbin = \"{bin}\"\nsize = {size}\nsha256 = \"{sha256}\"\n"
    ))
}

/// Puts `file` where the release URL under `base` points.
fn publish(base: &Path, file: &Path, name: &str) -> (String, u64) {
    let target = base.join("o/r/releases/download/v1.0").join(name);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::copy(file, &target).unwrap();
    (
        sha256_of(&target).unwrap(),
        std::fs::metadata(&target).unwrap().len(),
    )
}

fn run(program: &str, args: &[&str], cwd: &Path) {
    let status = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .status()
        .unwrap();
    assert!(status.success(), "{program} {args:?}");
}

#[test]
fn a_release_is_downloaded_verified_unpacked_and_marked() {
    let dir = TestDir::new("release");
    let (work, base, servers) = (
        dir.path().join("work"),
        dir.path().join("base"),
        dir.path().join("servers"),
    );
    script(&work.join("tool-1.0/bin/xls"), "echo server");
    std::fs::write(work.join("tool-1.0/README"), "x".repeat(200_000)).unwrap();
    run("tar", &["-czf", "tool.tar.gz", "tool-1.0"], &work);
    let (sha, size) = publish(&base, &work.join("tool.tar.gz"), "tool-1.0.tar.gz");

    let entry = entry_with_release(
        "tool-{version}.tar.gz",
        "tar.gz",
        "tool-{version}/bin/xls",
        &sha,
        size,
    );
    let home = entry.home_in(&servers);
    let mut installer = installer(&dir.path().join("fake"));
    installer.download_base = format!("file://{}", base.display());
    let (events, result) = finish(&installer.spawn(&entry, &entry.install[0], &home, no_wake()));
    let launch = result.unwrap();
    assert_eq!(launch.program, home.join("v1.0/tool-1.0/bin/xls"));
    assert_eq!(launch.args, ["--stdio"]);
    let progress: Vec<(u64, Option<u64>)> = events
        .iter()
        .filter_map(|event| match event {
            Event::Progress { done, total } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(
        progress.last(),
        Some(&(size, Some(size))),
        "a fraction of the curl -sIL size"
    );
    assert!(
        progress
            .iter()
            .all(|(done, total)| *total == Some(size) && *done <= size)
    );

    // The layout: `<home>/<tag>/…` with its marker, no partial files left.
    let marker: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("v1.0").join(MARKER)).unwrap())
            .unwrap();
    assert_eq!(marker["sha256"], sha.as_str());
    assert_eq!(marker["size"], size);
    assert!(!home.join(PARTIAL).exists());
    assert!(is_executable(&launch.program));

    // Detection now finds it in the server home.
    let mut ctx = FindContext::new(servers, OsString::new());
    ctx.platform = installer.platform.clone();
    let found = find_server(&entry, &ctx).unwrap();
    assert_eq!((found.how, found.path), (How::ServerHome, launch.program));
}

#[test]
fn gz_raw_and_zip_releases_unpack_to_their_bin() {
    let dir = TestDir::new("archives");
    let (work, base) = (dir.path().join("work"), dir.path().join("base"));
    script(&work.join("xls"), "echo server");
    run("sh", &["-c", "gzip -c xls > xls.gz"], &work);
    let mut cases = vec![("xls.gz", "gz", "xls"), ("xls", "raw", "bin/xls")];
    if which("zip", &std::env::var_os("PATH").unwrap_or_default()).is_some() {
        std::fs::create_dir_all(work.join("pack/inner")).unwrap();
        std::fs::copy(work.join("xls"), work.join("pack/inner/xls")).unwrap();
        run("sh", &["-c", "cd pack && zip -qr ../xls.zip inner"], &work);
        cases.push(("xls.zip", "zip", "inner/xls"));
    }
    for (file, archive, bin) in cases {
        let (sha, size) = publish(&base, &work.join(file), file);
        let entry = entry_with_release(file, archive, bin, &sha, size);
        let home = dir.path().join(format!("home-{archive}"));
        let mut installer = installer(&dir.path().join("fake"));
        installer.download_base = format!("file://{}", base.display());
        let (_, result) = finish(&installer.spawn(&entry, &entry.install[0], &home, no_wake()));
        let launch = result.unwrap_or_else(|failure| panic!("{archive}: {failure}"));
        assert_eq!(launch.program, home.join("v1.0").join(bin));
        assert_eq!(
            std::fs::read(&launch.program).unwrap(),
            std::fs::read(work.join("xls")).unwrap()
        );
        assert!(is_executable(&launch.program));
    }
}

#[test]
fn a_checksum_mismatch_is_refused_and_deleted() {
    let dir = TestDir::new("mismatch");
    let base = dir.path().join("base");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(dir.path().join("xls"), "not what was pinned").unwrap();
    let (_, size) = publish(&base, &dir.path().join("xls"), "xls");
    let entry = entry_with_release("xls", "raw", "xls", &"0".repeat(64), size);
    let home = dir.path().join("home");
    let mut installer = installer(&dir.path().join("fake"));
    installer.download_base = format!("file://{}", base.display());
    let (_, result) = finish(&installer.spawn(&entry, &entry.install[0], &home, no_wake()));
    let failure = result.unwrap_err();
    assert!(failure.message.contains("does not match"), "{failure}");
    assert!(!home.join(PARTIAL).exists() && !home.join("v1.0").exists());
}

#[test]
fn a_global_install_resolves_the_program_beside_its_tool() {
    let dir = TestDir::new("global");
    let fake = dir.path().join("fake");
    script(
        &fake.join("brew"),
        &format!(
            "echo \"installing $2\"\nprintf '#!/bin/sh\\n' > '{0}/xls'\nchmod +x '{0}/xls'",
            fake.display()
        ),
    );
    let entry = entry("[[server.install]]\nkind = \"brew\"\nformula = \"xls\"\n");
    let (events, result) = finish(&installer(&fake).spawn(
        &entry,
        &entry.install[0],
        &dir.path().join("home"),
        no_wake(),
    ));
    assert_eq!(lines(&events), ["installing xls"]);
    assert_eq!(result.unwrap().program, fake.join("xls"));
}

#[test]
fn ansi_is_stripped_and_content_length_is_the_last() {
    assert_eq!(
        strip_ansi("\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}x"),
        "red x"
    );
    let headers = [
        "HTTP/2 302",
        "content-length: 0",
        "HTTP/2 200",
        "Content-Length: 42",
    ]
    .map(str::to_owned);
    assert_eq!(content_length(&headers), Some(42));
    assert_eq!(content_length(&[]), None);
}

#[test]
fn dropping_a_handle_kills_the_running_installer_group() {
    let dir = TestDir::new("drop-handle");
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
    drop(handle);

    let deadline = Instant::now() + WAIT;
    while crate::process::alive(sleeper) && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
    assert!(
        !crate::process::alive(sleeper),
        "the installer's child survived dropping Handle"
    );
}

#[test]
fn an_archive_with_an_escaping_symlink_is_refused() {
    let dir = TestDir::new("escape-symlink");
    let (work, base, servers) = (
        dir.path().join("work"),
        dir.path().join("base"),
        dir.path().join("servers"),
    );
    let outside = dir.path().join("outside-secret");
    std::fs::write(&outside, "secret").unwrap();
    script(&work.join("pkg/xls"), "echo server");
    std::os::unix::fs::symlink(&outside, work.join("pkg/escape")).unwrap();
    run("tar", &["-czf", "evil.tar.gz", "pkg"], &work);
    let (sha, size) = publish(&base, &work.join("evil.tar.gz"), "evil.tar.gz");

    let entry = entry_with_release("evil.tar.gz", "tar.gz", "pkg/xls", &sha, size);
    let home = entry.home_in(&servers);
    let mut installer = installer(&dir.path().join("fake"));
    installer.download_base = format!("file://{}", base.display());
    let (_, result) = finish(&installer.spawn(&entry, &entry.install[0], &home, no_wake()));
    let failure = result.unwrap_err();
    assert!(failure.message.contains("symlink"), "{failure}");
    assert!(!home.join("v1.0").exists() && !home.join(PARTIAL).exists());
}
