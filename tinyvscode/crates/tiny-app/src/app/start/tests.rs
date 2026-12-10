use crate::app::App;

/// A test app stands for a machine without Pi: its own home holds the only settings it reads,
/// so a developer's `~/.pi/agent/models.json` never adds profiles to it.
#[test]
fn a_test_app_links_no_pi_models_from_the_machine() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let app = App::for_test(home.path().into(), root.path().into(), true);
    let linked: Vec<_> = app
        .config
        .agent
        .profiles
        .keys()
        .filter(|id| id.starts_with("pi-"))
        .collect();
    assert!(linked.is_empty(), "linked from this machine: {linked:?}");
}
