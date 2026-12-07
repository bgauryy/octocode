//! Finding: a late activation could undo a disable or replace a newer instance, and a reload
//! rebuilt every plugin.

use std::time::Duration;

use super::super::super::msg::Msg;
use super::super::super::tabs::Tab;
use super::rig;
use crate::host::triggers::PluginRuntimeState;
use crate::host::worker::WorkerReply;

#[test]
fn an_activation_that_completes_after_a_disable_leaves_the_plugin_disabled() {
    let mut rig = rig(&[("plugin-radar", "radar")]);
    rig.app.approve_plugin("radar");
    let old = rig.plugin("radar").generation;
    assert!(rig.plugin("radar").activating);
    assert!(
        super::tool_listed(&rig.home, "radar"),
        "approval lists the tool"
    );

    // Hold the approved activation, disable, then let the activation complete.
    let held = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.app.set_plugin_enabled("radar", false);
    rig.apply(held);

    let radar = rig.plugin("radar");
    assert_eq!(radar.state, PluginRuntimeState::Disabled);
    assert!(radar.worker.is_none(), "no worker for a disabled plugin");
    assert!(!radar.activating);
    assert_ne!(radar.generation, old);
    assert!(!super::tool_listed(&rig.home, "radar"));

    // Replies of the retired instance are dropped too.
    let tabs = rig.app.tabs.len();
    rig.apply(Msg::PluginWork {
        plugin: "radar".into(),
        generation: old,
        reply: WorkerReply::Output {
            title: "late".into(),
            result: Ok("late output".into()),
        },
    });
    assert_eq!(rig.app.tabs.len(), tabs);
    rig.app
        .tx
        .send(Msg::PluginHost {
            plugin: "radar".into(),
            generation: old,
            msg: Box::new(Msg::PluginShowPanel {
                plugin: "radar".into(),
                view: "radar.panel".into(),
            }),
        })
        .unwrap();
    rig.app.receive();
    assert_eq!(
        rig.app.selected_right_view, None,
        "a retired host cannot open its panel"
    );
    assert!(!rig.app.tabs.iter().any(|t| matches!(t, Tab::Output { .. })));
}

#[test]
fn reloading_one_plugin_keeps_the_other_running_and_moves_queued_work_to_the_new_instance() {
    let mut rig = rig(&[("plugin-radar", "radar"), ("plugin-panel", "panel")]);
    rig.app.approve_plugin("radar");
    rig.app.approve_plugin("panel");
    while rig.plugin("radar").worker.is_none() || rig.plugin("panel").worker.is_none() {
        let activated = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
        rig.apply(activated);
    }
    let panel_generation = rig.plugin("panel").generation;
    let radar_generation = rig.plugin("radar").generation;

    rig.app.reload_plugin("radar");
    let index = rig.index("radar");
    rig.app
        .run_plugin(index, "radar.scan".into(), "Radar scan".into());
    assert_eq!(
        rig.plugin("radar").pending.len(),
        1,
        "waits for the new instance"
    );
    rig.apply_discovery();

    let panel = rig.plugin("panel");
    assert_eq!(
        panel.generation, panel_generation,
        "the other plugin is untouched"
    );
    assert!(panel.worker.is_some());
    assert_eq!(panel.state, PluginRuntimeState::Active);

    let radar = rig.plugin("radar");
    assert_ne!(radar.generation, radar_generation);
    assert!(!radar.reload_requested);
    assert!(radar.activating, "queued work starts the new instance");
    let fresh = radar.generation;
    let output = rig.wait_for(|msg| {
        matches!(
            msg,
            Msg::PluginWork {
                reply: WorkerReply::Output { .. },
                ..
            }
        )
    });
    let Msg::PluginWork { generation, .. } = output else {
        unreachable!("matched above")
    };
    assert_eq!(generation, fresh, "the command ran on the new instance");
    rig.settle(Duration::from_millis(100));
}

#[test]
fn an_old_activation_cannot_replace_the_one_started_after_a_re_enable() {
    let mut rig = rig(&[("plugin-radar", "radar")]);
    rig.app.approve_plugin("radar");
    let first = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.app.set_plugin_enabled("radar", false);
    rig.app.set_plugin_enabled("radar", true);
    let current = rig.plugin("radar").generation;
    assert!(
        rig.plugin("radar").activating,
        "a new activation is in flight"
    );

    rig.apply(first);
    let radar = rig.plugin("radar");
    assert!(radar.worker.is_none(), "the old activation made no worker");
    assert!(radar.activating, "the new activation is still awaited");

    let second = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.apply(second);
    let radar = rig.plugin("radar");
    assert!(radar.worker.is_some() && !radar.activating);
    assert_eq!(
        radar.generation, current,
        "the worker is the new activation's"
    );
    assert!(super::tool_listed(&rig.home, "radar"));
}
