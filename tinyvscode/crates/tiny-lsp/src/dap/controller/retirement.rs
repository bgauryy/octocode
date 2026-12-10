//! Retire stopped children without retaining their inspection state or losing console output.
use super::Debugger;
#[cfg(test)]
use super::Target;
use std::{collections::BTreeSet, path::PathBuf};
impl Debugger {
    pub(super) fn retire_completed(&mut self) {
        let selected_id = self.targets[self.selected].session_id;
        let mut index = 1;
        while index < self.targets.len() {
            if self.targets[index].session.is_some() {
                index += 1;
                continue;
            }
            let mut child = self.targets.remove(index);
            self.targets[0].output_dropped += child.output_dropped;
            for mut output in child.output.drain(..) {
                if let Some(object) = output.as_object_mut() {
                    object.insert("sessionId".into(), child.session_id.into());
                }
                self.targets[0].retain_output(&output);
            }
        }
        self.selected = self
            .targets
            .iter()
            .position(|t| t.session_id == selected_id)
            .unwrap_or(0);
    }

    pub(super) fn propagate_breakpoints(&mut self, path: &PathBuf, lines: &BTreeSet<u32>) {
        for (index, target) in self.targets.iter_mut().enumerate() {
            if index != self.selected {
                target.breakpoints.insert(path.clone(), lines.clone());
                target.send_breakpoints(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn retired_children_release_state_and_preserve_output_origin() {
        let mut debug = Debugger::default();
        let mut child = Target {
            session_id: 42,
            output_dropped: 3,
            ..Target::default()
        };
        child.retain_output(&json!({"output":"child result"}));
        debug.targets.push(child);
        debug.selected = 1;
        debug.retire_completed();
        assert_eq!(debug.targets.len(), 1);
        assert_eq!(debug.selected, 0);
        assert!(!debug.select(42));
        assert_eq!(debug.output[0]["output"], "child result");
        assert_eq!(debug.output[0]["sessionId"], 42);
        assert_eq!(debug.output_dropped, 3);
    }
    #[test]
    fn propagation_touches_only_changed_file_including_clear() {
        let mut debug = Debugger::default();
        let untouched = PathBuf::from("untouched.rs");
        let changed = PathBuf::from("changed.rs");
        let mut child = Target::default();
        child
            .breakpoints
            .insert(untouched.clone(), BTreeSet::from([99]));
        debug.targets.push(child);
        debug.propagate_breakpoints(&changed, &BTreeSet::from([7]));
        assert_eq!(debug.targets[1].breakpoints[&changed], BTreeSet::from([7]));
        debug.propagate_breakpoints(&changed, &BTreeSet::new());
        assert!(debug.targets[1].breakpoints[&changed].is_empty());
        assert_eq!(
            debug.targets[1].breakpoints[&untouched],
            BTreeSet::from([99])
        );
    }
}
