//! Exercise the actual permission buttons with pointer events at both chat widths.
use super::{PromptReply, permission};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use tiny_core::agent::acp::PermissionOption;

#[test]
fn approval_clicks_preserve_request_and_option_identity_at_both_widths() {
    let options: Vec<_> = [
        ("allow_once", "Allow once"),
        ("allow_always", "Allow exact command in session"),
        ("reject_once", "Deny"),
        ("reject_always", "Deny for session"),
    ]
    .into_iter()
    .map(|(kind, name)| PermissionOption {
        kind: kind.into(),
        name: name.into(),
        option_id: format!("provider:{kind}"),
    })
    .collect();
    for width in [220.0, 720.0] {
        for option in &options {
            let ctx = tiny_ui::typeface::test_context();
            let render = |events| {
                let mut choice = None;
                ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0))),
                        events,
                        ..Default::default()
                    },
                    |ui| permission::choices(ui, 77, &options, &mut choice),
                )
                .drop_without_applying_deltas();
                choice
            };
            assert!(render(vec![]).is_none());
            let rect = crate::shell::smoke::button_rect(&ctx, &format!("acp-perm:{}", option.name))
                .unwrap();
            assert!(rect.right() <= width, "{rect:?}");
            let pos = rect.center();
            render(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ]);
            let reply = render(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
            assert!(matches!(reply, Some(PromptReply::Select(77, id)) if id == option.option_id));
        }
    }
}
