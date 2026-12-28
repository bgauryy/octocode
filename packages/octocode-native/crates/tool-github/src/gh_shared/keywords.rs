//! Keywords as GitHub's text searches combine them: terms that all match,
//! groups of alternatives (`a OR b`), and terms no result holds (`NOT a`,
//! `-a`). One reading for repository, issue, pull-request, commit and code
//! search; each tool sends the form its own endpoint answers.
//!
//! The classic searches (repositories, issues, commits) read boolean words as
//! Lucene's classic parser does (live counts, 2026-12-12, two repositories):
//! `a OR b` is the union and filters hold for all of it, but beside another
//! ANDed term the alternatives only rank (`c a OR b` answers exactly `c`) and
//! parentheses change nothing. Issue search alone has a form that answers any
//! combination ([`Keywords::advanced`]). `-a` is read as `a` everywhere.
use octocode_github::quote_search_keyword;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::rows_per_call;

/// What a search's keywords ask for, each term as its caller wrote it: every
/// term of `all`, one alternative of each group of `any`, none of `none`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Keywords {
    pub(crate) all: Vec<String>,
    /// Groups of two or more alternatives, each the terms it ANDs.
    pub(crate) any: Vec<Vec<Vec<String>>>,
    pub(crate) none: Vec<String>,
}

/// What a lone word behind a `-` is: GitHub's own exclusion sign, or text
/// (a flag such as `-Wall` in code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dash {
    Excludes,
    Text,
}

/// Keywords one GitHub search cannot answer as they ask.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) message: String,
    /// The same question as searches GitHub answers, one `keywords` list per
    /// combination of alternatives; empty when one call cannot hold them.
    pub(crate) searches: Vec<Vec<String>>,
}

/// Keywords that cannot be read as one search: an operator without its
/// term, or a term with nothing to search.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeywordsError(String);

impl std::fmt::Display for KeywordsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeywordsError {}

impl From<KeywordsError> for Refusal {
    fn from(error: KeywordsError) -> Self {
        Self::from(error.0)
    }
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self {
            message,
            searches: Vec::new(),
        }
    }
}

impl Keywords {
    /// The terms a result can hold.
    pub(crate) fn wanted(&self) -> impl Iterator<Item = &str> {
        self.all
            .iter()
            .chain(self.any.iter().flatten().flatten())
            .map(String::as_str)
    }

    /// Whether an operator combines them: more than ANDed terms.
    pub(crate) fn combined(&self) -> bool {
        !self.any.is_empty() || !self.none.is_empty()
    }

    /// The classic searches' one form that asks exactly this: the ANDed terms,
    /// or the alternatives of one group alone, then the exclusions. `None` for
    /// a combination they misread.
    pub(crate) fn classic(&self) -> Option<String> {
        let wanted = match self.any.as_slice() {
            [] => joined(&self.all, " "),
            [group] if self.all.is_empty() && group.iter().all(|terms| terms.len() == 1) => {
                let alternatives: Vec<String> = group.iter().flatten().cloned().collect();
                joined(&alternatives, " OR ")
            }
            _ => return None,
        };
        Some(self.without_excluded(wanted))
    }

    /// Any combination as GitHub's advanced issue search reads it (its
    /// `advanced_search` parameter): groups in parentheses, since a bare `OR`
    /// there reaches past the repository (live 2026-12-12: 27,812 issues for
    /// 244). A group drops the `in:` beside it, so each alternative carries
    /// `within` (`in:title`) itself. Live: `regex (unicode OR pcre2)` in
    /// BurntSushi/ripgrep answers 144 issues, the 58 + 97 - 11 its parts count,
    /// and vercel/next.js 1478 pull requests, 1301 + 224 - 47.
    pub(crate) fn advanced(&self, within: Option<&str>) -> String {
        let alternative = |terms: &Vec<String>| {
            let all = joined(terms, " AND ");
            let all = match within {
                Some(within) => format!("{within} {all}"),
                None => all,
            };
            match terms.as_slice() {
                [_] => all,
                _ => format!("({all})"),
            }
        };
        let groups = self.any.iter().map(|group| {
            let alternatives: Vec<String> = group.iter().map(alternative).collect();
            format!("({})", alternatives.join(" OR "))
        });
        let mut parts: Vec<String> = self
            .all
            .iter()
            .map(|term| quote_search_keyword(term))
            .collect();
        parts.extend(groups);
        self.without_excluded(parts.join(" "))
    }

    fn without_excluded(&self, mut wanted: String) -> String {
        for term in &self.none {
            if !wanted.is_empty() {
                wanted.push(' ');
            }
            wanted.push_str("NOT ");
            wanted.push_str(&quote_search_keyword(term));
        }
        wanted
    }

    /// The refusal of a combination `tool`'s search cannot answer in one
    /// request: one search per combination of alternatives asks the same
    /// question.
    pub(crate) fn split(&self, tool: ToolId) -> Refusal {
        let most = rows_per_call(tool);
        let combinations = self
            .any
            .iter()
            .try_fold(1_usize, |count, group| count.checked_mul(group.len()));
        let message = "GitHub cannot AND alternatives (OR) with another keyword";
        if combinations.is_none_or(|count| count > most) {
            return Refusal::from(format!(
                "{message}: run one search per combination, at most {most} a call."
            ));
        }
        let mut searches = vec![self.all.clone()];
        for group in &self.any {
            searches = searches
                .iter()
                .flat_map(|search| {
                    group
                        .iter()
                        .map(|terms| search.iter().chain(terms).cloned().collect())
                })
                .collect();
        }
        for search in &mut searches {
            search.extend(self.none.iter().map(|term| format!("NOT {term}")));
        }
        Refusal {
            message: format!("{message}: related[] runs one search per combination."),
            searches,
        }
    }
}

/// `terms`, each one search term, with `between` them.
fn joined(terms: &[String], between: &str) -> String {
    let terms: Vec<String> = terms
        .iter()
        .map(|term| quote_search_keyword(term))
        .collect();
    terms.join(between)
}

/// One piece of a keyword: an operator, or the text between two of them.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Or,
    And,
    Not,
    Term(String),
}

/// `text`'s words: runs without whitespace, a quoted phrase part of the word
/// it sits in (`language:"Common Lisp"`). An unpaired quote is an ordinary
/// character.
pub(crate) fn words(text: &str) -> Vec<String> {
    let quotes = text.matches('"').count().is_multiple_of(2);
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in text.chars() {
        quoted ^= quotes && c == '"';
        match words.last_mut() {
            Some(word) if quoted || !c.is_whitespace() => word.push(c),
            _ => words.push(String::new()),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// `keyword` as its operators and the terms between them. An operator is a
/// whole word in capitals, as GitHub spells it, outside quotes; with
/// [`Dash::Excludes`] a lone word behind a `-` is excluded as `NOT` excludes
/// it.
fn tokens(keyword: &str, dash: Dash) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut term: Vec<String> = Vec::new();
    for word in words(keyword) {
        let operator = match word.as_str() {
            "OR" => Token::Or,
            "AND" => Token::And,
            "NOT" => Token::Not,
            _ => {
                term.push(word);
                continue;
            }
        };
        close(&mut term, &mut tokens, dash);
        tokens.push(operator);
    }
    close(&mut term, &mut tokens, dash);
    tokens
}

/// Ends the `term` collected word by word, if any, as one of `tokens`.
fn close(term: &mut Vec<String>, tokens: &mut Vec<Token>, dash: Dash) {
    if dash == Dash::Excludes
        && let [lone] = term.as_slice()
        && let Some(excluded) = excluded(lone)
    {
        tokens.push(Token::Not);
        tokens.push(Token::Term(excluded.to_owned()));
    } else if !term.is_empty() {
        tokens.push(Token::Term(term.join(" ")));
    }
    term.clear();
}

/// The term a `-` excludes (`-client`, `-"http client"`): GitHub's text
/// searches ignore the sign and would require the term instead.
pub(crate) fn excluded(word: &str) -> Option<&str> {
    word.strip_prefix('-')
        .filter(|term| term.starts_with(|c: char| c.is_alphanumeric() || c == '"'))
}

/// `keywords` as one search: each entry ANDed with the others, an entry's
/// own operators applied inside it, an entry that begins or ends with an
/// operator joined to its neighbour (`["a", "OR", "b"]`). An operator without
/// the term it needs, or a term with nothing to search, is refused.
pub(crate) fn parse<S: AsRef<str>>(keywords: &[S], dash: Dash) -> Result<Keywords, KeywordsError> {
    let mut entries: Vec<Vec<Token>> = Vec::new();
    for keyword in keywords {
        let tokens = tokens(keyword.as_ref(), dash);
        let open = |last: &Vec<Token>| !matches!(last.last(), Some(Token::Term(_)) | None);
        let opens = matches!(tokens.first(), Some(Token::Or | Token::And));
        match entries.last_mut() {
            Some(last) if open(last) || opens => last.extend(tokens),
            _ => entries.push(tokens),
        }
    }
    let mut read = Keywords::default();
    for entry in entries {
        let mut alternatives = vec![Vec::new()];
        for term in terms(entry)? {
            match term {
                Read::Alternative => alternatives.push(Vec::new()),
                Read::Excluded(term) => read.none.push(term),
                Read::Wanted(term) => {
                    if let Some(alternative) = alternatives.last_mut() {
                        alternative.push(term);
                    }
                }
            }
        }
        if alternatives.len() == 1 {
            read.all.extend(alternatives.into_iter().flatten());
        } else if alternatives.iter().any(Vec::is_empty) {
            return Err(misplaced());
        } else {
            read.any.push(alternatives);
        }
    }
    Ok(read)
}

/// One step of an entry: a term it wants or excludes, or the `OR` that
/// begins its next alternative.
enum Read {
    Alternative,
    Wanted(String),
    Excluded(String),
}

/// `entry`'s terms in order; a term with nothing to search, and an operator
/// without the term it needs, refuse it.
fn terms(entry: Vec<Token>) -> Result<Vec<Read>, KeywordsError> {
    let mut read = Vec::new();
    // An operator waits for its term, and whether that term is excluded.
    let (mut due, mut not) = (false, false);
    for token in entry {
        match token {
            Token::Term(term) if quote_search_keyword(&term).is_empty() => {
                return Err(KeywordsError(format!(
                    "Keyword `{term}` holds nothing to search: name a word."
                )));
            }
            Token::Term(term) => {
                read.push(if not {
                    Read::Excluded(term)
                } else {
                    Read::Wanted(term)
                });
                (due, not) = (false, false);
            }
            Token::Not if !not => (due, not) = (true, true),
            Token::Or | Token::And if !due && !read.is_empty() => {
                due = true;
                if token == Token::Or {
                    read.push(Read::Alternative);
                }
            }
            Token::Or | Token::And | Token::Not => return Err(misplaced()),
        }
    }
    if due { Err(misplaced()) } else { Ok(read) }
}

fn misplaced() -> KeywordsError {
    KeywordsError("keywords: OR and AND stand between two terms, NOT before one.".to_owned())
}

#[cfg(test)]
mod tests;
