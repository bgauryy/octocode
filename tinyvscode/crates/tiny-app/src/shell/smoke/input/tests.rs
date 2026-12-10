use super::*;
use crate::shell::smoke::{STEP, SmokeStep, Step};
use egui::TextEdit;
use std::time::Instant;

fn script() -> Smoke {
    Smoke {
        out: std::path::PathBuf::default(),
        select: None,
        staged: false,
        split: false,
        lines: Vec::new(),
        file: None,
        overlay: None,
        query: None,
        type_text: None,
        view: None,
        menu: None,
        actions: vec!["key:cmd+Enter".into()],
        acted_at: None,
        started: Instant::now().checked_sub(STEP * 10).unwrap(),
        step: Step::Applied,
        saved: std::sync::Arc::default(),
        pictures: crate::shell::smoke::burst::Pictures::from_env(&|_| None),
        input: std::collections::VecDeque::default(),
        last_input_frame: None,
        isolated_input: false,
        probe: None,
        probe_nonce: 0,
        probe_sent: None,
        probe_started: None,
    }
}

#[test]
fn typing_waits_for_the_focused_composer_and_finishes_before_submit_or_capture() {
    let ctx = Context::default();
    let id = Id::unique("composer");
    let mut smoke = script();
    let mut draft = String::new();
    let mut input = RawInput::default();
    ctx.run_ui(input.clone(), |ui| {
        ui.add(TextEdit::multiline(&mut draft).id(id))
            .request_focus();
    })
    .textures_delta
    .clear();
    let prompt = "What should we check first?";
    smoke
        .queue_input(&ctx, &format!("text:{prompt}"))
        .unwrap()
        .unwrap();

    // Repeat the native raw hook while the root is unfocused, occluded, or displaying
    // another input. A long script cannot consume its prefix in any of those states.
    input.focused = false;
    for _ in 0..prompt.len() {
        smoke.inject(&ctx, &mut input);
    }
    assert!(input.events.is_empty());
    input.focused = true;
    input.viewports.get_mut(&ViewportId::ROOT).unwrap().occluded = Some(true);
    smoke.inject(&ctx, &mut input);
    assert!(input.events.is_empty());
    input.viewports.get_mut(&ViewportId::ROOT).unwrap().occluded = Some(false);
    ctx.memory_mut(|memory| memory.request_focus(Id::unique("other")));
    smoke.inject(&ctx, &mut input);
    assert!(input.events.is_empty());
    ctx.memory_mut(|memory| memory.request_focus(id));
    for c in prompt.chars() {
        smoke.inject(&ctx, &mut input);
        smoke.inject(&ctx, &mut input);
        assert_eq!(input.events, [Event::Text(c.to_string())]);
        smoke.acted_at = Instant::now().checked_sub(STEP * 3);
        assert!(matches!(smoke.tick(&ctx), SmokeStep::Wait));
        ctx.run_ui(input.take(), |ui| {
            ui.add(TextEdit::multiline(&mut draft).id(id));
        })
        .textures_delta
        .clear();
    }
    assert_eq!(draft, prompt);
    assert!(matches!(smoke.tick(&ctx), SmokeStep::Act(action) if action=="key:cmd+Enter"));
    smoke.queue_input(&ctx, "key:cmd+Enter").unwrap().unwrap();
    // Even past the old screenshot deadline, a pending key or its current frame must settle.
    smoke.step = Step::Acted;
    smoke.acted_at = Instant::now().checked_sub(STEP * 3);
    assert!(matches!(smoke.tick(&ctx), SmokeStep::Wait));
    let mut submitted = None;
    for _ in 0..2 {
        smoke.inject(&ctx, &mut input);
        ctx.run_ui(input.take(), |ui| {
            if ui.input_mut(|i| tiny_ui::input::take_key(i, Modifiers::COMMAND, Key::Enter)) {
                submitted = Some(draft.clone());
            }
            ui.add(TextEdit::multiline(&mut draft).id(id));
        })
        .textures_delta
        .clear();
    }
    assert_eq!(submitted.as_deref(), Some(prompt));
    assert!(matches!(smoke.tick(&ctx), SmokeStep::Wait));
    smoke.acted_at = Instant::now().checked_sub(STEP * 3);
    assert!(matches!(smoke.tick(&ctx), SmokeStep::Picture));
}

#[test]
fn isolated_audits_deliver_synthetic_input_without_taking_native_focus() {
    let ctx = Context::default();
    let mut smoke = script();
    smoke.isolated_input = true;
    smoke.queue_input(&ctx, "click-at:20,20").unwrap().unwrap();
    let mut input = RawInput {
        focused: false,
        events: vec![Event::PointerMoved(egui::pos2(99.0, 99.0))],
        ..RawInput::default()
    };
    smoke.inject(&ctx, &mut input);
    assert!(
        input.events == [Event::PointerMoved(egui::pos2(20.0, 20.0))],
        "only the scripted pointer may hover or click controls"
    );
    assert!(input.focused, "egui must accept the synthetic frame");
    let mut hidden = script();
    hidden.isolated_input = true;
    hidden.queue_input(&ctx, "click-at:20,20").unwrap().unwrap();
    input.events.clear();
    input.viewports.get_mut(&ViewportId::ROOT).unwrap().occluded = Some(true);
    hidden.inject(&ctx, &mut input);
    assert!(input.events.is_empty(), "hidden windows still wait");
}
