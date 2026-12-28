//! Code and repository searches.

use super::{
    CodeSearchPage, CodeSearchRequest, RepositorySearchPage, RepositorySearchRequest, Spelling,
};
use crate::query_syntax::{canonical_terms, respelled_terms};
use crate::{GitHubTransport, ProviderError, RequestContext, RequestSpec};

impl GitHubTransport {
    /// A code search with the response's partial-organization evidence.
    pub async fn search_code(
        &self,
        request: &CodeSearchRequest,
        context: &RequestContext,
    ) -> Result<CodeSearchPage, ProviderError> {
        let (mut page, withheld): (CodeSearchPage, _) = self
            .read_search_page(
                |page, per_page| self.code_search_spec(request, page, per_page),
                request.page,
                request.per_page,
                context,
                "invalid GitHub code search response",
            )
            .await?;
        page.sso_partial_organizations = withheld;
        Ok(page)
    }

    /// How many code searches `requests` can send, at most: the provider
    /// pages they read that neither a resumed continuation's journal nor a
    /// saved answer answers (neither costs a provider call). Requests that
    /// read one provider page count it once.
    pub fn code_search_unanswered(
        &self,
        requests: &[CodeSearchRequest],
        context: &RequestContext,
    ) -> Result<usize, ProviderError> {
        let mut unanswered = Vec::new();
        for request in requests {
            let specs = self.search_requests(
                |page, per_page| self.code_search_spec(request, page, per_page),
                request.page,
                request.per_page,
                context,
            )?;
            for spec in specs {
                if !self.answers_unasked(&spec, context)
                    && !unanswered.iter().any(|asked: &RequestSpec| {
                        asked.url == spec.url && asked.headers == spec.headers
                    })
                {
                    unanswered.push(spec);
                }
            }
        }
        Ok(unanswered.len())
    }

    fn code_search_spec(
        &self,
        request: &CodeSearchRequest,
        page: usize,
        per_page: usize,
    ) -> Result<RequestSpec, ProviderError> {
        let mut url = self.endpoint().rest(&["search", "code"])?;
        let query = match request.spelling {
            Spelling::First => None,
            Spelling::Second => respelled_terms(&request.query),
        }
        .unwrap_or_else(|| canonical_terms(&request.query));
        url.query_pairs_mut()
            .append_pair("q", &query)
            .append_pair("page", &page.to_string())
            .append_pair("per_page", &per_page.to_string());
        let mut spec = RequestSpec::get(url);
        spec.headers.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static(if request.include_fragments {
                "application/vnd.github.v3.text-match+json"
            } else {
                "application/vnd.github+json"
            }),
        );
        Ok(spec)
    }

    pub async fn search_repositories(
        &self,
        request: &RepositorySearchRequest,
        context: &RequestContext,
    ) -> Result<RepositorySearchPage, ProviderError> {
        let query = canonical_terms(&request.query);
        let spec = |page: usize, per_page: usize| -> Result<RequestSpec, ProviderError> {
            let mut url = self.endpoint().rest(&["search", "repositories"])?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs
                    .append_pair("q", &query)
                    .append_pair("page", &page.to_string())
                    .append_pair("per_page", &per_page.to_string());
                // The wire `sort` is `field:direction`; the API takes two params.
                if let Some((field, order)) =
                    request.sort.as_deref().and_then(|s| s.split_once(':'))
                {
                    pairs.append_pair("sort", field).append_pair("order", order);
                }
            }
            let mut spec = RequestSpec::get(url);
            spec.headers.insert(
                reqwest::header::ACCEPT,
                reqwest::header::HeaderValue::from_static("application/vnd.github.v3+json"),
            );
            Ok(spec)
        };
        let (mut page, withheld): (RepositorySearchPage, _) = self
            .read_search_page(
                spec,
                request.page,
                request.per_page,
                context,
                "invalid GitHub repository search response",
            )
            .await?;
        page.sso_partial_organizations = withheld;
        Ok(page)
    }
}
