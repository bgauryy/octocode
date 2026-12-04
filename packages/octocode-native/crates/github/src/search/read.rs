//! Search response decoding, preserving partial-organization evidence, and
//! a caller's page of a search, cut from provider pages of one fixed size.
use super::decode;
use crate::budget::GitHubResource;
use crate::{GitHubTransport, ProviderError, ProviderErrorKind, RequestContext, RequestSpec};
use serde::Deserialize;
use serde_json::Value;

/// Results GitHub search serves for one query, however many match.
pub const SEARCH_RESULT_CAP: usize = 1000;

/// The provider page a code search asks for: GitHub's largest. Its time
/// hardly grows with the page (measured live: 10 results 0.7 s, 50 0.6 s,
/// 100 0.8 s), while each request spends one of the ten code searches a
/// minute allows.
const CODE_SEARCH_PAGE: usize = crate::MAX_PER_PAGE;

/// The provider page a repository, issue or commit search asks for. GitHub
/// takes longer the more of these it answers (measured live: 100
/// repositories 3.2-3.8 s, 50 1.7-2.2 s, 10 0.8 s; 100 issues 2.3 s, 50 1.8 s),
/// so the page is the size the search tools read when no `limit` is given:
/// those calls cost what they cost when each asked its own size.
const SEARCH_PAGE: usize = 50;

/// How many results one provider page of a search of `resource` holds: the
/// one size every read of that search asks for, whatever the caller's page
/// size, so every `limit` and page of a search share its requests (and their
/// saved answers) and each caller page is cut from them. GitHub ranks a
/// search the same at every page size: a larger page starts with the rows a
/// smaller one holds (checked live on code, repository, issue, pull request
/// and commit searches of two public repositories each).
fn provider_page(resource: GitHubResource) -> usize {
    match resource {
        GitHubResource::CodeSearch => CODE_SEARCH_PAGE,
        _ => SEARCH_PAGE,
    }
}

/// The provider pages (first, last) of `size` results that hold caller page
/// `page` of `per_page` results, or `None` when it runs past the result cap:
/// that page is GitHub's own answer, read as asked. GitHub serves a
/// repository, issue or commit search page while its first result lies
/// inside the cap, so its last page runs past it (`per_page=30&page=34`
/// answers results 991-1020), while a provider page starting at the cap is
/// refused: no provider page reaches those rows.
fn provider_pages(page: usize, per_page: usize, size: usize) -> Option<(usize, usize)> {
    let start = (page - 1).saturating_mul(per_page);
    let end = start.saturating_add(per_page);
    (end <= SEARCH_RESULT_CAP).then(|| (start / size + 1, (end - 1) / size + 1))
}

impl GitHubTransport {
    /// The provider pages (number, size) a read of caller page `page` of
    /// `per_page` results asks for, in order: whole provider pages of the
    /// search's one size ([`provider_page`]), or the caller's own page when
    /// it runs past the result cap ([`provider_pages`]).
    fn provider_reads(
        &self,
        spec: &impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
    ) -> Result<Vec<(usize, usize)>, ProviderError> {
        let size = provider_page(self.endpoint().resource(&spec(1, 1)?.url));
        Ok(match provider_pages(page, per_page, size) {
            Some((first, last)) => (first..=last)
                .map(|provider_page| (provider_page, size))
                .collect(),
            None => vec![(page, per_page)],
        })
    }

    /// The requests a read of caller page `page` of `per_page` results can send,
    /// in order ([`Self::read_search_page`] stops early at a short provider page
    /// GitHub marks complete).
    pub(crate) fn search_requests(
        &self,
        spec: impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
    ) -> Result<Vec<RequestSpec>, ProviderError> {
        let (page, per_page) = (page.max(1), per_page.max(1));
        self.provider_reads(&spec, page, per_page)?
            .into_iter()
            .map(|(provider_page, size)| spec(provider_page, size))
            .collect()
    }

    /// Page `page` of `per_page` results of one search: the results GitHub's own
    /// `page`/`per_page` would answer, in the same order, with the first read
    /// page's totals, cut from the provider pages that hold them
    /// ([`Self::provider_reads`]). `spec` builds the request for one provider
    /// page (`page`, `per_page`). Every caller page and page size of a search
    /// asks for its provider pages in the same words, so a repeat at any
    /// `limit`, and a continuation whose cursor owns that answer (the request
    /// journal), read nothing new: a walk sends one request per provider page.
    pub(crate) async fn read_search_page<T: for<'de> Deserialize<'de>>(
        &self,
        spec: impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
        context: &RequestContext,
        invalid: &'static str,
    ) -> Result<(T, Vec<u64>), ProviderError> {
        let (page, per_page) = (page.max(1), per_page.max(1));
        let reads = self.provider_reads(&spec, page, per_page)?;
        // One read at the caller's own page and size is GitHub's answer whole.
        if reads == [(page, per_page)] {
            return self
                .read_search(spec(page, per_page)?, context, invalid)
                .await;
        }
        let start = (page - 1).saturating_mul(per_page);
        let end = start.saturating_add(per_page);
        let mut merged: Option<Value> = None;
        let mut items = Vec::new();
        let mut withheld = Vec::<u64>::new();
        for (provider_page, size) in reads {
            let (mut answer, orgs): (Value, Vec<u64>) = self
                .read_search(spec(provider_page, size)?, context, invalid)
                .await?;
            for org in orgs {
                if !withheld.contains(&org) {
                    withheld.push(org);
                }
            }
            let incomplete = answer.get("incomplete_results") == Some(&Value::Bool(true));
            let offset = (provider_page - 1) * size;
            let answered = match answer.get_mut("items").map(Value::take) {
                Some(Value::Array(answered)) => answered,
                _ => Vec::new(),
            };
            let full = answered.len() >= size;
            items.extend(
                answered
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| (start..end).contains(&(offset + index)))
                    .map(|(_, item)| item),
            );
            match &mut merged {
                None => merged = Some(answer),
                Some(merged) => {
                    if incomplete {
                        merged["incomplete_results"] = Value::Bool(true);
                    }
                }
            }
            // A short provider page is the end of the results, unless GitHub
            // marks it incomplete (its search timed out): the next provider
            // page still holds rows of this caller page.
            if !full && !incomplete {
                break;
            }
        }
        let mut merged = merged.unwrap_or_else(|| Value::Object(Default::default()));
        merged["items"] = Value::Array(items);
        let page = serde_json::from_value(merged)
            .map_err(|_| ProviderError::new(ProviderErrorKind::Decode, invalid))?;
        Ok((page, withheld))
    }

    pub(crate) async fn read_search<T: for<'de> Deserialize<'de>>(
        &self,
        spec: RequestSpec,
        context: &RequestContext,
        invalid: &'static str,
    ) -> Result<(T, Vec<u64>), ProviderError> {
        let response = self
            .execute(spec, context)
            .await
            .map_err(unsearchable_repository)?;
        let page = decode(response.body.as_ref(), invalid)?;
        Ok((page, response.sso_partial_organizations()))
    }
}

/// A 422 "cannot be searched" names what GitHub could not search: "users and
/// repositories" is the `repo:`/`user:` scope (the repository was not found,
/// not a bad query); "users" alone is a person qualifier (`author:`,
/// `assignee:`, …) whose login does not exist or is not visible.
fn unsearchable_repository(mut error: ProviderError) -> ProviderError {
    if error.status == Some(422) && error.message.contains("cannot be searched") {
        error.kind = ProviderErrorKind::NotFound;
        let reason = if error.message.contains("repositories") {
            crate::ProviderErrorReason::RepositoryNotFound
        } else {
            crate::ProviderErrorReason::UserNotFound
        };
        error = error.with_reason(reason);
    }
    error
}

#[cfg(test)]
mod tests;
