//! Saved response pages: the settled envelope of a paged response, kept so
//! a later page replays it without re-executing the batch, and the saved
//! read that opens one.

use super::RuntimeError;
use crate::build_identity::BUILD_IDENTITY;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::config::{self, ConfigOutput};
use octocode_runtime_base::response::cursor::Cursor;
use octocode_runtime_base::response::pager::SavedPages;
use octocode_runtime_base::response::result::ErrorClass;
use octocode_runtime_base::security::{CheckedQuery, Sanitized};

use octocode_runtime_base::cache::{CONTINUATION_IDLE, CacheClass, NotStored};
use octocode_runtime_base::execution::ExecutionError;
use octocode_runtime_base::id::ToolId;
use octocode_tool_clasify::clasify::sections::PLAN_IDLE;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::sync::Arc;

/// Immutable settled output. Page reads never consult its original sources.
#[derive(Serialize, Deserialize)]
pub(super) struct PageReplay {
    pub(super) access: [u8; 32],
    pub(super) github_identity: Option<String>,
    /// Sealed: a store reloaded from disk passes the output gate again.
    pub(super) structured: Sanitized,
    pub(super) response_query: Value,
    pub(super) failure: Option<ErrorClass>,
    /// The text and page source later reads cut from (rebuilt from
    /// `structured` after a reload from disk).
    #[serde(skip)]
    pub(super) pages: SavedPages,
}

pub(super) struct PageReplayMemo {
    pub(super) store: octocode_runtime_base::cache::Store<
        PageReplay,
        octocode_runtime_base::cache::CompressedCodec,
    >,
    /// Saved responses whose envelope is [`Sanitized::held`] (text of a
    /// credential-named source): kept in this process only, in either
    /// storage mode, as held provider answers are. A later runtime answers
    /// their cursors by re-executing the pinned page.
    held: octocode_runtime_base::cache::Store<
        PageReplay,
        octocode_runtime_base::cache::CompressedCodec,
    >,
    /// The scope of saved work that depends on the workspace
    /// ([`replay_policy`]); every store but the GitHub tools' keeps its
    /// work under it.
    pub(super) policy: String,
    /// The scope of GitHub tools' saved work ([`ReplayScope`]).
    shared: String,
    pub(super) persistent: bool,
}

/// The scopes saved work is kept and named under. Configuration, the
/// contract and the build bind every tool's saved work; the workspace (the
/// directory the runtime started in) binds the work of tools that read the
/// local filesystem or answer under its policy. The GitHub tools answer from
/// the API endpoint and home alone (the contract's `family`), so their
/// cursors resume from any directory with the same configuration and
/// access identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReplayScope {
    pub(super) shared: String,
    pub(super) workspace: String,
}

/// Whether `tool`'s saved work is kept under the shared scope: a GitHub
/// tool's ([`ReplayScope`]).
fn shares_scope(tool: ToolId) -> bool {
    tool.is_github()
}

impl ReplayScope {
    /// The scope of `tool`'s saved work.
    pub(super) fn of(&self, tool: ToolId) -> &str {
        if shares_scope(tool) {
            &self.shared
        } else {
            &self.workspace
        }
    }

    /// The scope of the other tools' saved work: where a handle sent to
    /// `tool` but issued to a tool of the other kind is kept.
    pub(super) fn other_than(&self, tool: ToolId) -> &str {
        if shares_scope(tool) {
            &self.workspace
        } else {
            &self.shared
        }
    }
}

/// One scope for every tool: a registry made from one policy text.
impl From<String> for ReplayScope {
    fn from(policy: String) -> Self {
        Self {
            shared: policy.clone(),
            workspace: policy,
        }
    }
}

impl PageReplayMemo {
    pub(super) fn new(config: &ConfigOutput, cwd: &std::path::Path) -> Self {
        let persistent = config::is_persistent_storage_enabled(&config.resolved);
        let policy = replay_policy(config, cwd, BUILD_IDENTITY);
        let shared = shared_policy(config, BUILD_IDENTITY);
        Self {
            store: octocode_runtime_base::cache::Store::new(
                octocode_runtime_base::cache::Directory::ResponsePages.budget(),
                persistent.then(|| {
                    octocode_runtime_base::cache::Directory::ResponsePages.path(&config.home)
                }),
            ),
            held: octocode_runtime_base::cache::Store::new(
                octocode_runtime_base::cache::CacheConfig::derived(),
                None,
            ),
            policy,
            shared,
            persistent,
        }
    }

    /// The scopes the cursor registry keeps handles under.
    pub(super) fn scope(&self) -> ReplayScope {
        ReplayScope {
            shared: self.shared.clone(),
            workspace: self.policy.clone(),
        }
    }

    /// The scope `tool`'s saved responses are kept under.
    fn scope_of(&self, tool: &str) -> &str {
        if ToolId::from_name(tool).is_some_and(shares_scope) {
            &self.shared
        } else {
            &self.policy
        }
    }

    /// A saved response is stored under its cursor's page-independent
    /// name: one entry per content, scope and page length.
    fn key(cursor: &Cursor, policy: &str) -> octocode_runtime_base::cache::CacheKey {
        octocode_runtime_base::cache::CacheKey {
            namespace: "response-pages-v2".into(),
            scope: format!("{policy}:{}", hex::encode(cursor.key)),
            resource: cursor.resource(),
        }
    }

    /// The saved response `cursor` names. Its key names the tool, so the
    /// response is under that tool's scope: the workspace's, or the shared
    /// one of a GitHub tool. A response another workspace saved is under
    /// neither.
    pub(super) fn get(&self, tool: ToolId, cursor: &Cursor) -> Option<Arc<PageReplay>> {
        // The tool's own scope first: a miss there costs a disk probe.
        let own = self.scope_of(tool.as_str());
        let other = if own == self.policy {
            &self.shared
        } else {
            &self.policy
        };
        [own, other].into_iter().find_map(|policy| {
            let key = Self::key(cursor, policy);
            self.held
                .get(&key)
                .or_else(|| self.store.get(&key))
                .map(|hit| hit.value)
        })
    }

    pub(super) fn insert(
        &self,
        tool: &str,
        cursor: &Cursor,
        mut replay: PageReplay,
        deadline: std::time::Instant,
    ) -> Result<(Arc<PageReplay>, bool), ExecutionError> {
        // The saved request names files by their shown (redacted) names, as
        // the saved response does: a file named after a credential never
        // reaches the store by its true name.
        let security = octocode_runtime_base::security::ContentSecurity::new();
        let _ = octocode_runtime_base::security::sanitize_json(
            &mut replay.response_query,
            &mut |text: &str, _: Option<&str>| {
                Ok::<_, std::convert::Infallible>(security.sanitize_leaf(text))
            },
        );
        let store = if replay.structured.held() {
            &self.held
        } else {
            &self.store
        };
        let key = Self::key(cursor, self.scope_of(tool));
        // The key names the request, the content the pages cut and the page
        // length; the per-call facts beside the content (`rateLimit`,
        // `observedAt`) and who it answers are compared. The same response
        // already saved answers: the read restarted its lifetime, and its
        // page memo stays built.
        if let Some(current) = store.get(&key)
            && current.value.access == replay.access
            && current.value.github_identity == replay.github_identity
            && current.value.failure == replay.failure
            && current.value.response_query == replay.response_query
            && current.value.structured.held() == replay.structured.held()
            && *current.value.structured == *replay.structured
        {
            return Ok((current.value, true));
        }
        // The page memo a first read builds holds about one more copy of
        // the envelope (its row plan, bytes or text).
        let weight = octocode_engine::json_size::bytes(&replay)
            .map_or(usize::MAX, |bytes| bytes.saturating_mul(2));
        let (value, stored) = store.put_checked(deadline, key, replay, weight, retention_of(tool));
        match stored {
            Ok(()) => Ok((value, true)),
            Err(NotStored::Cancelled) => Err(ExecutionError::Cancelled),
            Err(NotStored::Refused | NotStored::Unlocked(None)) => Ok((value, false)),
            Err(NotStored::Unlocked(Some(kind)))
                if matches!(
                    kind,
                    std::io::ErrorKind::StorageFull
                        | std::io::ErrorKind::QuotaExceeded
                        | std::io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Err(ExecutionError::StorageUnavailable(kind.into()))
            }
            Err(NotStored::Unlocked(Some(_))) => Ok((value, false)),
            Err(NotStored::Failed(kind)) => Err(ExecutionError::StorageUnavailable(kind.into())),
        }
    }
}

/// The scope of saved work bound to the workspace `cwd` as well as to the
/// configuration, contract and build ([`ReplayScope`]).
fn replay_policy(config: &ConfigOutput, cwd: &std::path::Path, build: &str) -> String {
    octocode_engine::digest::sha256(
        format!(
            "{}:{}:{}:{build}",
            config.identity_digest(),
            cwd.display(),
            octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT
        )
        .as_bytes(),
    )
}

/// The scope of saved work bound to the configuration, contract and build
/// alone ([`ReplayScope`]).
fn shared_policy(config: &ConfigOutput, build: &str) -> String {
    octocode_engine::digest::sha256(
        format!(
            "{}:{}:{build}",
            config.identity_digest(),
            octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT
        )
        .as_bytes(),
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod refusal_tests;

#[cfg(test)]
mod workspace_tests;

/// How long saved work for `tool` stays reachable after its last read: the
/// one owner of the lifetime of its cursors, saved pages, the expiry a page
/// states and the lifetime a refusal names. A clasify cursor names a plan
/// kept [`PLAN_IDLE`] after its last use, so its pages and cursor live that
/// long and never die before the plan they continue.
fn idle_lifetime(tool: &str) -> std::time::Duration {
    if tool == ToolId::Clasify.as_str() {
        PLAN_IDLE
    } else {
        CONTINUATION_IDLE
    }
}

/// The class saved work for `tool` is stored under: always idle, so every
/// read restarts the lifetime and [`page_expiry`] states the truth.
pub(super) fn retention_of(tool: &str) -> CacheClass {
    CacheClass::Idle {
        ttl: idle_lifetime(tool),
    }
}

/// The expiry a page of `tool` states: its read restarted the lifetime.
pub(super) fn page_expiry(tool: &str) -> String {
    octocode_runtime_base::civil_date::iso8601_millis_after(idle_lifetime(tool))
}

/// Why saved work does not answer a cursor. Each cause has its own text,
/// true on both surfaces and under either storage mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Not the shape of an issued handle: edited, truncated or invented.
    Malformed,
    /// No saved work under the handle in this runtime's storage.
    NotRetained,
    /// Issued to another tool.
    OtherTool,
    /// Issued under another access identity: another request credential.
    OtherAccess,
    /// The current GitHub identity is not (or cannot be confirmed as) the
    /// one the handle was issued to.
    IdentityChanged,
    /// The saved request no longer admits to the rows its page was cut from.
    RequestChanged,
}

/// Where a refused cursor was sent: the storage and surface its text names,
/// and the tool whose saved-work lifetime it states.
#[derive(Clone, Copy)]
pub(super) struct RefusalScope {
    pub(super) persistent: bool,
    pub(super) tool: ToolId,
}

/// The error for `refusal`: its cause, then the recovery every refusal
/// shares. A handle that was never issued, or sent to the wrong tool, is the
/// caller's input (`invalidInput`); any other cause is saved work this
/// runtime cannot answer (`responseSnapshotExpired`). Both are
/// `correctInput`: the rejected call holds no `next.restart`, so the caller
/// reruns the original request without the cursor.
pub(super) fn snapshot_expired(refusal: Refusal, scope: RefusalScope) -> RuntimeError {
    let lifetime = idle_lifetime(scope.tool.as_str()).as_secs();
    let cause = match refusal {
        Refusal::Malformed => {
            "Malformed cursor: it is not an issued handle (edited, truncated or invented).".into()
        }
        // A local tool's saved work is bound to the directory its call ran
        // in ([`ReplayScope`]): that directory's path policy read it.
        Refusal::NotRetained if scope.persistent && !shares_scope(scope.tool) => format!(
            "Unknown or expired cursor: no saved work under it for this tool, configuration, working directory and Octocode build. This tool's saved work is bound to the directory its call ran in, whose path policy read it: run the cursor from that directory (a subdirectory is another one). Saved work expires {lifetime} seconds after its last read and may be evicted; an edited cursor, or one issued under another configuration or Octocode build (an upgrade or rebuild), names none here."
        ),
        Refusal::NotRetained if scope.persistent => format!(
            "Unknown or expired cursor: no saved work under it for this tool, configuration and Octocode build. Saved work expires {lifetime} seconds after its last read and may be evicted; an edited cursor, or one issued under another configuration or Octocode build (an upgrade or rebuild), names none here."
        ),
        Refusal::NotRetained => format!(
            "Unknown or expired cursor: no saved work under it in this runtime. storage.mode is memory, so saved work ends with the runtime that issued it (each CLI call is its own runtime); resuming across CLI calls needs storage.mode persistent. Saved work also expires {lifetime} seconds after its last read and may be evicted; an edited cursor names none."
        ),
        Refusal::OtherTool => {
            "This cursor was issued to another tool; send it to the tool its emitted call names."
                .into()
        }
        Refusal::OtherAccess => {
            "This cursor was issued under another request credential; saved work answers only the credential it was issued to.".into()
        }
        Refusal::IdentityChanged => {
            "The current GitHub identity is not the one this cursor was issued to (it changed or could not be confirmed); saved work answers only the identity it was issued to.".into()
        }
        Refusal::RequestChanged => {
            "The saved request no longer validates to the rows its page was cut from under this runtime's contract.".into()
        }
    };
    let code = match refusal {
        Refusal::Malformed | Refusal::OtherTool => ErrorCode::InvalidInput,
        Refusal::NotRetained
        | Refusal::OtherAccess
        | Refusal::IdentityChanged
        | Refusal::RequestChanged => ErrorCode::ResponseSnapshotExpired,
    };
    RuntimeError::new(
        code,
        format!(
            "{cause} No source or provider was called. Rerun the original request without cursor."
        ),
    )
}

/// A saved page whose response was no longer retained, re-executed, and
/// whose sources now produce different content: the page it named no longer
/// exists, so the walk restarts. A refused cursor call holds no `next`, so
/// the caller reruns the request (`responseSnapshotExpired`,
/// `correctInput`), never a `restart` with no `next.restart`.
pub(super) fn source_changed() -> RuntimeError {
    RuntimeError::new(
        ErrorCode::ResponseSnapshotExpired,
        "The saved response was no longer retained, so its rows were re-executed, and their sources now produce different content than the earlier pages. Rerun the original request without cursor.",
    )
}

/// Borrowed canonical JSON wrapper over [`Value`] (`Nulls::Drop`) that sorts
/// object keys alphabetically and omits `null` object members without cloning
/// or mutating `Value`.
struct CanonicalDropNulls<'a>(&'a Value);

impl Serialize for CanonicalDropNulls<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self.0 {
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.0.serialize(serializer)
            }
            Value::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&Self(item))?;
                }
                seq.end()
            }
            Value::Object(map) => {
                if map.keys().is_sorted() {
                    let count = map.values().filter(|value| !value.is_null()).count();
                    let mut out = serializer.serialize_map(Some(count))?;
                    for (key, value) in map {
                        if !value.is_null() {
                            out.serialize_entry(key, &Self(value))?;
                        }
                    }
                    out.end()
                } else {
                    let mut entries: Vec<(&str, &Value)> = map
                        .iter()
                        .filter(|(_, value)| !value.is_null())
                        .map(|(k, v)| (k.as_str(), v))
                        .collect();
                    entries.sort_unstable_by_key(|&(k, _)| k);
                    let mut out = serializer.serialize_map(Some(entries.len()))?;
                    for (key, value) in entries {
                        out.serialize_entry(key, &Self(value))?;
                    }
                    out.end()
                }
            }
        }
    }
}

struct CanonicalQueries<'a>(&'a [CheckedQuery]);

impl Serialize for CanonicalQueries<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for query in self.0 {
            seq.serialize_element(&CanonicalDropNulls(query))?;
        }
        seq.end()
    }
}

/// Identity of an executed batch: validated rows in canonical key order,
/// original input indices and request credential. The surface (CLI or MCP) is
/// no part of it: one saved page resumes on either. The saved handle
/// carries this digest; an independent access digest verifies each replay.
pub(super) fn page_replay_key(
    tool: &str,
    queries: &[CheckedQuery],
    indices: &[usize],
    credential: Option<&octocode_github::ResolvedCredential>,
) -> [u8; 32] {
    #[derive(Serialize)]
    struct ReplayIdentity<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        credential: Option<String>,
        indices: &'a [usize],
        queries: CanonicalQueries<'a>,
        tool: &'a str,
    }

    // A request-supplied token partitions replays: one caller's page never
    // answers another caller's continuation.
    let credential = credential
        .map(|credential| octocode_engine::digest::sha256(credential.expose_secret().as_bytes()));
    let identity = ReplayIdentity {
        credential,
        indices,
        queries: CanonicalQueries(queries),
        tool,
    };
    octocode_engine::digest::json_sha256(&identity).unwrap_or_default()
}
