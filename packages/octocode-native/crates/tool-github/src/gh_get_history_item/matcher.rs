use octocode_contract_types::LocalFetchQuery;
use octocode_github::{ProviderError, ProviderErrorKind};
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
        let local = serde_json::from_value(
            serde_json::json!({"path":"history.patch","matchString":terms,"caseMode":case_mode,"regexEngine":regex_engine}),
        )?;
        // A pattern the engine rejects is the row's validation error, named
        // with the field and the engine's reason ([`Self::result`]).
        let failure = octocode_tools_shared::source_view::match_spans(&local, "")
            .err()
            .map(|error| format!("Invalid `matchString`: {}", error.detail));
        Ok(Some(Arc::new(Self {
            query: local,
            failure: Mutex::new(failure),
            fallback: !super::gh_get_history_item_query::regex_engine_named(query),
            disclosed: Mutex::new(Vec::new()),
        })))
    }
    pub(super) fn matches(&self, text: &str) -> bool {
        match octocode_tools_shared::source_view::match_spans(&self.query, text) {
            Ok(found) if !found.truncated => !found.spans.is_empty() || self.reads_as_regex(text),
            result => {
                let message = match result {
                    Err(error) => error.detail,
                    Ok(_) => "History matching reached the regex match limit; this result is incomplete. Narrow the file scope.".to_owned(),
                };
                *self
                    .failure
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(message);
                false
            }
        }
    }
    /// Whether `text` holds an entry only as a regex, the way a file read
    /// widens a literal read; the reading is disclosed ([`Self::warnings`]).
    fn reads_as_regex(&self, text: &str) -> bool {
        if !self.fallback {
            return false;
        }
        let Some((_, warning)) =
            octocode_tools_shared::source_view::regex_reading(&self.query, text)
        else {
            return false;
        };
        let mut said = self
            .disclosed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !said.contains(&warning) {
            said.push(warning);
        }
        true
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
