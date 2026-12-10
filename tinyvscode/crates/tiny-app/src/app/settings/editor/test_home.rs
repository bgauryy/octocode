//! Personal settings folders for tests: under the repository's scratch folder and with the Pi
//! source off, so no test reads this machine's `~/.pi/agent/models.json`.
use std::path::Path;

/// The whole `config.toml` of a fresh test home.
pub(super) const PI_OFF: &str = "[agent.pi_models]\nenabled = false\n";

pub(super) fn personal_home(task: &str) -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp")
        .join(task);
    std::fs::create_dir_all(&parent).unwrap();
    let home = tempfile::tempdir_in(parent).unwrap();
    pi_off(home.path());
    home
}

/// Turns the Pi source off in `home`, creating it.
pub(super) fn pi_off(home: &Path) {
    std::fs::create_dir_all(home).unwrap();
    std::fs::write(home.join("config.toml"), PI_OFF).unwrap();
}

/// Nothing was saved to `home` since [`pi_off`].
pub(super) fn assert_unwritten(home: &Path) {
    assert_eq!(
        std::fs::read_to_string(home.join("config.toml")).unwrap(),
        PI_OFF
    );
}
