//! Upgrade safety: storage failures during a commit leave the installed version loadable, an
//! interrupted swap is recovered, and concurrent updates of one plugin run one at a time.

use std::path::{Path, PathBuf};

use super::commit::{side_path, swap_in};
use super::{
    PackageSource, StagedInstall, recover_interrupted_updates, stage_install, uninstall_plugin,
};
use crate::{NoHost, Plugin};

const ID: &str = "swap";

/// A data-only `manifest_version = 1` package `<root>/<name>` at `version`, with two data files.
fn package(root: &Path, name: &str, version: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(
        dir.join("plugin.toml"),
        format!(
            "manifest_version = 1\nid = \"{ID}\"\nname = \"Swap\"\nversion = \"{version}\"\n\
             description = \"Upgrade fixture\"\n"
        ),
    )
    .unwrap();
    for file in ["a.txt", "b.txt"] {
        std::fs::write(dir.join("data").join(file), version).unwrap();
    }
    dir
}

fn stage(plugins: &Path, pkg: &Path) -> StagedInstall {
    let source = PackageSource::LocalDir {
        path: pkg.to_path_buf(),
        dev_link: false,
    };
    stage_install(plugins, &source, None, &[]).unwrap()
}

/// The installed version: its manifest loads, and its receipt and data files agree with it.
fn installed_version(plugins: &Path) -> String {
    let dir = plugins.join(ID);
    let plugin = Plugin::from_folder(&dir, Box::new(NoHost)).unwrap();
    let version = plugin.manifest().version.clone();
    let receipt = std::fs::read_to_string(dir.join(".install.toml")).unwrap();
    assert!(
        receipt.contains(&format!("version = {version:?}")),
        "{receipt}"
    );
    for file in ["a.txt", "b.txt"] {
        assert_eq!(
            std::fs::read_to_string(dir.join("data").join(file)).unwrap(),
            version
        );
    }
    version
}

/// Side paths of an unfinished update (`.swap.new`, `.swap.old`); the lock file is not one.
fn leftovers(plugins: &Path) -> Vec<PathBuf> {
    ["new", "old"]
        .iter()
        .map(|suffix| side_path(plugins, ID, suffix))
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
        .collect()
}

fn installed_v1(tmp: &Path) -> PathBuf {
    let plugins = tmp.join("plugins");
    let v1 = package(tmp, "v1", "1.0.0");
    stage(&plugins, &v1).commit(&plugins).unwrap();
    assert_eq!(installed_version(&plugins), "1.0.0");
    plugins
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_copy_failing_midway_keeps_the_installed_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let plugins = installed_v1(tmp.path());
    let staged = stage(&plugins, &package(tmp.path(), "v2", "2.0.0"));
    let unreadable = staged.package_root.join("data").join("b.txt");
    set_mode(&unreadable, 0o000);
    if std::fs::read(&unreadable).is_ok() {
        return; // Running as root: permissions cannot make a read fail.
    }
    let staging = staged.staging_dir.clone();

    let err = staged.commit(&plugins).unwrap_err();
    assert!(format!("{err:#}").contains("Permission denied"), "{err:#}");
    assert_eq!(installed_version(&plugins), "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());
    assert!(!staging.exists(), "the staging folder is removed");
}

#[cfg(unix)]
#[test]
fn a_read_only_plugins_folder_keeps_the_installed_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let plugins = installed_v1(tmp.path());
    let staged = stage(&plugins, &package(tmp.path(), "v2", "2.0.0"));
    set_mode(&plugins, 0o555);
    let probe = plugins.join("probe");
    let writable = std::fs::write(&probe, b"").is_ok();
    let result = staged.commit(&plugins);
    set_mode(&plugins, 0o755);
    if writable {
        return; // Running as root: a read-only folder still accepts writes.
    }
    assert!(result.is_err());
    assert_eq!(installed_version(&plugins), "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());
}

#[test]
fn a_failed_move_restores_the_previous_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let plugins = installed_v1(tmp.path());
    // No replacement at `.swap.new`: the move fails after the installed folder was set aside.
    let missing = side_path(&plugins, ID, "new");
    assert!(swap_in(&plugins, ID, &missing).is_err());
    assert_eq!(installed_version(&plugins), "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());
}

#[test]
fn recovery_restores_or_finishes_an_interrupted_swap() {
    let tmp = tempfile::TempDir::new().unwrap();
    let plugins = installed_v1(tmp.path());
    let (fresh, backup) = (
        side_path(&plugins, ID, "new"),
        side_path(&plugins, ID, "old"),
    );

    // Crash after setting the installed version aside, before the replacement moved in.
    std::fs::rename(plugins.join(ID), &backup).unwrap();
    std::fs::create_dir_all(fresh.join("data")).unwrap();
    assert_eq!(recover_interrupted_updates(&plugins), Vec::new());
    assert_eq!(installed_version(&plugins), "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());

    // Crash after the replacement moved in, before the backup was removed.
    std::fs::create_dir_all(backup.join("data")).unwrap();
    assert_eq!(recover_interrupted_updates(&plugins), Vec::new());
    assert_eq!(installed_version(&plugins), "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());

    // Uninstall also recovers first, then removes the plugin.
    std::fs::rename(plugins.join(ID), &backup).unwrap();
    uninstall_plugin(&plugins, None, ID).unwrap();
    assert!(!plugins.join(ID).exists());
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());
}

#[test]
fn concurrent_updates_of_one_plugin_run_one_at_a_time() {
    let tmp = tempfile::TempDir::new().unwrap();
    let plugins = installed_v1(tmp.path());
    let staged: Vec<StagedInstall> = (2..10)
        .map(|n| {
            let version = format!("{n}.0.0");
            stage(&plugins, &package(tmp.path(), &format!("v{n}"), &version))
        })
        .collect();
    let plugins_ref = plugins.as_path();
    std::thread::scope(|scope| {
        let handles: Vec<_> = staged
            .into_iter()
            .map(|one| scope.spawn(move || one.commit(plugins_ref)))
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
    });
    let version = installed_version(&plugins);
    assert_ne!(version, "1.0.0");
    assert_eq!(leftovers(&plugins), Vec::<PathBuf>::new());
}
