//! Several rows' walks on one handle.
use super::{Pending, SavedWork};
use octocode_runtime_base::id::ToolId;

impl Pending {
    /// The one handle that continues every walk in `handles` (each a tool
    /// continuation this output issued): the walk's own for one, else a new
    /// one whose rows run together and keep their queries' indices.
    pub(crate) fn walk_handle(&mut self, tool: ToolId, handles: &[String]) -> Option<String> {
        if let [handle] = handles {
            return Some(handle.clone());
        }
        let (mut queries, mut indices, mut chars) = (Vec::new(), Vec::new(), None);
        for handle in handles {
            let member = self.issued.get(handle)?;
            let SavedWork::ToolResume { index: Some(index) } = member.work else {
                return None;
            };
            let rows = member.input.get("queries")?.as_array()?;
            indices.extend(std::iter::repeat_n(index, rows.len()));
            queries.extend(rows.iter().cloned());
            chars = chars.or_else(|| member.input.get("responseChars").cloned());
        }
        let mut input = serde_json::json!({"queries": queries});
        if let Some(chars) = chars {
            input["responseChars"] = chars;
        }
        Some(self.insert(tool, input, SavedWork::Rows { indices }))
    }
}

impl Pending {
    /// Forget the handles in `handles` that `output` no longer names: the
    /// rows' own walks a reply hoisted into one handle ([`Self::walk_handle`])
    /// leave nothing that resumes them, so retaining them would only fill
    /// the store.
    pub(crate) fn forget_unnamed(&mut self, handles: &[String], output: &serde_json::Value) {
        let mut unnamed: Vec<&str> = handles
            .iter()
            .map(String::as_str)
            .filter(|handle| self.issued.contains_key(*handle))
            .collect();
        drop_named(output, &mut unnamed);
        for handle in unnamed {
            self.issued.remove(handle);
        }
    }
}

/// Remove from `unnamed` every handle a string of `value` names, whole or
/// inside a longer text (a command line that resumes it).
fn drop_named(value: &serde_json::Value, unnamed: &mut Vec<&str>) {
    if unnamed.is_empty() {
        return;
    }
    match value {
        serde_json::Value::String(text) => unnamed.retain(|handle| !text.contains(handle)),
        serde_json::Value::Array(items) => {
            for item in items {
                drop_named(item, unnamed);
            }
        }
        serde_json::Value::Object(fields) => {
            for field in fields.values() {
                drop_named(field, unnamed);
            }
        }
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {}
    }
}
