//! Security-alert listing (`operation: "codeScanningAlert"` and
//! `"dependabotAlert"`): a repository's alerts as GitHub orders them, one
//! REST page at a time. GitHub serves them only to a token with the
//! `security_events` or `repo` scope (`public_repo` for public repositories)
//! whose account may see the repository's alerts: a refusal says so and never
//! reads as "no alerts".
use crate::gh_shared::GhFailure;
use octocode_contract_types::GhSearchHistoryQuery;
use octocode_github::{
    AlertKind, AlertRequest, GitHubTransport, NextPage, ProviderError, ProviderErrorKind,
    RequestContext,
};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::{Map, Value, json};

#[cfg(test)]
mod tests;

/// One page of alerts: the rows and the call that reads the next page.
pub(super) async fn run(
    transport: &GitHubTransport,
    query: &GhSearchHistoryQuery,
    context: &RequestContext,
    security: &impl ContentScan,
) -> Result<Value, GhFailure> {
    let Some((request, page)) = request(query) else {
        return Err(crate::gh_shared::history::history_tool_failure(
            ProviderError::new(
                ProviderErrorKind::Validation,
                "an alert listing reads codeScanningAlert or dependabotAlert",
            ),
            false,
        ));
    };
    let listed = transport
        .security_alerts(&request, context)
        .await
        .map_err(|error| failure(error, &request, context))?;
    let mut rows = listed
        .items
        .iter()
        .map(|alert| row(request.kind, alert))
        .collect::<Vec<_>>();
    super::rows::sanitize_items(&mut rows, security)
        .map_err(|error| crate::gh_shared::history::history_tool_failure(error, false))?;
    let shown = rows.len();
    let mut data = json!({"alerts": rows, "owner": request.owner, "repo": request.repo});
    // A numbered page states where it starts; a cursor page cannot.
    if let Some(page) = page {
        data["pagination"] = octocode_runtime_base::response::pages::PageFacts::open(
            octocode_runtime_base::response::pages::PageFacts::start_of(page, request.per_page),
            shown,
            listed.has_more,
        )
        .to_value();
    }
    if let Some(next) = listed.next.filter(|_| listed.has_more) {
        let mut call = serde_json::to_value(query).unwrap_or_default();
        match next {
            NextPage::Page(page) => call["page"] = json!(page),
            NextPage::After(cursor) => call["after"] = json!(cursor),
        }
        octocode_runtime_base::response::collection::insert_walk(
            &mut data["calls"],
            ToolId::GhSearchHistory,
            None,
            Continuation::continued(ToolId::GhSearchHistory, call),
        );
    }
    if shown == 0 && !listed.has_more {
        data["status"] = json!("empty");
    }
    octocode_runtime_base::response::result::finish_calls(&mut data);
    Ok(data)
}

/// The REST request of an alert query and its page number (`None`: a
/// Dependabot page, read by cursor).
fn request(query: &GhSearchHistoryQuery) -> Option<(AlertRequest, Option<usize>)> {
    let per = super::gh_search_history_query::limit(query);
    match query {
        GhSearchHistoryQuery::CodeScanningAlert(q) => {
            let page = octocode_engine::num::saturating_usize(q.page.get());
            let filters = q.filters.as_ref();
            Some((
                AlertRequest {
                    owner: q.owner.to_string(),
                    repo: q.repo.to_string(),
                    kind: AlertKind::CodeScanning,
                    state: filters.and_then(|f| f.state).map(|s| s.to_string()),
                    severity: filters.and_then(|f| f.severity).map(|s| s.to_string()),
                    per_page: per,
                    at: (page > 1).then_some(NextPage::Page(page)),
                },
                Some(page),
            ))
        }
        GhSearchHistoryQuery::DependabotAlert(q) => {
            let filters = q.filters.as_ref();
            Some((
                AlertRequest {
                    owner: q.owner.to_string(),
                    repo: q.repo.to_string(),
                    kind: AlertKind::Dependabot,
                    state: filters.and_then(|f| f.state).map(|s| s.to_string()),
                    severity: filters.and_then(|f| f.severity).map(|s| s.to_string()),
                    per_page: per,
                    at: q
                        .after
                        .as_ref()
                        .map(|cursor| NextPage::After(cursor.to_string())),
                },
                None,
            ))
        }
        _ => None,
    }
}

/// An alert as its row states it: what it is, where, and its state.
fn row(kind: AlertKind, alert: &Value) -> Value {
    let at = |pointer: &str| alert.pointer(pointer).filter(|value| !value.is_null());
    let mut row = Map::new();
    let mut put = |key: &str, value: Option<&Value>| {
        if let Some(value) = value {
            row.insert(key.to_owned(), value.clone());
        }
    };
    put("number", at("/number"));
    put("state", at("/state"));
    match kind {
        AlertKind::CodeScanning => {
            put(
                "severity",
                at("/rule/security_severity_level").or_else(|| at("/rule/severity")),
            );
            put("rule", at("/rule/id"));
            put("description", at("/rule/description"));
            put("tool", at("/tool/name"));
            put("path", at("/most_recent_instance/location/path"));
            put("line", at("/most_recent_instance/location/start_line"));
            put("ref", at("/most_recent_instance/ref"));
            put("commitSha", at("/most_recent_instance/commit_sha"));
        }
        AlertKind::Dependabot => {
            put(
                "severity",
                at("/security_advisory/severity")
                    .or_else(|| at("/security_vulnerability/severity")),
            );
            put("package", at("/dependency/package/name"));
            put("ecosystem", at("/dependency/package/ecosystem"));
            put("manifest", at("/dependency/manifest_path"));
            put("ghsaId", at("/security_advisory/ghsa_id"));
            put("cveId", at("/security_advisory/cve_id"));
            put("summary", at("/security_advisory/summary"));
            put(
                "vulnerableRange",
                at("/security_vulnerability/vulnerable_version_range"),
            );
            put(
                "patchedVersion",
                at("/security_vulnerability/first_patched_version/identifier"),
            );
        }
    }
    put("createdAt", at("/created_at"));
    put("fixedAt", at("/fixed_at"));
    put("dismissedAt", at("/dismissed_at"));
    put("dismissedReason", at("/dismissed_reason"));
    Value::Object(row)
}

/// The scope a token needs to list `kind`, as the refusal names it and
/// GitHub's REST reference documents it (`public_repo` included).
fn needs(kind: AlertKind) -> &'static str {
    match kind {
        AlertKind::CodeScanning => {
            "a token with the security_events or repo scope (public_repo is enough for a public repository), or the fine-grained \"Code scanning alerts: read\" permission, from an account with write or admin access to the repository"
        }
        AlertKind::Dependabot => {
            "a token with the security_events or repo scope (public_repo is enough for a public repository), or the fine-grained \"Dependabot alerts: read\" permission, from an account with admin or security-manager access to the repository"
        }
    }
}

/// Beside the refusal of a call that had no token: the reply's anonymous
/// notice says how to sign in, not that alerts need more than that.
const NO_TOKEN_HINT: &str = "Signing in helps only with an account that has that access.";

/// A refused or missing listing, worded so it never reads as an empty one:
/// which scope and access the listing needs, on which repository, and
/// GitHub's own words.
fn failure(error: ProviderError, request: &AlertRequest, context: &RequestContext) -> GhFailure {
    let anonymous = crate::gh_shared::failure::lacks_token(&error, context);
    let (owner, repo, label) = (&request.owner, &request.repo, request.kind.label());
    let said = &error.message;
    let lower = said.to_ascii_lowercase();
    if error.kind == ProviderErrorKind::Permission
        && (lower.contains("code scanning") || lower.contains("dependabot"))
        && (lower.contains("disabled")
            || lower.contains("not enabled")
            || lower.contains("must be enabled"))
    {
        let message = format!(
            "GitHub refused the {label} of {owner}/{repo} (HTTP {}: {said}). They are unknown, not zero.",
            error.status.unwrap_or(403)
        );
        return GhFailure::new(error, message);
    }
    let message = match error.kind {
        ProviderErrorKind::Permission | ProviderErrorKind::Authentication => Some(format!(
            "GitHub refused the {label} of {owner}/{repo} (HTTP {}: {said}). Listing them needs {}. They are unknown, not zero.",
            error.status.unwrap_or(403),
            needs(request.kind),
        )),
        ProviderErrorKind::NotFound => Some(format!(
            "GitHub answered 404 for the {label} of {owner}/{repo} ({said}): the repository is missing or private to this call, or {} is not set up there. Listing them needs {}. They are unknown, not zero.",
            match request.kind {
                AlertKind::CodeScanning => "code scanning",
                AlertKind::Dependabot => "Dependabot",
            },
            needs(request.kind),
        )),
        _ => None,
    };
    let mut failure = crate::gh_shared::history::history_tool_failure(error, false);
    if let Some(message) = message {
        failure.message = message;
        // Preserve provider-specific recovery (SSO, authentication). The
        // server may use a different credential from the local GitHub CLI.
        if anonymous {
            failure = failure.hint(NO_TOKEN_HINT);
        } else if failure.hints.is_empty() {
            let hint = if failure.error.kind == ProviderErrorKind::NotFound {
                "Check repository access and whether this alert type is enabled."
            } else {
                "Check the server token's alert permissions and the account's repository access."
            };
            failure = failure.hint(hint);
        }
    }
    failure
}
