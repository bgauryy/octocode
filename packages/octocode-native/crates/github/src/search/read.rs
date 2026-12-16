//! Search response decoding, preserving partial-organization evidence, and
//! a caller's page of a search: a code search reads GitHub's largest pages
//! whatever its `limit`; any other search asks for what its page needs, and a
//! walk reads provider pages that double in size up to GitHub's largest.
use super::decode;
use crate::budget::GitHubResource;
use crate::{GitHubTransport, ProviderError, ProviderErrorKind, RequestContext, RequestSpec};
use serde::Deserialize;
use serde_json::Value;

/// Results GitHub search serves for one query, however many match.
pub const SEARCH_RESULT_CAP: usize = 1000;

/// The largest `per_page` every REST search endpoint (repositories, code,
/// issues, commits) serves.
const SEARCH_PAGE: usize = crate::MAX_PER_PAGE;

/// The provider pages (first, last) that caller page `page` of `per_page`
/// results reads, or `None` when it runs past the result cap: that page is
/// GitHub's own answer, read as asked. GitHub serves a repository, issue or
/// commit search page while its first result lies inside the cap, so its last
/// page runs past it (`per_page=30&page=34` answers results 991-1020), while
/// a provider page of [`SEARCH_PAGE`] starting at the cap is refused: no
/// provider page reaches those rows.
fn provider_pages(page: usize, per_page: usize) -> Option<(usize, usize)> {
    let start = (page - 1).saturating_mul(per_page);
    let end = start.saturating_add(per_page);
    (end <= SEARCH_RESULT_CAP).then(|| (start / SEARCH_PAGE + 1, (end - 1) / SEARCH_PAGE + 1))
}

/// The provider page (its number and size) that holds caller page `page` of
/// `per_page` results while a walk is still short: GitHub's second page at
/// `per_page` times the largest power of two no greater than `page - 1`, so
/// caller page 2 asks for exactly itself, pages 3-4 share one answer, 5-8 the
/// next, and each answer is as large as everything the walk read before it.
/// GitHub's time and bytes grow with the page size asked for (measured live:
/// 10 repositories 0.8 s, 50 1.7-2.2 s, 100 3.2-3.8 s; 100 issues with their
/// bodies run past 700 KB), so a second page costs what a first one does,
/// and a walk of `n` pages still sends about `log2(n)` requests. `None` for a
/// first page and once that size passes GitHub's largest page: from there
/// the walk reads whole provider pages ([`provider_pages`]).
fn grown_page(page: usize, per_page: usize) -> Option<(usize, usize)> {
    let before = page.checked_sub(1).filter(|before| *before > 0)?;
    let size = per_page.checked_mul(1 << before.ilog2())?;
    (size <= SEARCH_PAGE).then_some((2, size))
}

impl GitHubTransport {
    /// Whether caller page `page` of `per_page` results asks GitHub for exactly
    /// that page: a first page of a repository, issue or commit search does,
    /// since GitHub's time and bytes grow with the page it is asked for and
    /// most searches stop there, unless a whole provider page already held
    /// answers it with nothing sent. A code search never does: its time
    /// hardly grows with the page (measured live: 10 results 0.7 s, 100
    /// 0.8 s) while each request spends one of the ten code searches a minute
    /// allows, so it reads whole provider pages, one request for every
    /// `limit` and page they hold.
    fn asks_exact_first_page(
        &self,
        spec: &impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
        context: &RequestContext,
    ) -> Result<bool, ProviderError> {
        let first = spec(1, SEARCH_PAGE)?;
        Ok(page == 1
            && per_page < SEARCH_PAGE
            && !matches!(
                self.endpoint().resource(&first.url),
                GitHubResource::CodeSearch
            )
            && !self.answers_unasked(&first, context))
    }

    /// The provider pages (number, size) a read of caller page `page` of
    /// `per_page` results asks for, in order: the first page as asked; whole
    /// provider pages for a code search, or when answers already held cover
    /// it with nothing sent; else the walk's grown page ([`grown_page`]), or
    /// whole provider pages past it. A page that runs past the result cap is
    /// GitHub's own answer, read as asked ([`provider_pages`]).
    fn provider_reads(
        &self,
        spec: &impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
        context: &RequestContext,
    ) -> Result<Vec<(usize, usize)>, ProviderError> {
        if self.asks_exact_first_page(spec, page, per_page, context)? {
            return Ok(vec![(1, per_page)]);
        }
        let Some((first, last)) = provider_pages(page, per_page) else {
            return Ok(vec![(page, per_page)]);
        };
        let whole = (first..=last)
            .map(|provider_page| (provider_page, SEARCH_PAGE))
            .collect::<Vec<_>>();
        let code = matches!(
            self.endpoint().resource(&spec(1, SEARCH_PAGE)?.url),
            GitHubResource::CodeSearch
        );
        let Some(grown) = grown_page(page, per_page).filter(|_| !code) else {
            return Ok(whole);
        };
        let mut held = true;
        for (provider_page, size) in &whole {
            held &= self.answers_unasked(&spec(*provider_page, *size)?, context);
        }
        Ok(if held { whole } else { vec![grown] })
    }

    /// The requests a read of caller page `page` of `per_page` results can send,
    /// in order ([`Self::read_search_page`] stops early at a short provider page
    /// GitHub marks complete).
    pub(crate) fn search_requests(
        &self,
        spec: impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
        context: &RequestContext,
    ) -> Result<Vec<RequestSpec>, ProviderError> {
        let (page, per_page) = (page.max(1), per_page.max(1));
        self.provider_reads(&spec, page, per_page, context)?
            .into_iter()
            .map(|(provider_page, size)| spec(provider_page, size))
            .collect()
    }

    /// Page `page` of `per_page` results of one search: the results GitHub's own
    /// `page`/`per_page` would answer, in the same order, with the first read
    /// page's totals. A first page of a repository, issue or commit search asks
    /// for itself ([`Self::asks_exact_first_page`]). Any other page reads the
    /// provider pages that hold it ([`Self::provider_reads`]) and slices them.
    /// `spec` builds the request for one provider page (`page`, `per_page`).
    /// Every caller page inside one provider page asks for it in the same
    /// words, so a continuation whose cursor owns that answer (the request
    /// journal) reads nothing: a walk at any page size sends a request each
    /// time it doubles, then one per 100 results; a code search sends one per
    /// 100 results at any `limit`.
    pub(crate) async fn read_search_page<T: for<'de> Deserialize<'de>>(
        &self,
        spec: impl Fn(usize, usize) -> Result<RequestSpec, ProviderError>,
        page: usize,
        per_page: usize,
        context: &RequestContext,
        invalid: &'static str,
    ) -> Result<(T, Vec<u64>), ProviderError> {
        let (page, per_page) = (page.max(1), per_page.max(1));
        let reads = self.provider_reads(&spec, page, per_page, context)?;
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
