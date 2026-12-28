//! Request-owned dedupe: identical evaluations inside one request send one
//! provider request and every asker receives its answer. An [`Evaluations`]
//! lives for one request and is dropped with it; what outlives the request is
//! the evaluator's [`reuse`](super::reuse) of finished answers, which the
//! first asker of an identity consults before sending.
//!
//! Identity is the exact provider request payload ([`ClassificationProvider::build`](octocode_providers::classification::ClassificationProvider::build)
//! over state, every question, resolved model and assets) plus the long-context
//! window, grouping mode and number of required questions. Spend is counted once:
//! the asker that sent the request keeps the evaluation's provider calls; every
//! other asker receives the same answer, tokens and model but zero provider
//! calls, so summing askers' outcomes never double-counts. A packed request
//! (several units' questions over one state, sent once) is shared the same
//! way under an identity of its own ([`Evaluator::evaluate_group_once`]).
use super::{ClassificationError, EvaluationInput, Evaluator, Judged, QuestionOutcomes};
use octocode_io::budget::RequestBudget;
use octocode_providers::classification::gate::GateLease;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::OnceCell;

/// An evaluation's identity: the hash of its exact provider request.
pub type Identity = [u8; 32];

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Single,
    Packed,
}

/// A successful evaluation owns one copy of the answers, shared by the
/// request and the evaluator. Only failures need separate per-cell results.
enum Shared {
    Complete(Arc<Judged>, Option<std::time::Duration>),
    Incomplete(Box<QuestionOutcomes>),
}

#[derive(Default)]
pub struct Evaluations {
    slots: Mutex<HashMap<Identity, Arc<OnceCell<Shared>>>>,
}

impl Evaluations {
    fn slot(&self, identity: Identity) -> Arc<OnceCell<Shared>> {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(identity)
            .or_default()
            .clone()
    }
}

impl Shared {
    /// A twin in this request retains the receipt for spend settlement.
    /// An answer from a previous request has no billable receipt.
    fn for_asker(&self, first: bool) -> Result<Judged, Box<QuestionOutcomes>> {
        match self {
            Self::Complete(value, age) => {
                let mut judged = Judged::clone(value);
                if let Some(age) = age {
                    judged.take_receipt();
                    judged.reused_after = Some(*age);
                } else if !first {
                    judged.provider_calls = 0;
                    judged.known_usage_calls = 0;
                }
                Ok(judged)
            }
            Self::Incomplete(partial) => {
                let mut copy = partial.clone();
                if !first {
                    for error in copy
                        .answers
                        .iter_mut()
                        .filter_map(|cell| cell.as_mut().err())
                        .chain(copy.complete.as_mut().err())
                    {
                        error.provider_calls = 0;
                    }
                }
                Err(copy)
            }
        }
    }
}

impl Evaluator {
    /// Share work within this request even when cross-call reuse is disabled.
    async fn once(
        &self,
        mode: Mode,
        evaluations: &Evaluations,
        input: EvaluationInput<'_>,
        model: Option<&str>,
        budget: &RequestBudget,
        gate: &GateLease,
    ) -> (Result<Judged, Box<QuestionOutcomes>>, Option<Identity>) {
        let identity = self.identity_of(input, model, mode);
        let slot = identity
            .map(|key| evaluations.slot(key))
            .unwrap_or_default();
        let mut first = false;
        let shared = slot
            .get_or_init(|| async {
                first = true;
                let key = identity.filter(|_| !octocode_io::memo::is_cache_bypassed());
                if let Some((judged, age)) = key.and_then(|key| self.reuse.get(mode, &key)) {
                    self.count_reused();
                    return Shared::Complete(judged, Some(age));
                }
                let result = match mode {
                    Mode::Single => self.evaluate_questions(input, model, budget, gate).await,
                    Mode::Packed => self.evaluate_group(input, model, budget, gate).await,
                };
                let Ok(judged) = result.complete else {
                    // Ordinary callers only consume the aggregate failure. A
                    // packed caller also needs the successful sibling cells.
                    let partial = match mode {
                        Mode::Single => QuestionOutcomes::from_complete(result.complete, 0),
                        Mode::Packed => result,
                    };
                    return Shared::Incomplete(Box::new(partial));
                };
                let judged = Arc::new(judged);
                if let Some(key) = key {
                    self.reuse.keep(mode, key, &judged);
                }
                Shared::Complete(judged, None)
            })
            .await;
        (shared.for_asker(first), identity)
    }

    /// [`Evaluator::evaluate_prepared`], sharing one provider request among
    /// identical evaluations of `evaluations`' request.
    /// The outcome comes with the evaluation's identity (`None` when it has
    /// none to share), so a caller holding every asker can settle which one
    /// carries the spend.
    pub async fn evaluate_once(
        &self,
        evaluations: &Evaluations,
        input: EvaluationInput<'_>,
        model: Option<&str>,
        budget: &RequestBudget,
        gate: &GateLease,
    ) -> (Result<Judged, ClassificationError>, Option<Identity>) {
        let (result, identity) = self
            .once(Mode::Single, evaluations, input, model, budget, gate)
            .await;
        (result.or_else(|failure| failure.complete), identity)
    }

    /// [`Evaluator::evaluate_group`], sharing one provider request among
    /// identical packed requests of `evaluations`' request, with the packed
    /// request's identity (`None`: it has none to share).
    pub(crate) async fn evaluate_group_once(
        &self,
        evaluations: &Evaluations,
        input: EvaluationInput<'_>,
        model: Option<&str>,
        budget: &RequestBudget,
        gate: &GateLease,
    ) -> (QuestionOutcomes, Option<Identity>) {
        let (result, identity) = self
            .once(Mode::Packed, evaluations, input, model, budget, gate)
            .await;
        let outcomes = match result {
            Ok(judged) => QuestionOutcomes::from_complete(Ok(judged), input.asked().len()),
            Err(partial) => *partial,
        };
        (outcomes, identity)
    }

    /// The identity of the request `input` is, `packed` when it is sent
    /// once and never split ([`Evaluator::evaluate_group`]).
    fn identity_of(
        &self,
        input: EvaluationInput<'_>,
        model: Option<&str>,
        mode: Mode,
    ) -> Option<Identity> {
        if input.questions.is_empty() {
            return None;
        }
        let request = self.provider.build(
            input.state,
            input.questions,
            model.unwrap_or(&self.model),
            input.assets.cloned(),
        );
        let mut hasher = octocode_engine::digest::HashWriter::default();
        if matches!(mode, Mode::Packed) {
            hasher.update(*b"packed");
        }
        hasher.update([input.long_context as u8]);
        hasher.update(input.asked().len().to_le_bytes());
        serde_json::to_writer(&mut hasher, &request).ok()?;
        Some(hasher.finalize())
    }
}
