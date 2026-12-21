//! The `package` row: the public registry confirms a package, then the source
//! lists what it knows. Nothing reaches the source that the registry did not
//! confirm, and a failure at either step reads as not checked, never as clean.
use super::Net;
use super::answer;
use super::dispute;
use super::ecosystem::{self, Ecosystem};
use super::global;
use super::record::SecurityAdvisory;
use super::repository_name::{self, Settled, Unmatched};
use super::source::{Confirmed, SourceResult, Target, View, ask_all, into_row, names_release};
use super::summary;
use super::trust::{self, Registered, Trust};
use super::update::{self, Latest};
use super::upgrade;
use crate::artifact::query::artifact_type;
use crate::artifact::{
    ArtifactError, ArtifactItem, ArtifactProviderContext, ArtifactProviderPage, Pin, VersionSpec,
    exact_pins, execute_artifact, lookalike, lookup_text, order_of, spec_of,
};
use octocode_contract_types::{ArtifactSearchQuery, ErrorCode, SecurityCheckView};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::paging::{self, PartialReason};
use octocode_runtime_base::response::result::Continuation;
use serde_json::{Map, Value, json};

/// A package row's coordinates, wherever they came from.
pub(super) struct Package<'a> {
    pub ecosystem: Ecosystem,
    pub name: &'a str,
    pub version: Option<&'a str>,
    /// A distribution release; refused on any other ecosystem.
    pub release: Option<&'a str>,
    /// The source's token: this row continues a walk the registry confirmed.
    pub resume: Option<&'a str>,
    /// How much of the finished row the answer states.
    pub view: SecurityCheckView,
}

/// What the registry said beyond the target itself.
#[derive(Default)]
struct Notes {
    /// The requested version is not on the registry.
    absent: Option<ArtifactError>,
    /// OSV, asked at the version `absent` names, lists it as affected, so the
    /// row answers ([`ask_unlisted`]).
    unlisted: bool,
    /// OSV, asked at the version `absent` names, lists none of the package's
    /// advisories at it.
    unlisted_clear: bool,
    /// The public registry does not list the name (removed, as for malware,
    /// or never published): the name and version went to OSV as given, and
    /// with no advisory there the row is the failed lookup ([`not_on_registry`]).
    unregistered_name: Option<octocode_contract_types::ArtifactType>,
    prerelease_warning: Option<String>,
    /// Runtime dependencies the confirmed version pins to one exact version:
    /// the advisories filed against them are not this package's.
    pinned: Vec<Pin>,
    /// No registry reads this ecosystem: the name and version went to OSV as given.
    unconfirmed: bool,
    /// No source has the name, so the empty answer is none about it.
    unmatched: Option<Unmatched>,
    /// The repository asked, when GitHub redirects it to the one checked.
    redirected_from: Option<String>,
    /// What the registry states of the confirmed version, for the trust read.
    registered: Option<Registered>,
    /// The confirmed version's release date and the registry's latest stable.
    current_published_at: Option<String>,
    latest: Option<Latest>,
    /// The registry still to ask for its latest stable release: the confirmed
    /// version was pinned, so it says nothing of the latest.
    latest_lookup: Option<octocode_contract_types::ArtifactType>,
    /// Why the latest release is unknown, when the registry read failed.
    latest_unread: Option<Unread>,
    /// The trust read, once made.
    trust: Option<Trust>,
    /// Why the last page of a resumed walk could not read the source
    /// repository's advisories: the registry read that names it failed.
    repository_unread: Option<Unread>,
    /// A source lists the package in the release asked, so a version with no
    /// record there is a finding and not an unnamed release.
    release_named: bool,
}

/// A registry read that failed once the version was confirmed: the row names
/// the registry as a failed source and is partial, never silently complete.
struct Unread {
    code: ErrorCode,
    why: String,
}

/// Adds the failed registry to `sources[]` and marks the row partial.
fn registry_failed(data: &mut Value, unread: &Unread) {
    let source = json!({
        "source": "registry", "status": "failed",
        "errorCode": unread.code, "why": unread.why,
    });
    match data["sources"].as_array_mut() {
        Some(sources) => sources.push(source),
        None => data["sources"] = json!([source]),
    }
    super::source::source_failed(data, std::slice::from_ref(&unread.why));
}

/// The row's target: confirmed by the registry, or, for a resumed walk, the
/// one its first page confirmed.
async fn target_of(
    package: &Package<'_>,
    net: &Net<'_>,
) -> Result<(Confirmed, Notes), ArtifactError> {
    match package.resume {
        Some(token) => Ok((
            Confirmed {
                ecosystem: package.ecosystem,
                name: package.name.to_owned(),
                version: match registry_kind(package) {
                    // The version the registry answered the first page with.
                    Some(_) => package
                        .version
                        .filter(|version| !ecosystem::names_branch(package.ecosystem, version))
                        .map(str::to_owned),
                    None => one_version(package),
                },
                resume: Some(token.to_owned()),
                release: package.release.map(str::to_owned),
                import: None,
                path: None,
            },
            Notes {
                unconfirmed: ecosystem::registry(package.ecosystem)?.is_none(),
                ..Notes::default()
            },
        )),
        None => confirm(package, net).await,
    }
}

/// GitHub's database read beside OSV for the version first confirmed: what
/// [`global::read`] depends on, to tell whether that read still answers.
struct EarlyGlobal {
    name: String,
    version: Option<String>,
    release: Option<String>,
}

impl EarlyGlobal {
    /// Asked on a first page whose version is confirmed and that names no
    /// distribution release ([`global::read`] answers nothing otherwise).
    fn asked(confirmed: &Confirmed, resumed: bool) -> Option<Self> {
        (!resumed && confirmed.version.is_some() && confirmed.release.is_none()).then(|| Self {
            name: confirmed.name.clone(),
            version: confirmed.version.clone(),
            release: confirmed.release.clone(),
        })
    }

    /// Whether the early read answers for the row's target: still the one
    /// it asked about. An unlisted version resolved to another moved it, so
    /// the read is made again for the target the row states.
    fn answers(&self, confirmed: &Confirmed) -> bool {
        self.name == confirmed.name
            && self.version == confirmed.version
            && self.release == confirmed.release
    }
}

pub(super) async fn run(asked: &Package<'_>, net: &Net<'_>) -> Result<Value, ArtifactError> {
    ecosystem::check_release(asked.ecosystem, asked.release)?;
    let named = repository_name::named(asked.ecosystem, asked.name, asked.version)?;
    let package = &Package {
        name: &named.name,
        version: named.version.as_deref(),
        ..*asked
    };
    let (mut confirmed, mut notes) = target_of(package, net).await?;
    confirmed.path.clone_from(&named.path);
    let resumed = package.resume.is_some();
    // GitHub's read of the source repository and the registry's latest release
    // do not depend on OSV's answer.
    let registered = notes.registered.take();
    // npm's security placeholder names npm's holding repository, not the
    // package's source: no repository trust is read for it, and the row
    // says why.
    let placeholder = crate::artifact::npm_placeholder(
        &confirmed.ecosystem.to_string(),
        confirmed.version.as_deref(),
    )
    .filter(|_| registered.is_some())
    .map(str::to_owned);
    let target = Target::Package(confirmed.clone());
    let lookup = notes.latest_lookup.take();
    // Names one edit away are counted for a name the registry confirmed, on
    // the first page, as its trust is read.
    let near_kind = registered
        .as_ref()
        .and_then(|_| ecosystem::registry(package.ecosystem).ok().flatten())
        .or(notes.unregistered_name);
    // GitHub's database at the confirmed version is read beside OSV, on a
    // first page that names no distribution release: it needs only the
    // version, and stands when OSV's walk turns out whole and the version
    // stays the one confirmed ([`EarlyGlobal::answers`]).
    let early_global = EarlyGlobal::asked(&confirmed, resumed);
    let ((results, early_read), (trust, early_card), latest, near) = tokio::join!(
        async {
            tokio::join!(ask_all(&target, net), async {
                match &early_global {
                    Some(_) => global::read(&confirmed, net).await,
                    None => None,
                }
            })
        },
        async {
            match registered {
                Some(registered) if placeholder.is_none() => {
                    let trust = trust::read(registered, &confirmed, net).await;
                    // A repository GitHub has is not followed elsewhere
                    // ([`Trust::follow`]): its Scorecard is read now, beside OSV.
                    let card = match (trust.repository_missing(), trust.scorecard_of()) {
                        (false, Some(facts)) => Some(super::scorecard::read(&facts, net).await),
                        _ => None,
                    };
                    (Some(trust), card)
                }
                _ => (None, None),
            }
        },
        async {
            match lookup {
                Some(kind) => Some(read_latest(package, kind, net).await),
                None => None,
            }
        },
        async {
            match near_kind {
                Some(kind) => lookalike::near_names(kind, &confirmed.name, &context(net)).await,
                None => None,
            }
        }
    );
    // OSV did not answer the first page: the registry's facts and GitHub's,
    // read beside it, still stand, as the advisory operation keeps GitHub's
    // record. A resumed page has none of its own, so it stays an error.
    let (results, osv_failed) = match results {
        Ok(results) => (results, None),
        Err(error) if !resumed => (Vec::new(), Some(error)),
        Err(error) => return Err(error),
    };
    if let Some(kind) = notes.unregistered_name {
        unregistered_answer(kind, package, &results, osv_failed.as_ref(), near.as_ref())?;
    }
    let (confirmed, results) = match osv_failed {
        None => ask_unlisted(package, confirmed, &mut notes, results, net).await,
        Some(_) => (confirmed, results),
    };
    let needs_release = ecosystem::needs_release(package.ecosystem)?;
    // An empty answer about a name no registry confirmed stands only once a
    // source is known to have the name. A distribution release answers for
    // its own ([`release_named`]), and a version asked with none is not
    // evaluated at all.
    let unsettled = osv_failed.is_none()
        && notes.unconfirmed
        && confirmed.release.is_none()
        && !(needs_release && confirmed.version.is_some())
        && results
            .iter()
            .all(|result| result.resume.is_none() && result.advisories.is_empty())
        && !early_read.as_ref().is_some_and(global::Global::lists_name);
    let (confirmed, results, osv_failed) = if unsettled {
        match settled(confirmed.clone(), results, &mut notes, net).await {
            Ok((confirmed, results)) => (confirmed, results, None),
            // OSV failed after its empty first answer: it did not answer.
            Err(error) if !resumed && error.code != ErrorCode::NotFound => {
                (confirmed, Vec::new(), Some(error))
            }
            Err(error) => return Err(error),
        }
    } else {
        (confirmed, results, osv_failed)
    };
    notes.trust = trust;
    match latest {
        Some(Ok(latest)) => notes.latest = latest,
        Some(Err(error)) => {
            // A version whose repository GitHub lacks is followed to the one
            // its latest release names: unread, that one is not compared either.
            let unread_too = notes
                .trust
                .as_ref()
                .is_some_and(trust::Trust::repository_missing);
            notes.latest_unread = Some(latest_unread(
                package,
                &error,
                if unread_too {
                    "whether it is outdated is unknown, and the advisories of the repository it names were not compared with OSV's records"
                } else {
                    "whether it is outdated is unknown"
                },
            ));
        }
        None => {}
    }
    let finished = results.iter().all(|result| result.resume.is_none());
    let early_stands = early_global
        .as_ref()
        .is_some_and(|asked| asked.answers(&confirmed));
    // The first page's trust and its latest release move out of `notes` while
    // the reads below run: the repository branch owns them, and the last
    // page of a resumed walk writes `notes` beside it.
    let mut first_trust = notes.trust.take();
    let latest = notes.latest.take();
    // Each of these reads OSV's answer or the registry's and none reads
    // another's: the upgrade probes, the aliases set against the list,
    // GitHub's database (compared with OSV's whole list only), the by-name
    // ask of a release OSV lists no advisory for, the repository (a version
    // whose repository GitHub lacks is read where its latest release says
    // the project lives, and then scored) and, on the last page of a resumed
    // walk, the source repository (the first page could not compare its
    // advisories with a walk that was not whole; this page holds all of
    // OSV's records).
    let (upgrade, disputes, mut github, (), named, scorecard) = tokio::join!(
        async {
            match osv_failed {
                // No upgrade stands on OSV's list when OSV did not answer.
                Some(_) => Upgrade::default(),
                None => upgrade_for(&confirmed, &results, net).await,
            }
        },
        disputes(package.view, &confirmed, &results, net),
        async {
            match (finished, early_stands) {
                (true, true) => early_read,
                (true, false) => global::read(&confirmed, net).await,
                (false, _) => None,
            }
        },
        async {
            if resumed && finished {
                last_page_trust(package, &confirmed, &mut notes, net).await;
            }
        },
        async {
            match osv_failed {
                // Not asked again: OSV just failed.
                Some(_) => None,
                None => Some(release_named(&confirmed, &results, net).await),
            }
        },
        async {
            if let (Some(trust), Some(latest)) = (&mut first_trust, &latest) {
                trust.follow(latest, &confirmed, net).await;
            }
            // The source repository's Scorecard, once the repository the row
            // states is known: a fact of the first page, as the repository's
            // other facts. Read beside OSV already unless the repository was
            // followed.
            match early_card {
                Some(card) => Some(card),
                None => match first_trust.as_ref().and_then(Trust::scorecard_of) {
                    Some(facts) => Some(super::scorecard::read(&facts, net).await),
                    None => None,
                },
            }
        },
    );
    // The last page of a resumed walk reads its own trust: it stands.
    notes.trust = notes.trust.take().or(first_trust);
    notes.latest = latest;
    // A failed by-name ask leaves the empty answer not covered, and says why.
    let probe_failed = match named {
        Some(Ok(named)) => {
            notes.release_named = named;
            None
        }
        Some(Err(error)) => Some(error.message),
        None => None,
    };
    if let (Some(trust), Some(scorecard)) = (&mut notes.trust, scorecard) {
        trust.scored(scorecard);
    }
    let mut results = results;
    let disputes = disputes.mark(&mut results);
    if let Some(trust) = &mut notes.trust {
        match osv_failed {
            None => trust.merge(&mut results, finished),
            // Nothing of OSV's to compare the repository's advisories with.
            Some(_) => trust.osv_unanswered(),
        }
    }
    if let Some(github) = &mut github {
        match osv_failed {
            None => github.merge(&mut results),
            // Nothing of OSV's to merge with or set against: GitHub's records
            // are the rows, GitHub's word.
            Some(_) => github.stand_alone(&mut results),
        }
    }
    if let Some(version) = confirmed.version.as_deref() {
        let order = upgrade::Order::of(ecosystem::version_order(confirmed.ecosystem));
        for row in results.iter_mut().flat_map(|result| &mut result.advisories) {
            upgrade::deciding_fix(version, &mut row.fixed_in, order);
        }
    }
    let compared = notes.trust.as_ref().is_some_and(Trust::compared_in_full);
    let unmatched = notes.unmatched.take();
    let (mut data, mut answer) = respond(
        package,
        &confirmed,
        notes,
        &results,
        &upgrade,
        needs_release,
        unmatched.as_ref(),
    );
    if let Some(github) = &github {
        github.apply(&mut data);
        octocode_runtime_base::response::result::finish_calls(&mut data);
    }
    if let Some(unmatched) = &unmatched {
        let now = octocode_runtime_base::civil_date::unix_millis();
        unmatched.apply(
            &mut data,
            &octocode_runtime_base::civil_date::date_millis(now),
        );
    }
    if let Some(error) = &osv_failed {
        let answered = github
            .as_ref()
            .map_or(global::Answered::Not, global::Global::answered);
        osv_unanswered(&mut data, &confirmed, &results, answered, error);
        // The rewrite says what no field does: OSV did not answer.
        answer = answer::Answer::whole(data["answer"].as_str().unwrap_or_default());
        // The rewrite replaced the answer: it names the review cautions again.
        answer::name_review_cautions(&mut data);
    }
    lookalike_caution(&mut data, &confirmed, near);
    if let Some(version) = placeholder {
        paging::push_warnings(
            &mut data,
            [format!(
                "{} {version} is npm's placeholder for a package it removed for security reasons: the repository it names is npm's holding repository, not this package's source, so no repository trust is stated.",
                confirmed.name
            )],
        );
    }
    // After every other caution, so the answer names them all.
    malware_caution(&mut data, github.as_ref(), &results, &confirmed);
    paging::push_warnings(&mut data, disputes);
    if let Some(why) = probe_failed {
        paging::push_warnings(
            &mut data,
            [format!(
                "Asking OSV by name whether this release lists the package failed ({why}), so the empty answer at this version stays not covered."
            )],
        );
    }
    if resumed {
        // The registry facts were read with the first page; this page continues
        // OSV's walk and, on its last page, compares the repository's advisories.
        // The comparison is claimed only when it ran: OSV's list whole and
        // the repository's list read in full.
        let this_page = match (finished, compared) {
            (true, true) => {
                "this page ends the advisory list and compares the source repository's advisories with it"
            }
            (true, false) => "this page ends the advisory list",
            (false, _) => "this page continues the advisory list only",
        };
        paging::push_warnings(
            &mut data,
            [format!(
                "Trust, repository and update facts are on the first page of this walk; {this_page}."
            )],
        );
    }
    Ok(in_view(asked, data, &upgrade, &answer))
}

/// The target and OSV's answer once an empty one is known to be of a name a
/// source has ([`repository_name::settle`]): asked again under GitHub's own
/// spelling of a repository, kept with the reason when nothing tells, and the
/// failed lookup of a repository GitHub does not show.
async fn settled(
    mut confirmed: Confirmed,
    results: Vec<SourceResult>,
    notes: &mut Notes,
    net: &Net<'_>,
) -> Result<(Confirmed, Vec<SourceResult>), ArtifactError> {
    match repository_name::settle(&confirmed, net).await? {
        Settled::Known => {}
        Settled::Missing => return Err(repository_name::missing(&confirmed)),
        Settled::Unmatched(unmatched) => notes.unmatched = Some(unmatched),
        Settled::Spelled { name, moved } => {
            let asked = std::mem::replace(&mut confirmed.name, name);
            notes.redirected_from = moved.then_some(asked);
            let results = ask_all(&Target::Package(confirmed.clone()), net).await?;
            return Ok((confirmed, results));
        }
    }
    Ok((confirmed, results))
}

/// The databases that dispute a listed advisory, read for `details` only:
/// the summary states no record's standing in another database, and a
/// dispute changes neither the verdict, the count nor the upgrade.
async fn disputes(
    view: SecurityCheckView,
    confirmed: &Confirmed,
    results: &[SourceResult],
    net: &Net<'_>,
) -> dispute::Read {
    match view {
        SecurityCheckView::Details => dispute::read(confirmed, results, net).await,
        SecurityCheckView::Summary => dispute::Read::default(),
    }
}

/// The finished row as the package's view states it.
fn in_view(
    package: &Package<'_>,
    data: Value,
    upgrade: &Upgrade,
    answer: &answer::Answer,
) -> Value {
    summary::apply(
        package.view,
        data,
        summary::Target {
            asked_name: Some(package.name),
            asked_version: package.version,
            unfixed_in_major: upgrade.unfixed_in_major,
            answer: Some(answer),
            upgrade_prerelease: upgrade.prerelease,
        },
    )
}

/// A row whose OSV read failed: OSV is a failed source, the row partial, and
/// the answer says the target was not checked against OSV. Nothing is counted
/// (`affected` is OSV's word) and nothing is called none known; GitHub's
/// records stand as its own, as far as its read reached (`github`): a read
/// that failed matches nothing, and one that stopped names a floor.
fn osv_unanswered(
    data: &mut Value,
    confirmed: &Confirmed,
    results: &[SourceResult],
    github: global::Answered,
    error: &ArtifactError,
) {
    let target = answer::typed(&match confirmed.version.as_deref() {
        Some(version) => format!("{}@{version}", confirmed.name),
        None => confirmed.name.clone(),
    });
    let ids = results
        .iter()
        .flat_map(|result| &result.advisories)
        .map(|row| answer::stated_id(&row.id))
        .collect::<Vec<_>>();
    let github = match (github, ids.len()) {
        (global::Answered::Not, _) => "GitHub's advisory database was not read for it.".to_owned(),
        (global::Answered::InPart, 0) => {
            "GitHub's advisory database was read in part and matches none to it in what was read, which proves nothing."
                .to_owned()
        }
        (global::Answered::InPart, count) => format!(
            "GitHub's advisory database was read in part and matches at least {count} {} to it, GitHub's word: {}.",
            if count == 1 { "advisory" } else { "advisories" },
            ids.join(", ")
        ),
        (global::Answered::Whole, 0) => {
            "GitHub's advisory database matches none to it, which proves only that database."
                .to_owned()
        }
        (global::Answered::Whole, 1) => format!(
            "GitHub's advisory database matches 1 advisory to it, GitHub's word: {}.",
            ids.join(", ")
        ),
        (global::Answered::Whole, count) => format!(
            "GitHub's advisory database matches {count} advisories to it, GitHub's word: {}.",
            ids.join(", ")
        ),
    };
    if let Some(row) = data.as_object_mut() {
        for key in ["affected", "status", "upgradeTo", "upgradeNote"] {
            row.remove(key);
        }
        if ids.is_empty() {
            row.remove("advisories");
        }
    }
    let osv = if super::osv::answered_unreadably(error) {
        "OSV's answer could not be read"
    } else {
        "OSV did not answer"
    };
    data["answer"] = json!(format!(
        "{osv}, so {target} was not checked against it. {github}"
    ));
    super::osv::record_failure(data, error, "");
}

/// The `lookalikeName` caution of a confirmed package whose registry has a
/// name one edit away with at least the policy's `lookalikeDownloadsRatio`
/// times its downloads; a count that could not be read says no lookalike
/// was checked.
fn lookalike_caution(
    data: &mut Value,
    confirmed: &Confirmed,
    near: Option<Result<lookalike::Near, ArtifactError>>,
) {
    let near = match near {
        None => return,
        Some(Ok(near)) => near,
        Some(Err(error)) => {
            paging::push_warnings(
                data,
                [format!(
                    "{}: the names one edit away could not be counted ({}), so no lookalike was checked.",
                    confirmed.name, error.message
                )],
            );
            return;
        }
    };
    let Ok(contract) = octocode_runtime_base::contracts::security::security_contract() else {
        return;
    };
    let ratio = contract.policy.lookalike_downloads_ratio;
    let Some((other, count)) = near.lookalike(ratio) else {
        return;
    };
    let why = format!(
        "The registry counts {count} {} for {other}, one edit away, against {} for {} (at least {ratio} times, policy lookalikeDownloadsRatio).",
        near.measure,
        near.own.unwrap_or(0),
        confirmed.name
    );
    let Some(caution) = super::repository::caution(contract, "lookalikeName", why) else {
        return;
    };
    match data["cautions"].as_array_mut() {
        Some(cautions) => cautions.push(caution),
        None => data["cautions"] = json!([caution]),
    }
    answer::name_review_cautions(data);
}

/// The `malware` caution of a package row, from GitHub's class of a record
/// it matches to the version and OSV's malicious-packages reports alike.
fn malware_caution(
    data: &mut Value,
    github: Option<&global::Global>,
    results: &[SourceResult],
    confirmed: &Confirmed,
) {
    let mut reports = github
        .map(|github| {
            github
                .malware_ids()
                .iter()
                .map(|id| super::malware::Report::github(id))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    reports.extend(super::malware::reports(results));
    super::malware::fire(
        data,
        &reports,
        confirmed.version.is_some(),
        crate::artifact::npm_placeholder(
            &confirmed.ecosystem.to_string(),
            confirmed.version.as_deref(),
        ),
    );
}

/// Whether the release asked is one a source names. Asked only when a version
/// asked of a release came back with nothing, once, by name: any record of the
/// package in that release makes the empty answer at the version a real one.
async fn release_named(
    confirmed: &Confirmed,
    results: &[SourceResult],
    net: &Net<'_>,
) -> Result<bool, ArtifactError> {
    let answered = results
        .iter()
        .any(|result| result.resume.is_some() || !result.advisories.is_empty());
    if confirmed.release.is_none() || confirmed.version.is_none() || answered {
        return Ok(false);
    }
    names_release(confirmed, net).await
}

/// What the sources say to upgrade to.
#[derive(Debug, Default)]
struct Upgrade {
    /// The lowest version the sources say clears every listed advisory.
    to: Option<String>,
    /// Why none is named, or what OSV lists at that version besides.
    note: Option<String>,
    /// Listed advisories only a later major than the version's clears.
    unfixed_in_major: usize,
    /// `to` is a prerelease of a stable version: no stable release above
    /// the deciding fix is published, which `note` says.
    prerelease: bool,
}

impl Upgrade {
    /// No upgrade is named, and `note` says why.
    fn none(note: String) -> Self {
        Self {
            note: Some(note),
            ..Self::default()
        }
    }

    /// `named` clears every advisory of `counted` (the row's own list). The
    /// major-line note names only those: an advisory OSV lists at a skipped
    /// candidate does not affect `version`, and `besides` says why it was skipped.
    fn to(
        version: &str,
        named: String,
        counted: &[SecurityAdvisory],
        besides: Option<String>,
        order: upgrade::Order,
    ) -> Self {
        let gap = upgrade::major_gap(version, &named, counted, order);
        let unfixed = upgrade::unfixed_in_major(version, &named, counted, order);
        // Advisories, not records: a GHSA record and its twin are one.
        let records = counted.iter().collect::<Vec<_>>();
        let unfixed_in_major = super::record::advisory_groups(&records)
            .iter()
            .filter(|group| group.iter().any(|row| unfixed.contains(&row.id.as_str())))
            .count();
        // A stable version moves to a prerelease only when no stable release
        // above the deciding fix is published: said first.
        let prerelease = !order.prerelease(version) && order.prerelease(&named);
        let only = prerelease.then(|| {
            format!(
                "Only a prerelease fix is listed: {named}; no stable release above it was found on the registry."
            )
        });
        let note = [only, gap, besides]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        Self {
            note: (!note.is_empty()).then(|| note.join(" ")),
            to: Some(named),
            unfixed_in_major,
            prerelease,
        }
    }
}

/// The candidate from the listed fixes, then OSV's own answer at it. Another
/// advisory there moves the candidate past that one's fix, until OSV knows none
/// at it or no version can be named. A listed advisory still there names none.
/// Fixed versions compare in the registry's version order; a prerelease
/// candidate of a stable version steps to the lowest stable release the
/// registry publishes above it.
async fn upgrade_for(confirmed: &Confirmed, results: &[SourceResult], net: &Net<'_>) -> Upgrade {
    // A withdrawn record names no upgrade: it is not counted.
    let records = results
        .iter()
        .flat_map(|result| &result.advisories)
        .collect::<Vec<_>>();
    let mut listed = super::record::advisory_groups(&records)
        .iter()
        .flat_map(|group| super::record::Standing::of(group).live)
        .cloned()
        .collect::<Vec<_>>();
    let finished = results.iter().all(|result| result.resume.is_none());
    let (Some(version), false, true) = (confirmed.version.as_deref(), listed.is_empty(), finished)
    else {
        return Upgrade::default();
    };
    let order = upgrade::Order::of(ecosystem::version_order(confirmed.ecosystem));
    // A prerelease asked may move to another; a stable version moves to a
    // stable release whenever one clears the advisories.
    let prereleases = order.prerelease(version);
    let counted = listed.clone();
    // Each candidate passed over, with what OSV lists at it.
    let mut skipped: Vec<String> = Vec::new();
    // The registry's live releases, once a read listed them: later candidates
    // are checked against this list, never read again.
    let mut releases = Releases::default();
    let mut named = match upgrade::candidate(version, &listed, order) {
        Ok(candidate) => candidate,
        Err(why) => return Upgrade::none(format!("No upgrade named: {why}.")),
    };
    loop {
        if !prereleases && order.prerelease(&named) {
            let stable = releases
                .live(confirmed, &named, net)
                .await
                .and_then(|live| upgrade::next_published(&named, live, order, false));
            if let Some(stable) = stable {
                skipped.push(format!(
                    "{named} (a prerelease; {stable} is the lowest stable release above it)"
                ));
                named = stable;
            }
        }
        // A record's fix may be short of its patch (`3`), as no version asked
        // is: it is checked as the whole version it stands for.
        let answers = match repository_name::checked_at(confirmed.ecosystem, &named) {
            Ok(version) => {
                let probe = Target::Package(Confirmed {
                    version: Some(version),
                    resume: None,
                    ..confirmed.clone()
                });
                ask_all(&probe, net).await
            }
            Err(error) => Err(error),
        };
        let answers = match answers {
            Ok(answers) if answers.iter().all(|result| result.resume.is_none()) => answers,
            _ => {
                return Upgrade::none(format!(
                    "No upgrade named: {named} is the highest listed fix, but OSV could not confirm it."
                ));
            }
        };
        let (mut at_named, mut unmatched) = (Vec::new(), Vec::new());
        for result in answers {
            at_named.extend(result.advisories);
            unmatched.extend(result.unmatched);
        }
        let ids = at_named
            .iter()
            .map(|row| row.id.as_str())
            .fold(Vec::new(), |mut ids, id| {
                if !ids.contains(&id) {
                    ids.push(id);
                }
                ids
            })
            .join(", ");
        if at_named.is_empty() {
            // OSV is clear at it; a release the registry does not publish, or
            // yanked, is no upgrade: step to the next one published.
            let Listing::Gone(published) = releases.listing(confirmed, &named, order, net).await
            else {
                return Upgrade::to(version, named, &counted, skipped_note(&skipped), order);
            };
            // A stable release first; a prerelease only when none is published.
            let Some(next) = upgrade::next_published(&named, &published, order, prereleases)
                .or_else(|| upgrade::next_published(&named, &published, order, true))
            else {
                return Upgrade::none(format!(
                    "No upgrade named: {named} is the highest listed fix, but the registry does not publish it and lists no later release."
                ));
            };
            skipped.push(format!(
                "{named} (not published on the registry, or yanked)"
            ));
            named = next;
            continue;
        }
        if let Some(still) = at_named
            .iter()
            .find(|row| listed.iter().any(|known| known.id == row.id))
        {
            return Upgrade::none(if unmatched.contains(&still.id) {
                format!(
                    "No upgrade named: the ranges of {} could not be compared with {named}, the highest listed fix.",
                    still.id
                )
            } else {
                format!(
                    "No upgrade named: OSV still lists {} at {named}, the highest listed fix.",
                    still.id
                )
            });
        }
        // Each step goes strictly higher, and the call's budget bounds the walk.
        match upgrade::candidate(&named, &at_named, order) {
            Ok(next) => {
                skipped.push(format!("{named} (OSV lists {ids} at it)"));
                listed.extend(at_named);
                named = next;
            }
            Err(_) => {
                let others = format!("OSV lists other advisories at {named}: {ids}.");
                let besides = match skipped_note(&skipped) {
                    Some(note) => format!("{note} {others}"),
                    None => others,
                };
                return Upgrade::to(version, named, &counted, Some(besides), order);
            }
        }
    }
}

/// What the registry says of one release.
enum Listing {
    /// Published and not yanked, or the registry could not say.
    Present,
    /// Not published, or yanked: the live releases the registry does list.
    Gone(Vec<String>),
}

/// The registry's live releases of one walk, read at most once: the first
/// read that lists them answers every later candidate.
#[derive(Default)]
struct Releases {
    /// The list was asked for once; a later candidate never asks again.
    read: bool,
    /// `None`: not read yet, or the read listed none.
    live: Option<Vec<String>>,
}

impl Releases {
    /// The live releases, read now when no earlier step listed them: every
    /// release the registry publishes, less those it marks yanked. `None`
    /// when the registry lists none or cannot say.
    async fn live(
        &mut self,
        confirmed: &Confirmed,
        version: &str,
        net: &Net<'_>,
    ) -> Option<&[String]> {
        if !self.read {
            self.read = true;
            self.live = published_releases(confirmed, version, net).await;
        }
        self.live.as_deref()
    }

    /// Whether the registry publishes `version`, not yanked: from the live
    /// releases once listed, else through the same resolve path [`confirm`]
    /// reads. A registry that fails to answer, or an ecosystem with no
    /// registry reader, leaves the release as OSV cleared it.
    async fn listing(
        &mut self,
        confirmed: &Confirmed,
        version: &str,
        order: upgrade::Order,
        net: &Net<'_>,
    ) -> Listing {
        if let Some(live) = &self.live {
            return if live.iter().any(|release| order.same(release, version)) {
                Listing::Present
            } else {
                Listing::Gone(live.clone())
            };
        }
        let Ok(Some(kind)) = ecosystem::registry(confirmed.ecosystem) else {
            return Listing::Present;
        };
        match read_release(kind, confirmed, version, net).await {
            // Yanked: the list is read next.
            Ok(page)
                if page
                    .artifacts
                    .first()
                    .is_some_and(|row| row.yanked == Some(true)) => {}
            Ok(_) => return Listing::Present,
            // Not published: the answer lists what is.
            Err(error) if error.missing_version => {
                self.read = true;
                self.live = live_of(error);
            }
            Err(_) => return Listing::Present,
        }
        let live = self.live(confirmed, version, net).await;
        Listing::Gone(live.map(<[String]>::to_vec).unwrap_or_default())
    }
}

/// The registry's lookup of `name` at `version`, anonymous, as [`confirm`] reads it.
async fn read_release(
    kind: octocode_contract_types::ArtifactType,
    confirmed: &Confirmed,
    version: &str,
    net: &Net<'_>,
) -> Result<ArtifactProviderPage, ArtifactError> {
    let resolve = resolve_query(kind, &confirmed.name, Some(version))?;
    execute_artifact(&resolve, &context(net)).await
}

/// Every release the registry publishes, less those it marks yanked: read by
/// resolving a version no registry can hold beside `version`, which a
/// registry answers with its list. `None` when there is no registry reader,
/// the read fails, or it lists nothing.
async fn published_releases(
    confirmed: &Confirmed,
    version: &str,
    net: &Net<'_>,
) -> Option<Vec<String>> {
    let Ok(Some(kind)) = ecosystem::registry(confirmed.ecosystem) else {
        return None;
    };
    let Err(error) = read_release(kind, confirmed, &format!("{version}-unpublished"), net).await
    else {
        return None;
    };
    live_of(error)
}

/// The live releases a missing version's answer lists: its versions less
/// those the registry marks yanked. `None` for any other failure, or none.
fn live_of(error: ArtifactError) -> Option<Vec<String>> {
    let live = error
        .nearest
        .into_iter()
        .filter(|release| !error.yanked.contains(release))
        .collect::<Vec<_>>();
    (error.missing_version && !live.is_empty()).then_some(live)
}

/// Why lower candidates were passed over, in one sentence; `None` when none was.
fn skipped_note(skipped: &[String]) -> Option<String> {
    (!skipped.is_empty()).then(|| format!("Skipped {}.", skipped.join("; ")))
}

/// A package the registry does not list: the recovery is the name's own
/// spelling, so the hint says that. Names one edit away the registry has
/// ([`lookalike`]) are checked instead, most downloaded first; a scoped npm
/// name searches its scope's packages; elsewhere, where the registry has a
/// keyword search, a related `artifactSearch` call searches the name.
fn not_on_registry(
    kind: octocode_contract_types::ArtifactType,
    package: &Package<'_>,
    near: Option<&lookalike::Near>,
) -> ArtifactError {
    let name = package.name;
    let mut error = ArtifactError::new(
        ErrorCode::NotFound,
        format!(
            "{name} is not on the public {kind} registry, and OSV lists no advisory under this name."
        ),
    )
    .with_status(404);
    let lowercase_npm = (kind == octocode_contract_types::ArtifactType::Npm
        && name.bytes().any(|b| b.is_ascii_uppercase()))
    .then(|| name.to_ascii_lowercase());
    error.hints = match &lowercase_npm {
        Some(lower) => vec![format!(
            "npm package names are lowercase; retry with packageName \"{lower}\"."
        )],
        None => vec!["Check the name and ecosystem as the manifest spells them.".to_owned()],
    };
    let package_query = |candidate: &str| {
        let mut row = Map::new();
        row.insert("operation".into(), json!("package"));
        row.insert("ecosystem".into(), json!(package.ecosystem.to_string()));
        row.insert("packageName".into(), json!(candidate));
        if let Some(version) = package.version {
            row.insert("version".into(), json!(version));
        }
        Value::Object(row)
    };
    if let Some(near) = near.filter(|near| !near.names.is_empty()) {
        let limit =
            octocode_runtime_base::contracts::batch_limit(ToolId::SecurityCheck).unwrap_or(1);
        let read = &near.names[..near.names.len().min(limit)];
        error.message = format!(
            "{} The registry has {} one edit away{}.",
            error.message,
            read.iter()
                .map(|(other, count)| format!("{other} ({count} {})", near.measure))
                .collect::<Vec<_>>()
                .join(", "),
            match near.names.len() - read.len() {
                0 => String::new(),
                more => format!(", and {more} more with fewer"),
            }
        );
        let mut queries = Vec::new();
        if let Some(lower) = &lowercase_npm
            && !read.iter().any(|(other, _)| other == lower)
        {
            queries.push(package_query(lower));
        }
        for (other, _) in read {
            if queries.len() >= limit {
                break;
            }
            let mut row = Map::new();
            row.insert("operation".into(), json!("package"));
            row.insert("ecosystem".into(), json!(package.ecosystem.to_string()));
            row.insert("packageName".into(), json!(other));
            queries.push(Value::Object(row));
        }
        error.calls = Some(Box::new(json!({
            "repair": Continuation::related_input(ToolId::SecurityCheck, json!({ "queries": queries })).build()
        })));
        return error;
    }
    let mut calls = serde_json::Map::new();
    if let Some(lower) = &lowercase_npm {
        calls.insert(
            "repair".into(),
            Continuation::related_input(
                ToolId::SecurityCheck,
                json!({ "queries": [package_query(lower)] }),
            )
            .build(),
        );
    }
    // PyPI has no keyword search to broaden an unknown name into.
    if kind != octocode_contract_types::ArtifactType::Pypi {
        let target_name = lowercase_npm.as_deref().unwrap_or(name);
        // A scoped npm name: npm's search lists its scope's packages.
        let keyword = match kind {
            octocode_contract_types::ArtifactType::Npm if target_name.starts_with('@') => {
                target_name.split('/').next().unwrap_or(target_name)
            }
            _ => target_name,
        };
        let mut search = Map::new();
        search.insert("operation".into(), json!("search"));
        search.insert("ecosystem".into(), json!(kind));
        search.insert("keywords".into(), json!([keyword]));
        calls.insert(
            "broadenSearch".into(),
            Continuation::related(ToolId::ArtifactSearch, Value::Object(search)).build(),
        );
    }
    if !calls.is_empty() {
        error.calls = Some(Box::new(Value::Object(calls)));
    }
    error
}

/// A name the public registry does not list, once OSV answered: with an
/// advisory (a package the registry removed, as for malware) the row answers
/// as an unconfirmed one; with none, the row is the failed lookup, naming the
/// names one edit away; when OSV failed, OSV's error, saying the registry
/// lacks the name.
fn unregistered_answer(
    kind: octocode_contract_types::ArtifactType,
    package: &Package<'_>,
    results: &[SourceResult],
    osv_failed: Option<&ArtifactError>,
    near: Option<&Result<lookalike::Near, ArtifactError>>,
) -> Result<(), ArtifactError> {
    if let Some(error) = osv_failed {
        let mut error = error.clone();
        error.message = format!(
            "{} is not on the public {kind} registry, and OSV, asked by name, failed: {} Advisories were not checked.",
            package.name,
            sentence(&error.message)
        );
        if kind == octocode_contract_types::ArtifactType::Npm
            && package.name.starts_with('@')
            && package.name.bytes().any(|b| b.is_ascii_uppercase())
        {
            attach_lowercase_npm_repair(package, &mut error);
        }
        return Err(error);
    }
    if results.iter().any(|result| !result.advisories.is_empty()) {
        return Ok(());
    }
    Err(not_on_registry(
        kind,
        package,
        near.and_then(|near| near.as_ref().ok()),
    ))
}

fn attach_lowercase_npm_repair(package: &Package<'_>, error: &mut ArtifactError) {
    let lower = package.name.to_ascii_lowercase();
    if resolve_query(
        octocode_contract_types::ArtifactType::Npm,
        &lower,
        package.version,
    )
    .is_ok()
    {
        let hint = format!("npm package names are lowercase; retry with packageName \"{lower}\".");
        if !error.hints.contains(&hint) {
            error.hints.push(hint);
        }
        let mut row = Map::new();
        row.insert("operation".into(), json!("package"));
        row.insert("ecosystem".into(), json!(package.ecosystem.to_string()));
        row.insert("packageName".into(), json!(lower));
        if let Some(version) = package.version {
            row.insert("version".into(), json!(version));
        }
        error.calls = Some(Box::new(json!({
            "repair": Continuation::related_input(
                ToolId::SecurityCheck,
                json!({ "queries": [Value::Object(row)] }),
            )
            .build()
        })));
    }
}

/// The anonymous read of the public registry: the one resolve path, with no
/// authorization, no configured registry and no tag checks. A failed read
/// ends the row here with nothing sent; a name or version the registry does
/// not list still goes to OSV (removed packages and yanked versions keep
/// their advisories there).
async fn confirm(
    package: &Package<'_>,
    net: &Net<'_>,
) -> Result<(Confirmed, Notes), ArtifactError> {
    let name = package.name;
    let Some(kind) = ecosystem::registry(package.ecosystem)? else {
        // No registry reads this ecosystem: OSV hears the name as given,
        // and a version only where the request names one.
        return Ok((
            Confirmed {
                ecosystem: package.ecosystem,
                name: name.to_owned(),
                version: one_version(package),
                resume: None,
                release: package.release.map(str::to_owned),
                import: None,
                path: None,
            },
            Notes {
                unconfirmed: true,
                ..Notes::default()
            },
        ));
    };
    let resolve = match resolve_query(kind, name, package.version) {
        Ok(resolve) => resolve,
        Err(mut error) => {
            if kind == octocode_contract_types::ArtifactType::Npm
                && name.bytes().any(|b| b.is_ascii_uppercase())
                && error.code != ErrorCode::Cancelled
            {
                attach_lowercase_npm_repair(package, &mut error);
            }
            return Err(error);
        }
    };
    let page = match execute_artifact(&resolve, &context(net)).await {
        Ok(page) => page,
        // The package is public and this version is not: OSV hears the name,
        // and the version once it lists an advisory for the package
        // ([`ask_unlisted`]).
        Err(mut error) if error.missing_version => {
            // The repair call reads as many nearest versions as one call carries.
            let limit =
                octocode_runtime_base::contracts::batch_limit(ToolId::SecurityCheck).unwrap_or(1);
            error.nearest = crate::artifact::suggested(kind, &error, limit);
            return Ok((
                Confirmed {
                    ecosystem: package.ecosystem,
                    name: name.to_owned(),
                    version: None,
                    resume: None,
                    release: package.release.map(str::to_owned),
                    import: None,
                    path: None,
                },
                Notes {
                    absent: Some(error),
                    ..Notes::default()
                },
            ));
        }
        Err(mut error) => {
            error.message = format!(
                "{} Advisories were not checked; nothing was sent to OSV.",
                sentence(&error.message)
            );
            if kind == octocode_contract_types::ArtifactType::Npm
                && name.starts_with('@')
                && name.bytes().any(|b| b.is_ascii_uppercase())
                && error.code != ErrorCode::Cancelled
            {
                attach_lowercase_npm_repair(package, &mut error);
            }
            return Err(error);
        }
    };
    let Some(artifact) = page.artifacts.first() else {
        return Ok((
            Confirmed {
                ecosystem: package.ecosystem,
                name: name.to_owned(),
                // No release list resolves a range or a tag here.
                version: one_version(package),
                resume: None,
                release: package.release.map(str::to_owned),
                import: None,
                path: None,
            },
            Notes {
                unconfirmed: true,
                unregistered_name: Some(kind),
                ..Notes::default()
            },
        ));
    };
    // A pinned version asks the registry once more for the latest, in `run`,
    // alongside the other reads; every other row already holds it.
    let (latest, latest_lookup) = latest_of(artifact, package, kind);
    Ok((
        Confirmed {
            ecosystem: package.ecosystem,
            name: source_name(artifact),
            version: artifact
                .version
                .clone()
                .filter(|version| !ecosystem::names_branch(package.ecosystem, version)),
            resume: None,
            release: package.release.map(str::to_owned),
            import: go_import(artifact),
            path: None,
        },
        Notes {
            absent: None,
            unlisted: false,
            unlisted_clear: false,
            unregistered_name: None,
            unconfirmed: false,
            unmatched: None,
            redirected_from: None,
            pinned: exact_pins(artifact),
            registered: Some(Registered::of(artifact)),
            current_published_at: artifact.published_at.clone(),
            latest,
            latest_lookup,
            latest_unread: None,
            trust: None,
            repository_unread: None,
            release_named: false,
            prerelease_warning: artifact.only_prerelease.then(|| {
                format!(
                    "{name}: the registry lists no stable release, so this checks its newest prerelease."
                )
            }),
        },
    ))
}

/// What the registry states of the confirmed version, read again on the last
/// page of a resumed walk: the source repository is the registry's to name,
/// and the cursor carries only OSV's walk. An ecosystem no registry reads has
/// none to name.
async fn registered_again(
    package: &Package<'_>,
    net: &Net<'_>,
) -> Result<Option<Registered>, Unread> {
    let unread = |code: ErrorCode, message: &str| Unread {
        code,
        why: format!(
            "{}: the registry was not read again for its source repository, so that repository's advisories were not compared with OSV's records: {}",
            package.name,
            sentence(message)
        ),
    };
    let Some(kind) = ecosystem::registry(package.ecosystem)
        .map_err(|error| unread(error.code, &error.message))?
    else {
        return Ok(None);
    };
    let query = resolve_query(kind, package.name, package.version)
        .map_err(|error| unread(error.code, &error.message))?;
    let page = execute_artifact(&query, &context(net))
        .await
        .map_err(|error| unread(error.code, &error.message))?;
    page.artifacts
        .first()
        .map(|artifact| Some(Registered::of(artifact)))
        .ok_or_else(|| {
            unread(
                ErrorCode::NotFound,
                "the registry no longer lists this version",
            )
        })
}

/// The registry lookup of `name` at `version`, as the artifact tool validates it.
fn resolve_query(
    kind: octocode_contract_types::ArtifactType,
    name: &str,
    version: Option<&str>,
) -> Result<ArtifactSearchQuery, ArtifactError> {
    let mut resolve = json!({
        "operation": "resolve",
        "ecosystem": artifact_type::as_str(kind),
        "packageName": name,
    });
    if let Some(version) = version {
        resolve["version"] = json!(lookup_text(kind, version));
    }
    let resolve =
        octocode_runtime_base::contracts::validate_query(ToolId::ArtifactSearch.as_str(), resolve)
            .map_err(|error| {
                ArtifactError::new(
                    ErrorCode::InvalidInput,
                    format!("{name} is not a {kind} package coordinate: {error}"),
                )
            })?;
    serde_json::from_value(resolve)
        .map_err(|_| ArtifactError::new(ErrorCode::InvalidInput, "Invalid package query."))
}

/// The anonymous registry context: no authorization, no configured registry.
fn context<'a>(net: &'a Net<'a>) -> ArtifactProviderContext<'a> {
    ArtifactProviderContext {
        http: net.http,
        budget: net.budget,
        npm_registry: None,
        allow_private_registry: false,
        answers: net.answers,
        reused: net.reused,
        tags: None,
        share: Some(net.share),
    }
}

/// The registry's latest stable release when the confirmed artifact already
/// states it (no version asked), and the registry to ask when it does not. A
/// registry with only prereleases has no latest.
fn latest_of(
    artifact: &ArtifactItem,
    package: &Package<'_>,
    kind: octocode_contract_types::ArtifactType,
) -> (
    Option<Latest>,
    Option<octocode_contract_types::ArtifactType>,
) {
    if artifact.only_prerelease {
        return (None, None);
    }
    if package.version.is_some() {
        return (None, Some(kind));
    }
    let latest = artifact.version.clone().map(|version| Latest {
        version,
        published_at: artifact.published_at.clone(),
        repository: artifact.repository.clone(),
    });
    (latest, None)
}

/// One more unversioned lookup of the registry's latest stable release; a
/// failed lookup says why it is unknown.
async fn read_latest(
    package: &Package<'_>,
    kind: octocode_contract_types::ArtifactType,
    net: &Net<'_>,
) -> Result<Option<Latest>, ArtifactError> {
    let Ok(unversioned) = resolve_query(kind, package.name, None) else {
        return Ok(None);
    };
    let page = execute_artifact(&unversioned, &context(net)).await?;
    Ok(page.artifacts.first().and_then(|item| {
        item.version.clone().map(|version| Latest {
            version,
            published_at: item.published_at.clone(),
            repository: item.repository.clone(),
        })
    }))
}

/// The trust read of the last page of a resumed walk: the registry is read
/// again for the source repository, and one GitHub lacks is followed to the
/// repository the latest release names. A registry read that fails is the
/// row's failed source, never a comparison claimed.
async fn last_page_trust(
    package: &Package<'_>,
    confirmed: &Confirmed,
    notes: &mut Notes,
    net: &Net<'_>,
) {
    let registered = match registered_again(package, net).await {
        Ok(Some(registered)) => registered,
        Ok(None) => return,
        Err(unread) => {
            notes.repository_unread = Some(unread);
            return;
        }
    };
    let mut trust = trust::read(registered, confirmed, net).await.on_last_page();
    if trust.repository_missing()
        && let Ok(Some(kind)) = ecosystem::registry(package.ecosystem)
    {
        match read_latest(package, kind, net).await {
            Ok(Some(latest)) => trust.follow(&latest, confirmed, net).await,
            Ok(None) => {}
            Err(error) => {
                notes.repository_unread = Some(latest_unread(
                    package,
                    &error,
                    "the advisories of the repository it names were not compared with OSV's records",
                ));
            }
        }
    }
    notes.trust = Some(trust);
}

/// A failed read of the latest release, with what stays unknown for it
/// (`unknown`): the registry is a failed source and the row is partial.
fn latest_unread(package: &Package<'_>, error: &ArtifactError, unknown: &str) -> Unread {
    Unread {
        code: error.code,
        why: format!(
            "{}: the latest release was not read, so {unknown}: {}",
            package.name,
            sentence(&error.message)
        ),
    }
}

/// The name a source keys this package under: the registry's own spelling, and
/// for Go the module, since OSV keys Go by module, not by package path.
fn source_name(artifact: &ArtifactItem) -> String {
    artifact
        .module_path
        .clone()
        .unwrap_or_else(|| artifact.package_name.clone())
}

/// The package path of a Go package inside its module: the import path OSV's
/// `ecosystem_specific.imports` lists. A module row has none.
fn go_import(artifact: &ArtifactItem) -> Option<String> {
    artifact
        .module_path
        .as_ref()
        .map(|_| artifact.package_name.clone())
}

fn sentence(message: &str) -> String {
    let message = message.trim_end();
    if message.ends_with('.') {
        message.to_owned()
    } else {
        format!("{message}.")
    }
}

/// The next row of a stopped walk, or the row that reads the nearest published
/// versions.
fn package_row(package: &Package<'_>, name: &str, version: Option<&str>) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("operation".into(), json!("package"));
    row.insert("ecosystem".into(), json!(package.ecosystem.to_string()));
    if let Some(release) = package.release {
        row.insert("release".into(), json!(release));
    }
    row.insert("packageName".into(), json!(name));
    if let Some(version) = version {
        row.insert("version".into(), json!(version));
    }
    row
}

/// Ready calls that check each exactly pinned dependency at its pinned
/// version: a package that bundles its parts (rails over actionpack) carries
/// their advisories under their own names, so its own row cannot hold them.
/// Each of those rows reports its own pins in turn.
fn pinned_calls(data: &mut Value, package: &Package<'_>, pins: &[Pin]) {
    let per_call = octocode_runtime_base::response::result::rows_per_call(ToolId::SecurityCheck);
    for (index, chunk) in pins.chunks(per_call).enumerate() {
        let queries = chunk
            .iter()
            .map(|pin| Value::Object(package_row(package, &pin.name, Some(&pin.version))))
            .collect::<Vec<_>>();
        data["calls"][format!("pinnedDependencies{index}")] =
            // No field of the row names the pinned dependencies: the
            // answer sends the reader to these checks, so the row needs them.
            Continuation::related_input(ToolId::SecurityCheck, json!({ "queries": queries }))
                .required()
                .build();
    }
}

/// The summary leaves out `moduleOnly`: a ready `details` read of the same
/// package names the advisories OSV lists for its module and not for it.
fn module_call(
    data: &mut Value,
    package: &Package<'_>,
    name: &str,
    version: Option<&str>,
    facts: &answer::Facts<'_>,
) {
    if facts.module_only.is_empty() || package.view != SecurityCheckView::Summary {
        return;
    }
    let row = summary::with_details(package_row(package, name, version));
    data["calls"]["moduleOnly"] =
        Continuation::related_input(ToolId::SecurityCheck, json!({ "queries": [row] })).build();
}

/// The advisories the sources listed, as the answer counts them.
fn facts_count(results: &[SourceResult]) -> usize {
    answer::Facts::of(results).count
}

/// The registry that resolved `package`'s version; `None` where none reads it.
fn registry_kind(package: &Package<'_>) -> Option<octocode_contract_types::ArtifactType> {
    ecosystem::registry(package.ecosystem).ok().flatten()
}

/// The one version the request names ([`ecosystem::one_version`]), for a name
/// or a version no registry confirmed. `None` also for a text the registry's
/// order does not read: OSV answers such a "version" with every advisory it
/// cannot compare, which is no verdict.
fn one_version(package: &Package<'_>) -> Option<String> {
    ecosystem::one_version(package.ecosystem, package.version?).filter(|version| {
        registry_kind(package).is_none_or(|kind| (order_of(kind).cmp)(version, version).is_some())
    })
}

/// The ids of the advisories whose records list `version` by name in an
/// `affected` entry, each once, in source order.
fn listing_version(results: &[SourceResult], version: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for advisory in results.iter().flat_map(|result| &result.advisories) {
        let listed = advisory.affected.iter().any(|entry| {
            entry["versions"]
                .as_array()
                .is_some_and(|versions| versions.iter().any(|listed| listed == version))
        });
        if listed && !ids.contains(&advisory.id) {
            ids.push(advisory.id.clone());
        }
    }
    ids
}

/// A version the registry does not list (yanked, unpublished, removed for
/// malware) of a package OSV lists advisories for: OSV is asked at it and
/// compares it with each record's versions and ranges, and its match answers
/// the row ([`Notes::unlisted`]). An empty answer at the version is recorded
/// ([`Notes::unlisted_clear`]) and the row stays a failed lookup; a walk that
/// did not finish, or an answer at the version that failed or stopped,
/// leaves the by-name read as it is.
async fn ask_unlisted(
    package: &Package<'_>,
    confirmed: Confirmed,
    notes: &mut Notes,
    results: Vec<SourceResult>,
    net: &Net<'_>,
) -> (Confirmed, Vec<SourceResult>) {
    let finished = |results: &[SourceResult]| results.iter().all(|result| result.resume.is_none());
    let requested =
        one_version(package).filter(|_| notes.absent.is_some() && confirmed.version.is_none());
    let known = results.iter().any(|result| !result.advisories.is_empty());
    let Some(requested) = requested.filter(|_| finished(&results) && known) else {
        return (confirmed, results);
    };
    let asked = Confirmed {
        version: Some(requested),
        ..confirmed.clone()
    };
    match ask_all(&Target::Package(asked.clone()), net).await {
        Ok(at_version)
            if finished(&at_version)
                && at_version
                    .iter()
                    .any(|result| !result.advisories.is_empty()) =>
        {
            notes.unlisted = true;
            (asked, at_version)
        }
        Ok(at_version) if finished(&at_version) => {
            notes.unlisted_clear = true;
            (confirmed, results)
        }
        _ => (confirmed, results),
    }
}

/// A row whose empty answer proves nothing: each source says it did not cover
/// this target, never `noneKnown`.
fn not_evaluated(data: &mut Value, why: &str) {
    for source in data["sources"].as_array_mut().into_iter().flatten() {
        source["status"] = json!("notCovered");
        source["why"] = json!(why);
    }
}

/// The answer first, the target's facts, the sources' row, and what continues
/// it; and the answer clause by clause, for the summary.
fn respond(
    package: &Package<'_>,
    confirmed: &Confirmed,
    notes: Notes,
    results: &[SourceResult],
    upgrade: &Upgrade,
    needs_release: bool,
    unmatched: Option<&Unmatched>,
) -> (Value, answer::Answer) {
    let name = confirmed.name.as_str();
    let version = confirmed.version.as_deref();
    // A Go package path is the package checked; its module is where OSV keys
    // the records.
    let shown = confirmed.import.as_deref().unwrap_or(name);
    let target = version.map_or_else(|| shown.to_owned(), |version| format!("{shown}@{version}"));
    let mut facts = answer::Facts::of(results);
    facts.module = confirmed.import.as_ref().map(|_| name);
    facts.upgrade_to = upgrade.to.as_deref();
    facts.upgrade_note = upgrade.note.as_deref();
    facts.version_evaluated = version.is_some();
    facts.branch = version.is_none()
        && notes.absent.is_none()
        && package
            .version
            .is_some_and(|version| ecosystem::names_branch(package.ecosystem, version));
    facts.all_versions = (notes.unconfirmed || facts.branch) && version.is_none();
    facts.release_named = notes.release_named;
    facts.release_unmatched =
        confirmed.release.is_some() && facts.count == 0 && !notes.release_named;
    facts.release_missing =
        needs_release && confirmed.release.is_none() && version.is_some() && facts.count == 0;
    facts.pinned_dependencies = notes.pinned.len();
    facts.registry_unconfirmed = notes.unconfirmed;
    facts.name_unmatched = unmatched.map(Unmatched::why);
    // A version the registry does not hold is still named in the records
    // OSV returned for the package: one listing it does affect it.
    if version.is_none()
        && let Some(requested) = package.version
    {
        let named = one_version(package).unwrap_or_else(|| requested.to_owned());
        facts.unregistered = Some((requested, listing_version(results, &named)));
        facts.unregistered_clear = notes.unlisted_clear;
    }
    facts.unregistered_name = notes
        .unregistered_name
        .map(crate::artifact::query::artifact_type::as_str);
    facts.range = package
        .version
        .map(str::trim)
        .filter(|_| version.is_some() && !notes.unlisted)
        .filter(|requested| {
            registry_kind(package)
                .is_some_and(|kind| matches!(spec_of(kind, requested), VersionSpec::Range(_)))
        });
    facts.unresolved = package
        .version
        .filter(|_| version.is_none() && (notes.unconfirmed || facts.branch));
    let (mut data, answer) = answer::lead(&target, &facts);
    data["packageName"] = json!(name);
    match version {
        // OSV was asked at a version the registry does not list: no version
        // is the registry's, and this field says so.
        Some(_) if notes.unlisted => data["versionListed"] = json!(false),
        Some(version) => data["version"] = json!(version),
        // Said in the answer: the text asked names no one version.
        None if facts.all_versions => {}
        None => data["versionEvaluated"] = json!(false),
    }
    if notes.unconfirmed {
        data["registryConfirmed"] = json!(false);
    }
    let mut data = into_row(data, results, View::of(package.view));
    // A summary row is one advisory, its records' fixes merged; each record
    // closes the asked version's line at its own fix, and the advisory is
    // clear only where every record is.
    if let Some(version) = version {
        let order = upgrade::Order::of(ecosystem::version_order(confirmed.ecosystem));
        let brief = View::of(package.view) == View::Brief;
        for row in data
            .get_mut("advisories")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Some(listed) = row.get("fixedIn").and_then(Value::as_array) else {
                continue;
            };
            let mut fixes = listed
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if brief {
                upgrade::clearing_fix(version, &mut fixes, order);
            }
            // Fixes are spelled as the asked version is (a Go version keeps
            // its `v`), as `upgradeTo` is.
            row["fixedIn"] = json!(
                fixes
                    .iter()
                    .map(|fix| upgrade::written_as(version, fix))
                    .collect::<Vec<_>>()
            );
        }
    }
    if !facts.stopped {
        // Not none known: OSV answers a release it does not name (no record of the
        // package in it, by name), and a version
        // asked with no release, the same way as a release with no advisory.
        if facts.release_unmatched {
            not_evaluated(
                &mut data,
                "OSV answers a release it does not name like a release with no advisory.",
            );
        } else if facts.release_missing {
            not_evaluated(
                &mut data,
                "This distribution matches versions per release and none was given.",
            );
        }
    }
    answer::read_disputing(&mut data, results);
    pinned_calls(&mut data, package, &notes.pinned);
    module_call(&mut data, package, shown, version, &facts);
    if let Some(requested) = facts.unresolved {
        repository_name::offer_ref(&mut data, confirmed, requested);
    }
    paging::push_warnings(&mut data, notes.prerelease_warning);
    paging::push_warnings(
        &mut data,
        notes.redirected_from.map(|asked| {
            format!(
                "GitHub redirects {} to {}: the advisories filed under that name were checked.",
                answer::typed(&asked),
                answer::typed(name)
            )
        }),
    );
    // Stated once per call however many rows it holds for.
    paging::push_warnings(&mut data, answer::unconfirmed_warning(&facts));
    paging::push_warnings(
        &mut data,
        package.version.zip(version).and_then(|(requested, read)| {
            ecosystem::reading_of(package.ecosystem, requested, read)
        }),
    );
    // A distribution matches versions per release: with none given, OSV's
    // answer counts what every release lists for the version.
    if confirmed.release.is_none()
        && ecosystem::takes_release(package.ecosystem).unwrap_or(false)
        && facts_count(results) > 0
    {
        paging::push_warnings(
            &mut data,
            ["No release was given, so the advisories every release of this distribution lists are counted together, including ones fixed in yours: pass release (forms: 12, 22.04:LTS, v3.18) for one release's verdict.".to_owned()],
        );
    }
    if let Some(unread) = &notes.latest_unread {
        registry_failed(&mut data, unread);
    }
    if let Some(unread) = &notes.repository_unread {
        registry_failed(&mut data, unread);
    }
    if let (Some(latest), Some(version)) = (&notes.latest, version) {
        update::apply(
            &mut data,
            version,
            notes.current_published_at.as_deref(),
            latest,
        );
    }
    if let Some(trust) = &notes.trust {
        trust.apply(&mut data);
    }
    if let Some(mut absent) = notes.absent {
        match version {
            // OSV answered at a version its records name: an answer, which
            // states the nearest published versions to move to as evidence
            // of its own (`nearestVersions`), not as a call. `versionListed`
            // says the registry does not list it.
            Some(_) if notes.unlisted => {
                if !absent.nearest.is_empty() {
                    data["nearestVersions"] = json!(absent.nearest);
                }
            }
            // A version the registry does not list is a failed lookup, so the
            // row exits non-zero; it still lists what the sources know of the
            // name, and its repair reads the nearest published versions (the
            // call that discovers them, so no hint says to).
            _ => {
                data["status"] = json!("error");
                data["errorCode"] = json!(absent.code);
                data["error"] = json!(sentence(&absent.message));
                if !absent.nearest.is_empty() {
                    absent.drop_version_hint();
                }
                octocode_runtime_base::response::result::add_hints(
                    &mut data,
                    absent.hints.iter().cloned(),
                );
                let nearest = absent
                    .nearest
                    .iter()
                    .map(|near| Value::Object(package_row(package, name, Some(near))))
                    .collect::<Vec<_>>();
                if !nearest.is_empty() {
                    let nearest = Continuation::related_input(
                        ToolId::SecurityCheck,
                        json!({ "queries": nearest }),
                    )
                    .build();
                    data["calls"]["repair"] = nearest;
                }
            }
        }
    }
    if let Some(resume) = results.iter().find_map(|result| result.resume.as_ref()) {
        let name = repository_name::carried(confirmed);
        let mut next = package_row(package, &name, version.or(facts.unresolved));
        summary::carry(package.view, &mut next);
        next.insert("resume".into(), json!(resume.token));
        octocode_runtime_base::response::collection::insert_row_walk(
            &mut data,
            ToolId::SecurityCheck,
            Continuation::continued(ToolId::SecurityCheck, Value::Object(next)),
        );
        paging::mark_partial(
            &mut data,
            PartialReason::ProviderIncompleteResults,
            &[format!(
                "{} The reply's next reads on from there.",
                resume.reason
            )],
        );
    }
    octocode_runtime_base::response::result::finish_calls(&mut data);
    (data, answer)
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "package_upgrade_tests.rs"]
mod upgrade_tests;
