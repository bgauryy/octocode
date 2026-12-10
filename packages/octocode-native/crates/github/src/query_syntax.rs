//! GitHub search query syntax: literal keyword terms, qualifier values, and
//! name validation shared by code, repository, and history search.
//!
//! Every caller-supplied value is emitted as either a bare word that GitHub
//! cannot read as syntax, or one quoted phrase whose inner quotes are escaped,
//! so it cannot close early. That
//! keeps a keyword such as `"hello" NOT` from splicing a boolean operator onto
//! the next qualifier, and keeps an owner such as `a OR is:public` from
//! widening the scope.

use super::{ProviderError, ProviderErrorKind};

/// GitHub search treats bare OR/AND/NOT as boolean operators.
fn reserved_operator(value: &str) -> bool {
    ["OR", "AND", "NOT"]
        .iter()
        .any(|word| value.eq_ignore_ascii_case(word))
}

/// A word GitHub reads as one literal term: word characters and inner
/// hyphens, not a leading `-` (exclusion) and not an operator.
fn bare_term(value: &str) -> bool {
    value
        .chars()
        .next()
        .is_some_and(|first| first.is_alphanumeric() || first == '_')
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && !reserved_operator(value)
}

/// `"..."` with no interior quote or backslash: already one closed phrase.
fn closed_phrase(value: &str) -> bool {
    closed_phrase_inner(value).is_some()
}

/// The text inside the outer `"` of a [`closed_phrase`]; `None` for any
/// other value.
fn closed_phrase_inner(value: &str) -> Option<&str> {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|inner| !inner.contains(['"', '\\']) && !inner.trim().is_empty())
}

/// Quote `value` as one phrase. Double quotes and backslashes inside it are
/// escaped (`\"`, `\\`), as GitHub search reads them in a phrase: the phrase
/// cannot close early, and a keyword that spells quotes (`"name": "ws"` in
/// JSON) matches them; dropping them finds nothing there. A value of only
/// quotes, backslashes and whitespace has nothing to search.
pub fn search_phrase(value: &str) -> String {
    let words = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().all(|c| matches!(c, '"' | '\\' | ' ')) {
        return String::new();
    }
    let mut phrase = String::with_capacity(words.len() + 2);
    phrase.push('"');
    for c in words.chars() {
        if matches!(c, '"' | '\\') {
            phrase.push('\\');
        }
        phrase.push(c);
    }
    phrase.push('"');
    phrase
}

/// Plain literal text a search keyword matches inside file content or paths:
/// trims outer whitespace and unwraps outer `"` of a [`closed_phrase`].
pub fn unquoted_search_keyword(keyword: &str) -> &str {
    let trimmed = keyword.trim();
    closed_phrase_inner(trimmed).unwrap_or(trimmed)
}

/// One literal keyword term; empty when nothing searchable remains.
pub fn quote_search_keyword(keyword: &str) -> String {
    let trimmed = keyword.trim();
    if closed_phrase(trimmed) || bare_term(trimmed) {
        trimmed.to_owned()
    } else {
        search_phrase(trimmed)
    }
}

/// A qualifier value (`key:value`): raw when it holds no whitespace, quote,
/// backslash, or parenthesis; otherwise one quoted phrase.
pub fn qualifier_value(value: &str) -> String {
    if closed_phrase(value) {
        return value.to_owned();
    }
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '(' | ')'))
    {
        search_phrase(value)
    } else {
        value.to_owned()
    }
}

/// `query` with its terms in one order, so the same search written in any
/// order is one request (and one saved answer). GitHub ANDs adjacent terms
/// (words, phrases, `-` exclusions and qualifiers), and its ranking does
/// not depend on their order: checked live on code, repository, issue,
/// pull request and commit searches of two public repositories each, which
/// answered the same rows in the same order for every permutation of
/// keywords and qualifiers. A term is a run outside quotes with no
/// whitespace; a quote opens a phrase that runs to its closing quote (`\`
/// escapes inside it), part of the term it sits in (`path:"a b"`). A query
/// with an operator (`OR`, `AND`, `NOT`, any case), a parenthesis outside a
/// phrase, or an unclosed phrase is sent as written: order may be its
/// meaning there.
pub fn canonical_terms(query: &str) -> String {
    let mut terms = Vec::new();
    let mut term = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in query.chars() {
        if quoted {
            term.push(c);
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '(' | ')' => return query.to_owned(),
            '"' => {
                quoted = true;
                term.push(c);
            }
            c if c.is_whitespace() => {
                if !term.is_empty() {
                    terms.push(std::mem::take(&mut term));
                }
            }
            c => term.push(c),
        }
    }
    if quoted {
        return query.to_owned();
    }
    if !term.is_empty() {
        terms.push(term);
    }
    if terms.iter().any(|term| reserved_operator(term)) {
        return query.to_owned();
    }
    terms.sort_unstable();
    terms.join(" ")
}

/// Reject a person qualifier value (`author:`, `assignee:`…: a login,
/// `app/name`, `name[bot]`, or a commit email) that GitHub could not hold
/// and that would change the search syntax (spaces, quotes, colons,
/// parentheses, operators). Owner and repository names are validated by the
/// tool contract at admission.
pub fn validate_person_name(field: &str, value: &str) -> Result<(), ProviderError> {
    let allowed = |c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '[' | ']' | '/' | '@' | '+')
    };
    if !value.is_empty() && value.chars().all(allowed) && !value.starts_with('-') {
        return Ok(());
    }
    Err(ProviderError::new(
        ProviderErrorKind::Validation,
        format!(
            "{field}: \"{value}\" is not a GitHub login or email; spaces, quotes, colons, and search operators are not allowed"
        ),
    ))
}

#[cfg(test)]
mod tests;
