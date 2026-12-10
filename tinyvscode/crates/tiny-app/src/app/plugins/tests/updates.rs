//! Finding (UI half): a failed upgrade could remove the working install; the commit ran on the
//! UI thread and unsaved approvals were ignored.

use tiny_core::plugin::package::{PackageSource, stage_install};

use super::super::super::msg::Msg;
use super::{example, rig};
use crate::host::triggers::PluginRuntimeState;

#[test]
fn installs_commit_off_the_ui_thread_one_at_a_time_per_plugin() {
    let mut rig = rig(&[]);
    let plugins_dir = rig.app.plugins_dir();
    let source = PackageSource::parse(&example("plugin-radar").to_string_lossy(), false).unwrap();
    let first = stage_install(&plugins_dir, &source, None, &[]).unwrap();
    let second = stage_install(&plugins_dir, &source, None, &[]).unwrap();

    rig.app.commit_staged_plugin(first, true);
    rig.app.commit_staged_plugin(second, true);
    assert_eq!(
        rig.app.plugin_updates.queued("radar"),
        1,
        "the second waits"
    );
    assert!(rig.noticed("runs after it"));

    for _ in 0..2 {
        let updated = rig.wait_for(|msg| matches!(msg, Msg::PluginUpdated(_)));
        rig.apply(updated);
    }
    assert_eq!(rig.app.plugin_updates.queued("radar"), 0);
    // Discoveries after each update; the last one shows the approved install.
    rig.apply_discovery();
    rig.settle(std::time::Duration::from_millis(100));
    assert!(rig.noticed("Installed `Workspace Radar`"));
    assert_eq!(
        rig.plugin("radar").state,
        PluginRuntimeState::PendingTrigger
    );
    assert!(super::tool_listed(&rig.home, "radar"));
}

#[test]
fn an_uninstall_retires_the_instance_before_its_files_move() {
    let mut rig = rig(&[("plugin-radar", "radar")]);
    rig.app.approve_plugin("radar");
    let activated = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.apply(activated);
    assert!(rig.plugin("radar").worker.is_some());

    rig.app.uninstall_plugin_by_id("radar", true);
    let radar = rig.plugin("radar");
    assert!(radar.worker.is_none() && radar.reload_requested);
    let updated = rig.wait_for(|msg| matches!(msg, Msg::PluginUpdated(_)));
    rig.apply(updated);
    rig.apply_discovery();
    assert!(rig.app.plugins.iter().all(|p| p.id != "radar"));
    assert!(!super::tool_listed(&rig.home, "radar"));
    assert!(rig.noticed("Uninstalled `radar`"));
}

#[test]
fn package_only_update_retires_gui_instance() {
    let rig = rig(&[("plugin-radar", "radar")]);
    let plugins_dir = rig.app.plugins_dir();
    // Test a local unsigned update; signed asset changes must be re-signed first.
    std::fs::remove_file(plugins_dir.join("radar/plugin.sig")).unwrap();
    let discover = || {
        crate::host::triggers::discover_plugins(&plugins_dir, &[], None)
            .0
            .remove(0)
    };
    let before = discover();
    let loaded = super::LoadedPlugin::from_discovered(before);
    assert!(loaded.same_install(&discover()));
    std::fs::write(plugins_dir.join("radar/new-asset.txt"), "updated asset").unwrap();
    let after = discover();
    assert_eq!(loaded.manifest_sha256, after.manifest_sha256);
    assert!(!loaded.same_install(&after));
}
