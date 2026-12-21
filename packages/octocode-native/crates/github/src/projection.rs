//! Small, authenticated reads of one repository or its pull requests.
//! A REST walk and a GitHub connection have different positions. Only the
//! first page may choose a transport or fall back on incomplete data.
use crate::{
    GitHubTransport, HistoryPage, ProviderError, ProviderErrorKind, PullListRequest,
    RepositorySearchItem, RequestContext, RequestSpec,
};
use serde_json::{Value, json};

/// A repository summary keeps the identity, visibility and branch the
/// shared repository decoder needs. Never interpolate caller input.
fn repository_document(fields: &[String]) -> String {
    let mut query = String::from(
        "query($owner:String!,$repo:String!){repository(owner:$owner,name:$repo){full_name:nameWithOwner name html_url:url",
    );
    for &(field, _, selection) in REPOSITORY_FIELDS {
        if picked(fields, field) {
            query.push(' ');
            query.push_str(selection);
        }
    }
    query.push_str("}}");
    query
}

// Tool field, response key, fixed selection. The same table validates
// the projected answer before serde may default an unrequested field.
const REPOSITORY_FIELDS: &[(&str, &str, &str)] = &[
    ("archived", "archived", "archived:isArchived"),
    ("fork", "fork", "fork:isFork"),
    ("visibility", "visibility", "visibility"),
    (
        "defaultBranch",
        "defaultBranchRef",
        "defaultBranchRef{name}",
    ),
    (
        "stars",
        "stargazers_count",
        "stargazers_count:stargazerCount",
    ),
    ("language", "primaryLanguage", "primaryLanguage{name}"),
    ("license", "license", "license:licenseInfo{spdx_id:spdxId}"),
    ("pushedAt", "pushed_at", "pushed_at:pushedAt"),
    ("description", "description", "description"),
];

fn picked(fields: &[String], name: &str) -> bool {
    matches!(name, "visibility" | "defaultBranch")
        || fields.is_empty()
        || fields.iter().any(|field| field == name)
}

/// A projection always retains the row identity and the connection position.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct PullProjection {
    pub lifecycle: bool,
    pub created: bool,
    pub updated: bool,
    pub author: bool,
    pub base: bool,
}

impl PullProjection {
    pub const SUMMARY: Self = Self {
        lifecycle: true,
        created: true,
        updated: true,
        author: true,
        base: true,
    };

    fn document(self) -> String {
        // Fixed provider field names only. Always retain body for the
        // cross-field scanner, including when the caller picked only title.
        let mut document = String::from(
            "query($owner:String!,$repo:String!,$first:Int!,$after:String,$states:[PullRequestState!],$order:IssueOrder!){repository(owner:$owner,name:$repo){nameWithOwner ",
        );
        if self.base {
            document.push_str("defaultBranchRef{name} ");
        }
        document.push_str("pullRequests(first:$first,after:$after,states:$states,orderBy:$order){totalCount pageInfo{hasNextPage endCursor} nodes{number title body");
        for (picked, fields) in [
            (self.lifecycle, " state"),
            (self.created, " created_at:createdAt"),
            (self.updated, " updated_at:updatedAt"),
            (self.lifecycle, " merged_at:mergedAt"),
            (self.author, " user:author{login __typename}"),
            (self.base, " baseRefName"),
        ] {
            if picked {
                document.push_str(fields);
            }
        }
        document.push_str("}}}}");
        document
    }
}

/// Mirror the list endpoint, including the fact that a merged pull is
/// closed in REST. A branch-qualified head does not mean the same thing
/// as GraphQL's headRefName, so leave branch constraints to REST.
fn connection_variables(r: &PullListRequest, after: Option<&str>) -> Option<Value> {
    if r.head.is_some() || r.base.is_some() {
        return None;
    }
    let states: Option<&[&str]> = match r.state.as_deref() {
        None => None,
        Some("open") => Some(&["OPEN"]),
        Some("closed") => Some(&["CLOSED", "MERGED"]),
        _ => return None,
    };
    let field = match r.sort.as_deref() {
        None | Some("created") => "CREATED_AT",
        Some("updated") => "UPDATED_AT",
        _ => return None,
    };
    let direction = match r.order.as_deref() {
        None | Some("desc") => "DESC",
        Some("asc") => "ASC",
        _ => return None,
    };
    Some(
        json!({"owner":r.owner,"repo":r.repo,"first":r.per_page,"after":after,
                "states":states,"order":{"field":field,"direction":direction}}),
    )
}

impl GitHubTransport {
    fn may_project(&self, context: &RequestContext) -> bool {
        self.endpoint().credential_host() == "github.com"
            && context.resolved_credential().is_some()
            && self.graphql_available(context)
    }

    /// Keep a batch's shared REST read and any still-fresh exact answer.
    pub async fn repository_summary(
        &self,
        owner: &str,
        repo: &str,
        fields: &[String],
        context: &RequestContext,
    ) -> Result<RepositorySearchItem, ProviderError> {
        let url = self.endpoint().rest(&["repos", owner, repo])?;
        if self.may_project(context)
            && !self.answers_unasked(&RequestSpec::get(url), context)
            && context.ref_memo().is_none()
            && let Some(value) = self
                .project(
                    &repository_document(fields),
                    json!({"owner":owner,"repo":repo}),
                    true,
                    context,
                )
                .await?
            && let Some(item) = repository_row(value, fields)
        {
            context.record_full_name(owner, repo, &item.full_name);
            return Ok(item);
        }
        self.repository(owner, repo, context).await
    }

    /// A page without an end cursor from its predecessor is a numbered REST
    /// page. Never infer a GitHub cursor from a page number.
    pub async fn projected_pulls(
        &self,
        r: &PullListRequest,
        projection: PullProjection,
        after: Option<&str>,
        context: &RequestContext,
    ) -> Result<Option<HistoryPage>, ProviderError> {
        if after.is_none() && (r.page != 1 || !self.may_project(context)) {
            return Ok(None);
        }
        let Some(variables) = connection_variables(r, after) else {
            if after.is_some() {
                return Err(ProviderError::new(
                    ProviderErrorKind::Validation,
                    "This pull request continuation cannot change filters. Restart the listing.",
                ));
            }
            return Ok(None);
        };
        let page = self
            .project(&projection.document(), variables, after.is_none(), context)
            .await?
            .and_then(|data| pull_page(data, r, projection, after));
        if after.is_some() && page.is_none() {
            return Err(ProviderError::new(
                ProviderErrorKind::Decode,
                "GitHub did not return a complete pull request continuation. Restart the listing.",
            ));
        }
        Ok(page)
    }

    /// Never turn a partial GraphQL answer into a successful empty page.
    /// Transport failures (including rate limits) retain their retry policy.
    pub(crate) async fn project(
        &self,
        document: &str,
        variables: Value,
        fallback: bool,
        context: &RequestContext,
    ) -> Result<Option<Value>, ProviderError> {
        let mut response = match self
            .execute_listing_graphql(document, variables, context)
            .await
        {
            Ok(page) => page,
            Err(error)
                if (fallback && error.is_graphql_timeout())
                    || matches!(
                        error.kind,
                        ProviderErrorKind::NotFound | ProviderErrorKind::Decode
                    ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if response.errors.iter().any(|error| {
            [
                error.error_type.as_deref(),
                error.extensions.get("type").and_then(Value::as_str),
            ]
            .contains(&Some("FORBIDDEN"))
        }) {
            return Err(ProviderError::new(
                ProviderErrorKind::Permission,
                "GitHub denied access to the requested fields.",
            ));
        }
        if !response.errors.is_empty() {
            return Ok(None);
        }
        Ok(response
            .data
            .as_mut()
            .and_then(|d| d.get_mut("repository"))
            .map(Value::take)
            .filter(Value::is_object))
    }
}

fn repository_row(mut repo: Value, fields: &[String]) -> Option<RepositorySearchItem> {
    let visibility = match repo.get("visibility")?.as_str()? {
        "PUBLIC" => "public",
        "PRIVATE" => "private",
        "INTERNAL" => "internal",
        _ => return None,
    };
    repo["visibility"] = json!(visibility);
    repo["default_branch"] = repo.pointer_mut("/defaultBranchRef/name")?.take();
    for &(field, key, _) in REPOSITORY_FIELDS {
        if picked(fields, field) {
            repo.get(key)?;
        }
    }
    if let Some(language) = repo.get_mut("primaryLanguage") {
        repo["language"] = match language {
            Value::Null => Value::Null,
            language => language.get_mut("name")?.take(),
        };
    }
    serde_json::from_value(repo).ok()
}

fn pull_page(
    mut repo: Value,
    r: &PullListRequest,
    projection: PullProjection,
    after: Option<&str>,
) -> Option<HistoryPage> {
    let (owner, name) = repo.get("nameWithOwner")?.as_str()?.split_once('/')?;
    if !owner.eq_ignore_ascii_case(&r.owner) || !name.eq_ignore_ascii_case(&r.repo) {
        return None;
    }
    let mut pulls = repo.get_mut("pullRequests")?.take();
    let count = usize::try_from(pulls.get("totalCount")?.as_u64()?).ok()?;
    let more = pulls.pointer("/pageInfo/hasNextPage")?.as_bool()?;
    let end_cursor = if more {
        let cursor = pulls.pointer("/pageInfo/endCursor")?.as_str()?;
        if cursor.is_empty() || Some(cursor) == after {
            return None;
        }
        Some(cursor.to_owned())
    } else {
        None
    };
    let Value::Array(mut items) = pulls.get_mut("nodes")?.take() else {
        return None;
    };
    // A short continuation must not claim exhaustion when the connection
    // still counts unread rows. The caller numbers its pages from one.
    let offset = r.page.checked_sub(1)?.checked_mul(r.per_page)?;
    let remaining = count.checked_sub(offset)?;
    if items.len() != remaining.min(r.per_page) || more != (remaining > r.per_page) {
        return None;
    }
    let default_branch = repo
        .pointer("/defaultBranchRef/name")
        .and_then(Value::as_str);
    let mut numbers = std::collections::HashSet::with_capacity(items.len());
    for item in &mut items {
        if !numbers.insert(item.get("number")?.as_u64()?) {
            return None;
        }
        item.get("title")?.as_str()?;
        // The history scanner needs body context even when only the
        // title is returned. A body can name a secret the title repeats.
        item.get("body")?.as_str()?;
        normalize_pull(item, projection, default_branch)?;
        if projection.lifecycle
            && let Some(state) = &r.state
            && item["state"] != *state
        {
            return None;
        }
    }
    Some(HistoryPage {
        items,
        listed: true,
        has_more: more,
        list_total: (r.page == 1).then_some(count),
        end_cursor,
        ..HistoryPage::default()
    })
}

fn normalize_pull(
    item: &mut Value,
    projection: PullProjection,
    default: Option<&str>,
) -> Option<()> {
    if projection.created {
        item.get("created_at")?.as_str()?;
    }
    if projection.updated {
        item.get("updated_at")?.as_str()?;
    }
    if projection.lifecycle {
        let merged = match item.get("merged_at")? {
            Value::Null => false,
            Value::String(_) => true,
            _ => return None,
        };
        item["state"] = match item.get("state")?.as_str()? {
            "OPEN" if !merged => json!("open"),
            "MERGED" if merged => json!("closed"),
            "CLOSED" if !merged => json!("closed"),
            _ => return None,
        };
    }
    if projection.author {
        let user = item.get_mut("user")?;
        if !user.is_null() {
            let login = user.get("login")?.as_str()?;
            if user.get("__typename")?.as_str()? == "Bot" && !login.ends_with("[bot]") {
                user["login"] = json!(format!("{login}[bot]"));
            }
        }
    }
    if projection.base {
        let branch = item.get("baseRefName")?.as_str()?;
        // Match REST so row shaping can retain an explicitly requested
        // base even when it is the repository default.
        item["base"] = json!({"ref":branch, "repo":{"default_branch":default?}});
    }
    Some(())
}

#[cfg(test)]
mod tests;
