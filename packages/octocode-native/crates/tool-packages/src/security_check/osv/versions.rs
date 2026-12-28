//! Version matching for an ecosystem OSV cannot order. OSV's `/v1/query` with a
//! version matches none of such a record's ranges, so the query goes by name and
//! each record's own ranges are compared here: `SEMVER` and `ECOSYSTEM` events,
//! evaluated as OSV does (events sorted, each one applied once the version has
//! reached it) with versions read as semver. A record whose ranges or whose
//! version this cannot read stays listed and is named unmatched, so nothing is
//! dropped and nothing reads as cleared on a guess. The version asked must be
//! whole (`v4` floats to the newest 4.x, so it names no version); a record's own
//! versions may be short, as OSV writes them (`fixed: 41`). Build metadata does
//! not take part in precedence.
use super::super::record::{Selection, own_entries};
use semver::{BuildMetadata, Version};
use serde_json::Value;

/// `version` as semver precedence sees it: build metadata ignored.
fn precedence(version: Version) -> Version {
    Version {
        build: BuildMetadata::EMPTY,
        ..version
    }
}

/// `part` without the zeros that pad it: a calendar tag writes its month and
/// day so (`2024.01.15`), which semver does not read.
fn unpadded(part: &str) -> &str {
    let number = part.trim_start_matches('0');
    if number.is_empty() && !part.is_empty() {
        "0"
    } else {
        number
    }
}

/// The tag asked, as a semver version only when it is fully specified: a leading
/// `v` dropped, no part added. A tag short of its patch is no version to compare.
fn asked(tag: &str) -> Option<Version> {
    (parts_of(tag).0.split('.').count() == 3)
        .then(|| parse(tag))
        .flatten()
}

/// Whether `tag` names one version here: all three numbers are given.
pub(in super::super) fn is_whole_tag(tag: &str) -> bool {
    asked(tag).is_some()
}

/// The whole version a record's own short one (`3`) is, as it is read here.
pub(in super::super) fn whole(tag: &str) -> Option<String> {
    parse(tag).map(|version| version.to_string())
}

/// The numbers of `tag`, its leading `v` dropped, and the prerelease and build
/// after them.
fn parts_of(tag: &str) -> (&str, &str) {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    tag.split_at(tag.find(['-', '+']).unwrap_or(tag.len()))
}

/// A version a record states, as semver: a leading `v` dropped, a missing minor
/// or patch zero.
fn parse(tag: &str) -> Option<Version> {
    let (core, rest) = parts_of(tag);
    let mut parts = core.split('.').collect::<Vec<_>>();
    if parts.len() > 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    for part in &mut parts {
        *part = unpadded(part);
    }
    while parts.len() < 3 {
        parts.push("0");
    }
    Version::parse(&format!("{}{rest}", parts.join(".")))
        .ok()
        .map(precedence)
}

/// What a record says of the version.
#[derive(Debug, Eq, PartialEq)]
enum Verdict {
    Affected,
    Clear,
    /// The record's ranges or the version are not comparable here.
    Unknown,
}

/// Where a range's events leave a version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Place {
    Outside,
    /// Inside an interval a later event closes.
    Inside,
    /// Inside an interval no event closes: the record names no end.
    Unclosed,
}

/// Where `version` lies in the intervals a range's events open and close;
/// `None` when an event's version cannot be read.
fn in_range(range: &Value, version: &Version) -> Option<Place> {
    let mut events = Vec::new();
    for event in range.get("events")?.as_array()? {
        let Some((kind, text)) = ["introduced", "fixed", "last_affected"]
            .into_iter()
            .find_map(|kind| Some((kind, event.get(kind)?.as_str()?)))
        else {
            continue;
        };
        // `0` opens a range at the lowest version there is.
        let at = if text == "0" {
            Version::parse("0.0.0-0").ok()?
        } else {
            parse(text)?
        };
        events.push((at, kind));
    }
    events.sort_by(|(left, _), (right, _)| left.cmp(right));
    let mut place = Place::Outside;
    for (at, kind) in events {
        place = match kind {
            "introduced" if *version >= at => Place::Unclosed,
            "fixed" if *version >= at => Place::Outside,
            "last_affected" if *version > at => Place::Outside,
            "fixed" | "last_affected" if place == Place::Unclosed => Place::Inside,
            _ => place,
        };
    }
    Some(place)
}

/// Whether the last range an entry says is known affected leaves `version` out
/// (`database_specific.last_known_affected_version_range`, `< 3.0.0`). GitHub
/// writes it where no release fixes the package, and the events then name no
/// end: without it every later version would read as affected.
fn past_last_known(entry: &Value, version: &Version) -> bool {
    entry["database_specific"]["last_known_affected_version_range"]
        .as_str()
        .and_then(|range| text_includes(range, version))
        == Some(false)
}

fn entry(entry: &Value, tag: &str, version: &Version) -> Verdict {
    let listed = entry
        .get("versions")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if listed
        .iter()
        .filter_map(Value::as_str)
        .any(|known| known == tag || parse(known).as_ref() == Some(version))
    {
        return Verdict::Affected;
    }
    let verdicts = entry
        .get("ranges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|range| {
            matches!(
                range.get("type").and_then(Value::as_str),
                Some("SEMVER" | "ECOSYSTEM")
            )
        })
        .map(|range| {
            in_range(range, version).map(|place| match place {
                Place::Outside => false,
                Place::Inside => true,
                Place::Unclosed => !past_last_known(entry, version),
            })
        })
        .collect::<Vec<_>>();
    if verdicts.contains(&Some(true)) {
        Verdict::Affected
    } else if verdicts.contains(&None) {
        Verdict::Unknown
    } else if !verdicts.is_empty() || !listed.is_empty() {
        // Every range was read and excludes the version, or the record only
        // enumerates the versions it affects and this is not one.
        Verdict::Clear
    } else {
        Verdict::Unknown
    }
}

fn record_verdict(
    record: &Value,
    selection: &Selection<'_>,
    tag: &str,
    version: Option<&Version>,
) -> Verdict {
    let Some(version) = version else {
        return Verdict::Unknown;
    };
    let verdicts = own_entries(record, selection)
        .into_iter()
        .map(|own| entry(own, tag, version))
        .collect::<Vec<_>>();
    if verdicts.contains(&Verdict::Affected) {
        Verdict::Affected
    } else if verdicts.is_empty() || verdicts.contains(&Verdict::Unknown) {
        Verdict::Unknown
    } else {
        Verdict::Clear
    }
}

/// The records `tag` is not cleared of, and the ids of those among them whose
/// ranges could not be compared.
pub(super) struct Narrowed {
    pub kept: Vec<Value>,
    pub unmatched: Vec<String>,
}

pub(super) fn narrow(records: Vec<Value>, selection: &Selection<'_>, tag: &str) -> Narrowed {
    let version = asked(tag);
    let mut narrowed = Narrowed {
        kept: Vec::new(),
        unmatched: Vec::new(),
    };
    for record in records {
        match record_verdict(&record, selection, tag, version.as_ref()) {
            Verdict::Clear => {}
            Verdict::Affected => narrowed.kept.push(record),
            Verdict::Unknown => {
                if let Some(id) = record.get("id").and_then(Value::as_str) {
                    narrowed.unmatched.push(id.to_owned());
                }
                narrowed.kept.push(record);
            }
        }
    }
    narrowed
}

/// Whether the ranges GitHub writes as text for a repository advisory's own
/// package (`>= 6.0.0, <= 6.4.4` under `ecosystemSpecific`) leave `tag` out:
/// every entry's range read as semver comparators and none includes it. An
/// entry with no range, or a range or version not read, clears nothing.
pub(in super::super) fn written_ranges_clear(entries: &[Value], tag: &str) -> bool {
    let Some(version) = asked(tag) else {
        return false;
    };
    !entries.is_empty()
        && entries
            .iter()
            .all(|entry| written_range_includes(entry, &version) == Some(false))
}

/// Whether one entry's written range includes `version`. `None` when the range
/// is absent or a part of it is not read.
fn written_range_includes(entry: &Value, version: &Version) -> Option<bool> {
    let range = entry
        .get("ecosystemSpecific")?
        .get("vulnerable_version_range")?
        .as_str()?;
    text_includes(range, version)
}

/// Whether the comparators GitHub writes as text (`>= 6.0.0, <= 6.4.4`) all
/// hold for `version`. `None` when there are none or one is not read.
fn text_includes(range: &str, version: &Version) -> Option<bool> {
    let comparators = super::super::advisories::comparators(range);
    if comparators.is_empty() {
        return None;
    }
    let mut includes = true;
    for (operator, text) in comparators {
        let at = parse(text)?;
        includes &= match operator {
            "" | "=" => *version == at,
            "<" => *version < at,
            "<=" => *version <= at,
            ">" => *version > at,
            ">=" => *version >= at,
            _ => return None,
        };
    }
    Some(includes)
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
