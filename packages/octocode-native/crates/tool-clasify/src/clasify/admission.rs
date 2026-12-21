//! Admission rules for clasify rows that the row schema cannot express:
//! a source reader this runtime does not enable, and a plan whose requests
//! pass what the row bounds ([`admit`]).
use serde_json::Value;

/// The reader a row's source needs: its tool, or localFetch for a URL (its
/// capture is read back through localFetch).
fn source_reader(source: &Value) -> &str {
    source
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or(octocode_runtime_base::id::ToolId::LocalFetch.as_str())
}

/// One issue for a row whose source reader this runtime does not enable.
/// MCP rejects the same input through its availability-scoped schema.
pub fn unavailable_source_issues(
    query: &Value,
    prefix: &[String],
    availability: &octocode_runtime_base::execution::availability::ToolAvailability,
) -> Vec<octocode_runtime_base::contracts::ValidationIssue> {
    let mut sources = Vec::new();
    if let Some(source) = query.get("source") {
        sources.push((source, vec!["source".to_owned()]));
    }
    if let Some(resources) = query["resources"].as_object() {
        for (key, source) in resources {
            sources.push((source, vec!["resources".into(), key.clone()]));
        }
    }
    if let Some(assets) = query["assets"].as_object() {
        for (key, asset) in assets {
            sources.push((
                &asset["source"],
                vec!["assets".into(), key.clone(), "source".into()],
            ));
        }
    }
    sources.into_iter().filter_map(|(source, suffix)| {
    let reader = source_reader(source);
    if availability.is_available(reader) { return None; }
    let reason = availability
        .get(reader)
        .map_or_else(|| "no such tool.".to_owned(), octocode_runtime_base::execution::availability::Availability::reason_text);
    let mut path = prefix.to_vec();
    path.extend(suffix);
    Some(octocode_runtime_base::contracts::ValidationIssue {
        rule_id: "availability.clasify-source-reader".into(),
        path,
        message: format!(
            "This source reads through {reader}, which is disabled in this runtime: {reason} Supply the data as content instead."
        ),
        schema: None,
        received: None,
    })
    }).collect()
}

/// What a refused source field would have narrowed, said beside the
/// refusal: a clasify source (`source`, or a `resources` entry) of a file
/// reader takes the file and its `ranges` only, so a field its reader takes
/// to select lines (`matchString`, `contextLines`, …) is refused, and the
/// example that drops it judges the whole file instead, at the whole file's
/// price (D5, 2026-12-16: a 14,515-character `matchString` read scouted
/// without it became 21 requests and 83k billed tokens). One issue per
/// source, naming its fields, after the unknown-field issues `issues` hold
/// for the row `row` (`prefix`: its place in the request, which an issue's
/// path may lead with), at the path those issues name the source query by.
pub fn widened_source_issues(
    row: &Value,
    prefix: &[String],
    issues: &[octocode_runtime_base::contracts::ValidationIssue],
) -> Vec<octocode_runtime_base::contracts::ValidationIssue> {
    use octocode_runtime_base::id::ToolId;
    let mut sources: Vec<(Vec<String>, String, Vec<String>)> = Vec::new();
    for issue in issues
        .iter()
        .filter(|issue| issue.rule_id == "schema.unknown-field")
    {
        // A row's issue names its field below the row, or below the request.
        let rest = issue
            .path
            .strip_prefix(prefix)
            .unwrap_or(issue.path.as_slice());
        let (source, field) = match rest {
            [held, query, field] if held == "source" && query == "query" => (&row["source"], field),
            [held, key, query, field] if held == "resources" && query == "query" => {
                (&row["resources"][key.as_str()], field)
            }
            _ => continue,
        };
        let Some(tool) = source["tool"].as_str() else {
            continue;
        };
        let reads = ToolId::from_name(tool).is_some_and(|id| {
            matches!(id, ToolId::LocalFetch | ToolId::GhGetFileContent)
                && octocode_runtime_base::contracts::query_declares(id, field)
        });
        if !reads {
            continue;
        }
        let place = issue.path[..issue.path.len() - 1].to_vec();
        match sources.iter_mut().find(|(at, _, _)| *at == place) {
            Some((_, _, fields)) => fields.push(field.clone()),
            None => sources.push((place, tool.to_owned(), vec![field.clone()])),
        }
    }
    sources
        .into_iter()
        .map(|(path, tool, fields)| {
            let named = fields
                .iter()
                .map(|field| format!("'{field}'"))
                .collect::<Vec<_>>()
                .join(", ");
            let it = if fields.len() == 1 {
                "it selects"
            } else {
                "they select"
            };
            octocode_runtime_base::contracts::ValidationIssue {
                // A note on the unknown-field issues beside it: the
                // example repairs only those, so it keeps the caller's own
                // file, ref and questions.
                rule_id: format!(
                    "{}clasify-source-scope",
                    octocode_runtime_base::contracts::NOTE_RULE_PREFIX
                ),
                path,
                message: format!(
                    "{tool} reads {named}, but a clasify source takes only the file and its ranges: dropped, the source is the whole file, so every part of the file is judged and billed (requests and input tokens grow with the file, not with what {it}) and next.read opens every yes part. To judge only what that read returns, read it with {tool} first and send the lines it returns as source.query.ranges; with maxRequests: 1 a row states its price before anything is billed."
                ),
                schema: None,
                received: None,
            }
        })
        .collect()
}

/// A section plan is frozen for its later batches and its pinned reads.
/// Refuse it before capture and billing when the host keeps nothing for a
/// later call. A source evaluation answers in one call and offers a fresh
/// read instead ([`crate::source_capture::fresh_read`]).
pub(super) fn unretainable_source(row: &super::Row, can_resume: bool) -> Option<super::RowOutcome> {
    use super::{Input, RowOutcome};
    pub(crate) use crate::judgment::ClassificationError;
    use octocode_contract_types::ErrorCode;

    if can_resume || !matches!(row.input, Input::Sections(_)) {
        return None;
    }
    Some(RowOutcome::Judgment {
        judged: Err(ClassificationError::new(
            ErrorCode::ClassificationContextUnavailable,
            "This runtime keeps nothing for a later call, so it cannot hold a section plan for its next batch or its pinned reads; no source was read and no classification provider was called.",
            "Section plans across CLI calls need storage.mode persistent, or one running MCP server; operation:\"evaluate\" with this source answers here.",
        )),
        captured: None,
        assets: None,
        identity: None,
        price: None,
    })
}

/// A row's requests, planned before any is sent: its first round, every
/// request its refusals, splits and re-asks can add (transient retries
/// aside), and whether that bound holds (`false`: a capped source the last
/// window may refuse, whose sections may follow within its cap); the units
/// it judges and the input tokens its first round costs at most.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub first: u64,
    pub at_most: u64,
    pub bounded: bool,
    pub units: usize,
    pub tokens: u64,
    /// The provider's request window `tokens` was priced in, when they are a
    /// price (`None`: an unpriced plan): what one named request may cost.
    pub window: Option<u64>,
    /// What sized and priced the plan, for a refusal to state (`None`: an
    /// unpriced plan).
    pub basis: Option<crate::judgment::PlanBasis>,
}

impl Plan {
    /// Whether the first round costs no more input tokens than the `named`
    /// requests an unset row may send could: one window each. Only a bounded,
    /// priced plan states a cost to compare.
    fn within_named_spend(&self, named: u64) -> bool {
        self.bounded
            && self
                .window
                .is_some_and(|window| self.tokens <= named.saturating_mul(window))
    }
}

/// How a planned row runs: under its cap (`None`: an unbounded plan, which
/// states no ceiling), at its price.
pub(super) struct Admitted {
    pub cap: Option<crate::judgment::RequestCap>,
    pub price: super::reply::Price,
}

/// Admit `plan` before anything is sent. With `maxRequests` (`max_requests`), the row runs
/// when its first round fits the cap and is held to it: re-asks, splits and
/// the `retries` it shares take only what the first round leaves, and what
/// the cap leaves unanswered is offered again at its price. Without it, the
/// row runs when its first round sends no more requests than the `named`
/// sources, resources and items it names, or costs no more input tokens than
/// those could ([`Plan::within_named_spend`]), held to its own ceiling:
/// requests its own expansion adds (a tool's rows, a glob's matches, each hit
/// alone) past that spend are a price nobody accepted. Either way a plan past
/// its bound sends nothing and states its price, with its whole ceiling for
/// `next.confirm`.
pub(super) fn admit(
    max_requests: Option<u64>,
    plan: Plan,
    named: u64,
    retries: u64,
) -> Result<Admitted, Box<super::reply::OverBudget>> {
    use crate::judgment::RequestCap;
    let over = |limit| {
        Box::new(super::reply::OverBudget {
            units: plan.units,
            price: super::reply::Price {
                planned: plan.first,
                ceiling: Some(RequestCap::ceiling(plan.at_most, retries)),
                room: retries,
                tokens: Some(plan.tokens),
            },
            limit,
            room: retries,
            spent: 0,
            basis: plan.basis,
            learned: 0,
        })
    };
    match max_requests {
        Some(max) if plan.first > max => Err(over(super::reply::Limit::Max(max))),
        Some(max) => Ok(within(max, plan, retries)),
        None if plan.first > named && !plan.within_named_spend(named) => {
            Err(over(super::reply::Limit::Named(named)))
        }
        None => Ok(own_ceiling(plan, retries)),
    }
}

/// A row of `plan` held to `max`: its requests past the first round and the
/// `retries` it shares take only what the cap leaves, so its stated ceiling
/// never passes it. An unbounded plan (a source that may be judged in
/// sections) keeps the whole cap for them.
pub(super) fn within(max: u64, plan: Plan, retries: u64) -> Admitted {
    use crate::judgment::RequestCap;
    let at_most = if plan.bounded {
        plan.at_most.min(max)
    } else {
        max
    };
    let room = retries.min(max - at_most);
    Admitted {
        cap: Some(RequestCap::held(at_most, room)),
        price: super::reply::Price {
            planned: plan.first,
            ceiling: Some(RequestCap::ceiling(at_most, room)),
            room,
            tokens: Some(plan.tokens),
        },
    }
}

/// An uncapped row of `plan` held to its own ceiling, its stated windows'
/// ([`crate::judgment::RequestCap::implicit`]); an unbounded
/// one states none and has none.
pub(super) fn own_ceiling(plan: Plan, retries: u64) -> Admitted {
    use crate::judgment::RequestCap;
    Admitted {
        cap: plan
            .bounded
            .then(|| RequestCap::implicit(plan.at_most, retries)),
        price: super::reply::Price {
            planned: plan.first,
            ceiling: plan
                .bounded
                .then(|| RequestCap::ceiling(plan.at_most, retries)),
            room: retries,
            tokens: plan.bounded.then_some(plan.tokens),
        },
    }
}
