//! The GitHub credential one dispatched batch selected and used, for saved-response access.
use octocode_github::{Partition, ProviderEvidence, RequestContext, ResolvedCredential};
use octocode_providers::github::CallSelection;

/// Request-owned GitHub access of one call, never shared with another call:
/// the credential its rows send, resolved once, and the identities that may
/// have read something. A request that could not be prepared, or whose token
/// GitHub refused before it answered anything, read nothing. Two identities
/// in one call cannot authorize saved pages.
pub(in crate::runtime) struct ResponseAccess {
    /// When the call began, in milliseconds since the Unix epoch.
    started_ms: u64,
    /// The requests each identity sent, less the ones it read nothing with.
    used: std::sync::Mutex<std::collections::BTreeMap<String, usize>>,
    selection: CallSelection,
    /// The provider evidence the continuation this call resumes owns, and
    /// the digest it is retained under.
    resumed: Option<(String, std::sync::Arc<ProviderEvidence>)>,
    /// What the call's rows observed, for the continuations it issues.
    observed: std::sync::Mutex<ProviderEvidence>,
    /// When the call's client-side waits must have ended, for a call whose
    /// caller set no deadline ([`Self::bound_waits`]).
    wait_bound: Option<std::time::Instant>,
}

impl Default for ResponseAccess {
    /// A call that begins now.
    fn default() -> Self {
        Self {
            started_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| {
                    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                }),
            used: std::sync::Mutex::default(),
            selection: CallSelection::default(),
            resumed: None,
            observed: std::sync::Mutex::default(),
            wait_bound: None,
        }
    }
}

impl ResponseAccess {
    /// Whether an answer observed at `observed_ms` predates this call (or
    /// came in the millisecond it began): an
    /// older observation, which a row reusing it discloses (`observedAt`).
    /// An answer one of this call's own rows observed is as fresh as the
    /// call.
    pub(super) fn predates(&self, observed_ms: u64) -> bool {
        observed_ms <= self.started_ms
    }

    /// A call resuming a continuation that owns `evidence`, retained under
    /// `digest`.
    pub(in crate::runtime) fn resuming(
        digest: String,
        evidence: std::sync::Arc<ProviderEvidence>,
    ) -> Self {
        Self {
            resumed: Some((digest, evidence)),
            ..Self::default()
        }
    }

    /// End the call's client-side GitHub waits at `bound` (the channel's
    /// reply budget from the call's start, so every row of a batch answers
    /// by the same instant); `None` leaves them to the request's deadline.
    pub(in crate::runtime) fn bound_waits(&mut self, bound: Option<std::time::Instant>) {
        self.wait_bound = bound;
    }

    /// `request` under this call's wait bound, unless the caller set a
    /// `deadline` of its own: that deadline is the caller's word on how long
    /// it listens, and it alone bounds the waits then.
    pub(super) fn bounded(
        &self,
        request: RequestContext,
        deadline: Option<std::time::Instant>,
    ) -> RequestContext {
        match (self.wait_bound, deadline) {
            (Some(bound), None) => request.with_wait_bound(bound),
            _ => request,
        }
    }

    /// `request` resumes this call's evidence, if it has any.
    pub(super) fn resume(&self, request: RequestContext) -> RequestContext {
        match &self.resumed {
            Some((_, evidence)) => request.resuming(evidence.clone()),
            None => request,
        }
    }

    /// Keep what one row's request observed: a request two rows sent keeps
    /// its first answer.
    pub(super) fn collect(&self, request: &RequestContext) {
        let row = request.evidence();
        let mut observed = self
            .observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for answer in row.answers {
            if observed
                .answers
                .iter()
                .all(|kept| kept.request != answer.request)
            {
                observed.answers.push(answer);
            }
        }
        for (name, value) in row.notes {
            observed.notes.entry(name).or_insert(value);
        }
    }

    /// Everything the call's rows observed.
    pub(in crate::runtime) fn observed(&self) -> ProviderEvidence {
        self.observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The digest the call's evidence is already retained under: its rows
    /// observed exactly what it resumed (a later page of one walk), so the
    /// continuations it issues own that retained evidence as it stands.
    pub(in crate::runtime) fn retained_digest(&self) -> Option<&str> {
        let (digest, resumed) = self.resumed.as_ref()?;
        let observed = self
            .observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (*observed == **resumed).then_some(digest.as_str())
    }

    pub(super) fn selection(&self) -> &CallSelection {
        &self.selection
    }

    fn used(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, usize>> {
        self.used
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `request` is about to read as its identity.
    pub(super) fn observe(&self, host: &str, request: &RequestContext) {
        *self.used().entry(identity_of(host, request)).or_default() += 1;
    }

    /// GitHub refused the token of `request`, which is over. One that got no
    /// answer before the refusal read nothing as its identity. Said once per
    /// request.
    pub(super) fn refused(&self, host: &str, request: &RequestContext) {
        if !request.evidence().is_empty() {
            return;
        }
        let (mut used, identity) = (self.used(), identity_of(host, request));
        if let Some(sent) = used.get_mut(&identity) {
            *sent -= 1;
            if *sent == 0 {
                used.remove(&identity);
            }
        }
    }

    /// The one identity that read what this call answers (`None`: nothing
    /// was read of GitHub), or an error when two did.
    pub(in crate::runtime) fn identity(&self) -> Result<Option<String>, ()> {
        let used = self.used();
        if used.len() > 1 {
            return Err(());
        }
        Ok(used.keys().next().cloned())
    }
}

fn identity_of(host: &str, request: &RequestContext) -> String {
    Partition::new(
        host,
        request
            .resolved_credential()
            .map(ResolvedCredential::secret),
    )
    .identity()
    .to_owned()
}

#[cfg(test)]
mod tests;
