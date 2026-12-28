//! Keywords that spell operators (`a OR b`), which GitHub's code search reads
//! as text: the same question in the fields that ask it.
use super::query::EXCLUDES;
use crate::gh_shared::keywords::{self, Dash};
use octocode_contract_types::GhSearchCodeQuery;
use octocode_github::unquoted_search_keyword;
use octocode_runtime_base::response::result::edited_query;
use serde_json::json;

/// A row whose keywords spell operators, as the fields that combine terms.
pub(super) struct Spelled {
    pub(super) query: GhSearchCodeQuery,
    /// How the keywords were read, for the page that reads them so.
    pub(super) warning: String,
    /// An operator is a keyword of its own (`["a", "OR", "b"]`), so it is no
    /// text to look for. Inside a longer keyword it may be code
    /// (`a = 1 OR b = 2`): the text is searched first.
    pub(super) alone: bool,
}

/// `query` with the operators its keywords spell applied: alternatives are
/// `matchString` entries, ANDed terms their own keywords, and an excluded
/// term follows an entry `NOT` ([`EXCLUDES`]). `None` when no operator is
/// spelled, the keywords already stand so, or the fields cannot hold what is
/// spelled: a second group of alternatives, or alternatives of several terms.
pub(super) fn read(query: &GhSearchCodeQuery) -> Option<Spelled> {
    let (wanted, excluded) = super::query::terms(query);
    let spells = |keyword: &&str| {
        let mut words = keywords::words(keyword).into_iter();
        words.any(|word| OPERATORS.contains(&word.as_str())) && !is_constraint(keyword)
    };
    if !wanted.iter().chain(&excluded).any(spells) {
        return None;
    }
    let spelled: Vec<&str> = query
        .keywords
        .iter()
        .map(|keyword| keyword.as_str())
        .collect();
    // SQL's own NOT (`IS NOT NULL`) is text.
    if spelled.iter().any(|keyword| is_constraint(keyword)) {
        return None;
    }
    let operator = spelled
        .iter()
        .flat_map(|keyword| keywords::words(keyword))
        .find(|word| OPERATORS.contains(&word.as_str()))?;
    let read = keywords::parse(&spelled, Dash::Text).ok()?;
    let mut all = plain(read.all.iter());
    let any = match read.any.as_slice() {
        [] => Vec::new(),
        [group] if super::query::alternatives(query).is_empty() => {
            if group.iter().any(|terms| terms.len() > 1) {
                return None;
            }
            plain(group.iter().flatten())
        }
        _ => return None,
    };
    let none = plain(read.none.iter());
    all.dedup();
    let mut fields = Vec::new();
    if !any.is_empty() {
        fields.push(format!("matchString {} (any one)", json!(any)));
    }
    if !all.is_empty() {
        fields.push(format!("keywords {} (every one)", json!(all)));
    }
    let mut searched = if fields.is_empty() {
        "every file".to_owned()
    } else {
        fields.join(" and ")
    };
    if !none.is_empty() {
        searched.push_str(&format!(", leaving out files that hold {}", json!(none)));
    }
    all.extend(none.iter().flat_map(|term| [EXCLUDES, *term]));
    let mut changes = json!({ "keywords": all, "page": null });
    if all.is_empty() {
        changes["keywords"] = json!(null);
    }
    if !any.is_empty() {
        changes["matchString"] = json!(any);
    }
    let alone = spelled
        .iter()
        .any(|keyword| OPERATORS.contains(&keyword.trim()))
        || spelled
            .iter()
            .filter(|keyword| spells(keyword))
            .all(|keyword| excludes_at_once(keyword));
    let how = if alone {
        format!("`{operator}` is an operator")
    } else {
        format!("No file holds the keyword with {operator} as text")
    };
    Some(Spelled {
        query: edited_query(query, &changes).ok()?,
        warning: format!("{how}: searched {searched}."),
        alone,
    })
}

const OPERATORS: [&str; 3] = ["OR", "AND", EXCLUDES];

/// Whether `text` has letters, all of them capitals.
fn capitals(text: &str) -> bool {
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek().is_some() && letters.all(char::is_uppercase)
}

/// A phrase all in capitals around a `NOT` (`IS NOT NULL`, `IF NOT EXISTS`):
/// SQL's own word, never an operator.
fn is_constraint(keyword: &str) -> bool {
    let words = keywords::words(keyword);
    let inner = words.iter().skip(1).any(|word| word == EXCLUDES);
    inner && capitals(keyword)
}

/// A keyword that can only be an exclusion (`NOT osc8`, `NOT "NULL"`). One in
/// capitals (`NOT NULL`) may be text, and a `NOT` inside one (`do NOT use`)
/// too: the text is searched first.
fn excludes_at_once(keyword: &str) -> bool {
    keyword
        .trim()
        .strip_prefix(EXCLUDES)
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .is_some_and(|rest| rest.trim_start().starts_with('"') || !capitals(rest))
}

/// `term` as a keyword that excludes it at once ([`excludes_at_once`]).
pub(super) fn excluding(term: &str) -> String {
    let keyword = format!("{EXCLUDES} {term}");
    if excludes_at_once(&keyword) {
        keyword
    } else {
        format!("{EXCLUDES} \"{term}\"")
    }
}

/// Each term without the quotes its caller held it together with.
fn plain<'a>(terms: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    terms.map(|term| unquoted_search_keyword(term)).collect()
}

#[cfg(test)]
mod tests;
