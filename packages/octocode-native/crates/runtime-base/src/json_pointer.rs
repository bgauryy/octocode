//! JSON pointer (RFC 6901) reference tokens: the one escape and unescape of
//! `~` and `/` every response walk uses.

/// `key` as one reference token: `~` as `~0`, `/` as `~1`.
pub fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The key one reference token spells: `~1` as `/`, then `~0` as `~`.
pub(crate) fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

/// The step of a contract pattern that takes each member of a folder group
/// (`{"<folder>/": [entries]}`): a member whose key ends in `/`, as core's
/// `folderKey` declares the group's keys (`*~1` in a pointer). A field name
/// never ends in `/`, so a file row beside folder groups in one list is no
/// group: its fields are never taken as a group's entries.
pub const FOLDER_STEP: &str = "*/";

/// Whether the pattern step `step` (unescaped) takes the member or item
/// `key`: `*` any, [`FOLDER_STEP`] a member whose key ends in `/`, any other
/// step its own key.
#[must_use]
pub fn step_takes(step: &str, key: &str) -> bool {
    step == "*" || step == key || (step == FOLDER_STEP && key.ends_with('/'))
}

/// Whether the pattern step `step` (unescaped) takes members by a wildcard
/// (`*` or [`FOLDER_STEP`]) rather than by its own key.
#[must_use]
pub fn is_wildcard(step: &str) -> bool {
    step == "*" || step == FOLDER_STEP
}

/// The pointer to `path`, one token per key.
pub fn of(path: &[String]) -> String {
    path.iter().map(|key| format!("/{}", escape(key))).collect()
}

#[cfg(test)]
mod tests;
