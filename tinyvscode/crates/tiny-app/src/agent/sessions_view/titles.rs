//! Titles the user gave sessions. The provider names a session; a rename is kept next to the
//! archive flags in the window's store, per workspace and session, and shown over the
//! provider's name.
use std::path::Path;

use tiny_core::agent::acp::SessionSummary;
use tiny_core::config::Store;

/// The store key of a local `kind` choice (`archive`, `title`) for session `id`.
pub(super) fn key(kind: &str, namespace: &str, path: &Path, id: &str) -> String {
    format!(
        "chat.{kind}.{}",
        crate::agent::connections::revision(&(namespace, path, id))
    )
}

/// Shows the stored titles over freshly listed rows.
pub(super) fn apply(
    rows: &mut [SessionSummary],
    store: Option<&Store>,
    namespace: &str,
    path: &Path,
) -> anyhow::Result<()> {
    let Some(store) = store else {
        return Ok(());
    };
    for row in rows {
        if let Some(title) = store.choice(&key("title", namespace, path, &row.id))? {
            row.title = title;
        }
    }
    Ok(())
}

/// Keeps `title` for session `id`; a blank title goes back to the provider's.
pub(super) fn rename(
    store: &Store,
    (namespace, path, id): (&str, &Path, &str),
    title: &str,
) -> anyhow::Result<Option<String>> {
    let title = title.trim();
    let kept = (!title.is_empty()).then(|| title.chars().take(200).collect::<String>());
    store.set_choice(&key("title", namespace, path, id), kept.as_deref())?;
    Ok(kept)
}
