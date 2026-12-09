//! What the model says about a tool call before it makes it: the `goal` (what the call should
//! achieve) and the `reason` (why it is needed now). Every tool that acts takes both.
//!
//! They are for the person watching. The goal names the running call in the conversation
//! (`Edit file · Cover the flag with a test`), the reason stands on the approval card as
//! the agent's own claim, after what is really asked, and both open the call's request
//! receipt. No validator or back end sees them, so a repeated call is the same call however
//! it is worded; the provider's record of the call keeps them, as the trace of why each
//! step of a turn was taken.

use serde_json::{Value, json};

use super::ToolCall;

const GOAL: &str = "goal";
const REASON: &str = "reason";
/// The longest statement shown, in characters: a line of the conversation, not a paragraph.
const MAX_CHARS: usize = 160;
/// Tools that are a statement of intent themselves: a question, a plan, a summary.
const UNSTATED: [&str; 3] = ["ask", "compact", super::plan_tool::NAME];

/// Adds `goal` (required) and `reason` to the parameters of every tool that acts.
pub(super) fn advertise(definitions: &mut [Value]) {
    for definition in definitions {
        let function = &mut definition["function"];
        if function["name"]
            .as_str()
            .is_none_or(|name| UNSTATED.contains(&name))
        {
            continue;
        }
        let parameters = &mut function["parameters"];
        let Some(properties) = parameters["properties"].as_object_mut() else {
            continue;
        };
        properties.insert(
            GOAL.to_owned(),
            json!({"type":"string","description":"What this call should achieve, in a few words. Shown to the user while it runs."}),
        );
        properties.insert(
            REASON.to_owned(),
            json!({"type":"string","description":"Why it is needed now, in one sentence. Shown to the user when the call asks for approval: give it for a call that changes files, runs a command or leaves the workspace."}),
        );
        if let Some(required) = parameters["required"].as_array_mut() {
            required.push(json!(GOAL));
        }
    }
}

/// The call as its tool takes it: without the statements about it.
pub(super) fn without<'a>(call: &ToolCall<'a>) -> ToolCall<'a> {
    let mut call = call.clone();
    if let Some(args) = call.args.as_object_mut() {
        args.remove(GOAL);
        args.remove(REASON);
    }
    call
}

/// The statements of one call.
#[derive(Default)]
pub(super) struct Intent {
    goal: Option<String>,
    reason: Option<String>,
}

impl Intent {
    /// Reads the statements from the arguments a provider sent.
    pub(super) fn of(args: &Value) -> Self {
        Self {
            goal: statement(&args[GOAL]),
            reason: statement(&args[REASON]),
        }
    }

    /// Names a tool update by the call's goal and opens its request receipt with both
    /// statements. Every update of a call gets the same title, so its card keeps it.
    pub(super) fn decorate(&self, mut update: Value) -> Value {
        if let (Some(goal), Some(title)) = (&self.goal, update["title"].as_str()) {
            update["title"] = json!(format!("{title} · {goal}"));
        }
        let mut lines: Vec<String> = [(GOAL, &self.goal), (REASON, &self.reason)]
            .into_iter()
            .filter_map(|(key, text)| text.as_ref().map(|text| format!("{key}  {text}")))
            .collect();
        if lines.is_empty() {
            return update;
        }
        let receipt = &mut update["_meta"][crate::acp::PUBLIC_TOOL_REQUEST];
        if let Some(request) = receipt.as_str().filter(|text| !text.is_empty()) {
            lines.push(request.to_owned());
        }
        *receipt = json!(lines.join("\n"));
        update
    }

    /// The line of an approval card: what is asked (`title`, from the call itself), then
    /// why, marked as the agent's own words. A reason never replaces what is asked.
    pub(super) fn consent(&self, title: String) -> String {
        match self.reason.as_ref().or(self.goal.as_ref()) {
            Some(why) => format!("{title} — agent's reason: {why}"),
            None => title,
        }
    }
}

/// One bounded line of plain text, or nothing.
fn statement(value: &Value) -> Option<String> {
    let plain: String = value
        .as_str()?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= MAX_CHARS {
        return Some(line);
    }
    let mut cut: String = line.chars().take(MAX_CHARS - 1).collect();
    cut.push('…');
    Some(cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(args: Value) -> ToolCall<'static> {
        ToolCall {
            id: "call-1",
            name: "edit",
            args,
        }
    }

    #[test]
    fn every_acting_tool_takes_a_goal_and_a_reason_and_a_statement_of_intent_takes_neither() {
        let tool = |name: &str| {
            json!({"type":"function","function":{"name":name,"parameters":{
                "type":"object","required":["path"],"properties":{"path":{"type":"string"}}}}})
        };
        let mut definitions: Vec<Value> = [
            "edit",
            "bash",
            "ask",
            "compact",
            super::super::plan_tool::NAME,
        ]
        .into_iter()
        .map(tool)
        .collect();
        advertise(&mut definitions);
        for definition in &definitions {
            let name = definition["function"]["name"].as_str().unwrap();
            let parameters = &definition["function"]["parameters"];
            let stated = !UNSTATED.contains(&name);
            assert_eq!(parameters["properties"][GOAL].is_object(), stated, "{name}");
            assert_eq!(
                parameters["properties"][REASON].is_object(),
                stated,
                "{name}"
            );
            let required = parameters["required"].as_array().unwrap();
            assert_eq!(required.contains(&json!(GOAL)), stated, "{name}");
            assert!(!required.contains(&json!(REASON)), "{name}");
        }
    }

    #[test]
    fn a_tool_never_sees_what_is_said_about_its_call() {
        let stated = call(json!({"path":"a.rs","goal":"Cover the flag","reason":"It has no test"}));
        let bare = without(&stated);
        assert_eq!(bare.args, json!({"path":"a.rs"}));
        assert_eq!((bare.id, bare.name), (stated.id, stated.name));
        // Two wordings of one call are one call to whatever compares calls.
        let reworded = call(json!({"path":"a.rs","goal":"Test the flag"}));
        assert_eq!(without(&reworded).args, bare.args);
    }

    #[test]
    fn the_goal_names_the_card_and_both_statements_open_its_receipt() {
        let intent =
            Intent::of(&json!({"goal":"Cover the  flag\nwith a test","reason":"It has no test"}));
        let update =
            json!({"title":"Edit file","_meta":{(crate::acp::PUBLIC_TOOL_REQUEST):"path  a.rs"}});
        let shown = intent.decorate(update);
        assert_eq!(shown["title"], "Edit file · Cover the flag with a test");
        assert_eq!(
            shown["_meta"][crate::acp::PUBLIC_TOOL_REQUEST],
            "goal  Cover the flag with a test\nreason  It has no test\npath  a.rs"
        );
        let silent = Intent::of(&json!({"goal":"  ","reason":7}));
        let update = json!({"title":"Edit file"});
        assert_eq!(silent.decorate(update.clone()), update);
    }

    #[test]
    fn an_approval_says_what_is_asked_before_what_the_agent_claims() {
        let asked = "Run shell command · cargo publish".to_owned();
        let intent = Intent::of(&json!({"goal":"Publish","reason":"The release is ready"}));
        assert_eq!(
            intent.consent(asked.clone()),
            "Run shell command · cargo publish — agent's reason: The release is ready"
        );
        assert_eq!(Intent::default().consent(asked.clone()), asked);
    }

    #[test]
    fn a_statement_is_one_bounded_line() {
        let long = "word ".repeat(100);
        let shown = statement(&json!(long)).unwrap();
        assert_eq!(shown.chars().count(), MAX_CHARS);
        assert!(shown.ends_with('…') && !shown.contains('\n'));
    }
}
