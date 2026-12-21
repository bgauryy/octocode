use octocode_contract_types::LocalFetchQuery;
use octocode_github::{ProviderError, ProviderErrorKind};
use octocode_tools_shared::source_view::types::RegexSpans;
use std::sync::{Arc, Mutex};

/// The fields that shape a `matchString` read and only apply with it: a
/// derived query that drops the literal drops all of them.
pub(super) const MATCH_KEYS: [&str; 4] = ["matchString", "contextLines", "regexEngine", "caseMode"];

#[derive(Debug)]
pub(super) struct Matcher {
    query: LocalFetchQuery,
    failure: Mutex<Option<String>>,
    /// `regexEngine` was not named: text that holds no entry as text may read
    /// it as a regex.
    fallback: bool,
    /// What each regex reading said, once.
    disclosed: Mutex<Vec<String>>,
}
impl Matcher {
    pub(super) fn of(
        query: &octocode_contract_types::GhGetHistoryItemQuery,
    ) -> Result<Option<Arc<Self>>, serde_json::Error> {
        let Some(terms) = super::gh_get_history_item_query::match_strings(query) else {
            return Ok(None);
        };
        let Some((case_mode, regex_engine)) =
            super::gh_get_history_item_query::match_options(query)
        else {
            return Ok(None);
        };
        let (local, failure) =
            crate::gh_shared::history::text_query(terms, case_mode, regex_engine)?;
        Ok(Some(Arc::new(Self {
            query: local,
            failure: Mutex::new(failure),
            fallback: !super::gh_get_history_item_query::regex_engine_named(query),
            disclosed: Mutex::new(Vec::new()),
        })))
    }
    pub(super) fn matches(&self, text: &str) -> bool {
        self.scan(&self.query, text)
            .is_some_and(|found| !found.spans.is_empty() || self.regex_reading(text).is_some())
    }

    /// Select against the whole text once so a literal hit anywhere prevents
    /// an implicit regex reading in an unrelated part of the same patch.
    pub(super) fn spans(&self, text: &str) -> Option<RegexSpans> {
        let found = self.scan(&self.query, text)?;
        if found.spans.is_empty()
            && let Some(query) = self.regex_reading(text)
        {
            return self.scan(&query, text);
        }
        Some(found)
    }

    fn scan(&self, query: &LocalFetchQuery, text: &str) -> Option<RegexSpans> {
        match octocode_tools_shared::source_view::match_spans(query, text) {
            Ok(found) if !found.truncated => Some(found),
            result => {
                let message = match result {
                    Err(error) => error.detail,
                    Ok(_) => "History matching reached the regex match limit; this result is incomplete. Narrow the file scope.".to_owned(),
                };
                *self
                    .failure
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(message);
                None
            }
        }
    }
    /// The widened query when `text` holds an entry only as a regex, the way a file read
    /// widens a literal read; the reading is disclosed ([`Self::warnings`]).
    fn regex_reading(&self, text: &str) -> Option<LocalFetchQuery> {
        if !self.fallback {
            return None;
        }
        let (query, warning) =
            octocode_tools_shared::source_view::regex_reading(&self.query, text)?;
        let mut said = self
            .disclosed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !said.contains(&warning) {
            said.push(warning);
        }
        Some(query)
    }
    /// The disclosures of every regex reading so far.
    pub(super) fn warnings(&self) -> Vec<String> {
        self.disclosed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    pub(super) fn result(&self) -> Result<(), ProviderError> {
        match &*self
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            Some(message) => Err(ProviderError::new(
                ProviderErrorKind::Validation,
                message.clone(),
            )),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
