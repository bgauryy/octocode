use super::*;
use egui::{Event, Key, Modifiers};

fn skill(id: &str, description: &str) -> LocalSkill {
    LocalSkill {
        id: id.into(),
        name: id.rsplit('/').next().unwrap_or(id).into(),
        description: description.into(),
        path: format!(".agents/skills/{id}/SKILL.md"),
        descriptor: format!("/fixture/.agents/skills/{id}/SKILL.md").into(),
    }
}

fn slash(direct: bool, sessions: bool) -> Slash<'static> {
    Slash {
        direct,
        sessions,
        workspace: Path::new("/fixture"),
        personal: Path::new("/fixture-home"),
    }
}

fn titles(skills: &[LocalSkill], query: &str, slash: &Slash<'_>) -> Vec<String> {
    entries(skills, query, slash)
        .iter()
        .map(|entry| row(entry, query).title)
        .collect()
}

#[test]
fn every_skill_and_the_commands_the_agent_has_are_listed_and_filtered_as_typed() {
    let skills = [
        skill("workspace/release", "Check rollout readiness"),
        skill("personal/review", "Review a diff"),
    ];
    let all = titles(&skills, "", &slash(true, true));
    assert_eq!(
        all,
        [
            "compact", "fork", "delegate", "subagent", "release", "review"
        ]
    );
    assert_eq!(
        titles(&skills, "", &slash(false, false)),
        ["release", "review"]
    );
    assert_eq!(titles(&skills, "ROLLOUT", &slash(true, true)), ["release"]);
    let co = titles(&skills, "co", &slash(true, true));
    assert_eq!(
        co[0], "compact",
        "a name hit before description hits: {co:?}"
    );
    let origins: Vec<String> = entries(&skills, "", &slash(false, false))
        .iter()
        .map(|entry| row(entry, "").trailing)
        .collect();
    assert_eq!(origins, ["workspace", "personal"]);
    assert!(query("/compact factual summary").is_none());
    assert!(query(" ordinary /release").is_none());
    assert_eq!(query("/rel"), Some("rel"));
}

#[test]
fn taking_a_row_targets_the_provider_without_loading_skill_content() {
    let release = skill("workspace/release", "Check rollout readiness");
    let entry = Entry::Skill(&release);
    assert_eq!(insertion(&entry, true), "/workspace/release ");
    let text = insertion(&entry, false);
    assert!(text.contains("workspace/release") && text.contains("release/SKILL.md"));
    assert_eq!(insertion(&Entry::Command(&COMMANDS[0]), true), "/compact ");
}

fn press(ctx: &Context, input: Id, draft: &mut String, key: Key) -> bool {
    let raw = egui::RawInput {
        events: vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    let mut open = false;
    ctx.run_ui(raw, |ui| {
        open = keys(ui.ctx(), input, draft, &slash(true, true));
    })
    .textures_delta
    .clear();
    open
}

#[test]
fn arrows_move_the_highlight_and_enter_or_tab_complete_it() {
    let ctx = Context::default();
    let input = Id::unique("fixture-draft");
    let catalog = Arc::new(OnceLock::from(vec![
        skill("workspace/release", "Check rollout readiness"),
        skill("workspace/release-notes", "Write notes"),
    ]));
    ctx.data_mut(|data| data.insert_temp(catalog_id(input), catalog));
    let mut draft = "/release".to_owned();
    assert!(press(&ctx, input, &mut draft, Key::ArrowDown));
    assert!(press(&ctx, input, &mut draft, Key::Enter));
    assert_eq!(draft, "/workspace/release-notes ");
    let mut draft = "/rel".to_owned();
    press(&ctx, input, &mut draft, Key::Tab);
    assert_eq!(draft, "/workspace/release ");
    let mut draft = "/fork".to_owned();
    press(&ctx, input, &mut draft, Key::Enter);
    assert_eq!(draft, "/fork", "a complete command leaves Enter to send");
    let mut draft = "/release".to_owned();
    assert!(
        !press(&ctx, input, &mut draft, Key::Escape),
        "Escape closes the list"
    );
    assert!(!press(&ctx, input, &mut draft, Key::Enter));
    assert_eq!(draft, "/release");
}

#[test]
fn a_cli_draft_takes_a_skill_by_its_path_and_escape_leaves_enter_to_send() {
    let ctx = Context::default();
    let input = Id::unique("cli-slash-draft");
    let catalog = Arc::new(OnceLock::from(vec![skill(
        "workspace/release",
        "Check rollout readiness",
    )]));
    ctx.data_mut(|data| data.insert_temp(catalog_id(input), catalog));
    let cli = slash(false, false);
    let press_cli = |draft: &mut String, key: Key| {
        let raw = egui::RawInput {
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let mut open = false;
        ctx.run_ui(raw, |ui| open = keys(ui.ctx(), input, draft, &cli))
            .drop_without_applying_deltas();
        open
    };
    let mut draft = "/rel".to_owned();
    press_cli(&mut draft, Key::Tab);
    assert!(
        draft.starts_with("Use the skill workspace/release from "),
        "{draft}"
    );
    assert!(draft.contains("release/SKILL.md"));
    let mut draft = "/rel".to_owned();
    assert!(
        !press_cli(&mut draft, Key::Escape),
        "Escape closes the list"
    );
    assert!(!press_cli(&mut draft, Key::Enter), "Enter is left to send");
    assert_eq!(draft, "/rel");
    let mut draft = "/compact".to_owned();
    assert!(
        !press_cli(&mut draft, Key::Enter),
        "a CLI has no /compact: nothing matches, Enter sends"
    );
}
