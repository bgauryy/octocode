//! localSearch's query as agents write it: one ripgrep command line, the
//! `rgCommand` field. The engine runs the structured query its contract
//! checks; this module is the one translation between the two.
//!
//! - [`decode`] reads a command into the query's fields: ripgrep's flags,
//!   with ripgrep's defaults (a regex, case-sensitive), plus `--tests`. It
//!   refuses shell syntax (no shell runs: a pipe, a redirect or a variable
//!   would mean something it cannot do) and the flags a local search does
//!   not take: ones that run programs, follow links out of scope, read
//!   patterns or ignore rules from a file, or reshape the output.
//! - [`encode`] writes a query the engine emits (a related call, a restart)
//!   as the shortest command that decodes to the same search.
//!
//! Masking secrets before matching, paging and the withheld-path report stay
//! the engine's: a command chooses what to search, never how it is read.

use serde_json::{Map, Value};

mod flags;
mod words;

/// The query field a localSearch row states its command in.
pub const FIELD: &str = "rgCommand";

/// Why a command did not read, or a query has no command: what to change,
/// said for the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgCommandError(String);

impl std::fmt::Display for RgCommandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RgCommandError {}

impl From<String> for RgCommandError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for RgCommandError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

/// The command's search as localSearch query fields, or what to change.
pub fn decode(command: &str) -> Result<Map<String, Value>, RgCommandError> {
    let mut words = words::split(command)?;
    if words.first().is_none_or(|first| first != "rg") {
        return Err(NOT_RG.into());
    }
    words.remove(0);
    Ok(flags::read(&words)?.into_row()?)
}

/// The commands a command is read as, each one row's, and whether its cap
/// on each file's hits was left out.
pub(crate) struct Readings {
    pub(crate) commands: Vec<String>,
    pub(crate) uncapped: bool,
}

/// A command no one row states as the commands that answer it: one per
/// distinct path it names, in their order, and none capped (`-m 5`), since a
/// reply pages every hit. `None` for a command one row states, and for one
/// that does not read.
pub(crate) fn readings(command: &str) -> Option<Readings> {
    let words = words::split(command).ok()?;
    let (program, rest) = words.split_first()?;
    if program != "rg" {
        return None;
    }
    let read = flags::read(rest).ok()?.readings()?;
    let commands = read
        .commands
        .into_iter()
        .map(|one| encode(&one.into_row().ok()?).ok())
        .collect::<Option<_>>()?;
    Some(Readings {
        commands,
        uncapped: read.uncapped,
    })
}

/// Another search program's command (`grep -w x src`) as rg's: the same
/// words after rg, when they read as rg's flags, pattern and path; written
/// as [`encode`] states that search; a grep's recursion flags are dropped
/// ([`recursive_dropped`]). An rg command that follows links is repaired by
/// dropping that switch. `None` when no repair applies or the result cannot read.
pub(crate) fn mended(command: &str) -> Option<String> {
    let words = words::split(command).ok()?;
    let (program, rest) = words.split_first()?;
    if program == "rg" {
        return encode(&flags::without_follow(rest)?.into_row().ok()?).ok();
    }
    if !SEARCHERS.contains(&program.as_str()) {
        return None;
    }
    let rest = recursive_dropped(program, rest);
    encode(&flags::read(&rest).ok()?.into_row().ok()?).ok()
}

/// `words` without the recursion flags of a grep (`-r`, `-R`, `--recursive`,
/// `--dereference-recursive`, alone or inside a cluster such as `-rn`):
/// rg walks directories by default, and its own `-r` is `--replace`. Another
/// program's words stay as they are, as does a cluster that holds a flag
/// taking a value (`-e`, `-A`, ...), whose letters may be that value.
fn recursive_dropped(program: &str, words: &[String]) -> Vec<String> {
    if !matches!(program, "grep" | "egrep" | "fgrep") {
        return words.to_vec();
    }
    const TAKES_VALUE: &str = "efmABCdD";
    words
        .iter()
        .filter_map(|word| {
            if matches!(word.as_str(), "--recursive" | "--dereference-recursive") {
                return None;
            }
            let cluster = word.strip_prefix('-').filter(|rest| {
                !rest.starts_with('-')
                    && !rest.is_empty()
                    && rest.chars().all(|letter| letter.is_ascii_alphabetic())
                    && !rest.contains(|letter| TAKES_VALUE.contains(letter))
            });
            let Some(cluster) = cluster else {
                return Some(word.clone());
            };
            let kept: String = cluster
                .chars()
                .filter(|l| !matches!(l, 'r' | 'R'))
                .collect();
            (!kept.is_empty()).then(|| format!("-{kept}"))
        })
        .collect()
}

/// Whether `command`, which reads as one search, can run over no path: a
/// pattern of it does not compile or needs `-U`, or its `-t` names no file
/// type. The refusal is the command's, the same for each path it names.
pub(crate) fn runs_nowhere(command: &str) -> bool {
    use octocode_engine::search::{file_types, text_pattern};
    let Ok(row) = decode(command) else {
        return true;
    };
    let text = |field: &str| row.get(field).and_then(Value::as_str);
    if text("fileType").is_some_and(|name| file_types::select_file_type(name).is_err()) {
        return true;
    }
    let (literal, pcre2) = match text("regexEngine") {
        Some("literal") => (true, false),
        Some("pcre2") => (false, true),
        _ => (false, false),
    };
    row.get("matchString")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|pattern| {
            !text_pattern::validate_text_pattern(pattern, literal, pcre2).valid
                || (text("multiline").is_none()
                    && text_pattern::matches_line_break(pattern, literal))
        })
}

/// The programs whose command line reads as rg's once rg takes their place:
/// a pattern, then a path, with flags rg spells alike (`-w`, `-i`, `-l`).
const SEARCHERS: [&str; 5] = ["grep", "egrep", "fgrep", "ag", "ack"];

/// The pattern a repaired command shows where the row named none: the word
/// the usage line (`rg [flags] PATTERN [PATH]`) names it by.
pub(crate) const PATTERN: &str = "PATTERN";

/// The refusal of a command that does not open with `rg`: the field holds
/// one ripgrep command, never another program's.
const NOT_RG: &str =
    "rgCommand is one ripgrep command: start it with rg, as rg [flags] PATTERN [PATH].";

/// Regex syntax in a literal term: without it the term matches as a regex
/// exactly as it does literally, so its command needs no `-F`.
pub(crate) fn has_regex_syntax(term: &str) -> bool {
    term.chars().any(|c| "\\.+*?()|[]{}^$".contains(c))
}

/// The walk switches a command states as one flag each: the field set on,
/// and its flag.
pub const WALK_SWITCHES: [(&str, &str); 2] = [
    ("includeHidden", "--hidden"),
    ("includeIgnored", "--no-ignore"),
];

/// The fields a command states; anything else a row holds has no flag.
const STATED: [&str; 17] = [
    "matchString",
    "path",
    "regexEngine",
    "caseMode",
    "wholeWord",
    "invertMatch",
    "view",
    "contextLines",
    "fileType",
    "include",
    "exclude",
    "includeHidden",
    "includeIgnored",
    "maxDepth",
    "multiline",
    "sort",
    "testCode",
];

/// `row` (a localSearch query, defaults stated or left out) as the command
/// [`decode`] reads back as the same search.
pub fn encode(row: &Map<String, Value>) -> Result<String, RgCommandError> {
    if let Some(field) = row.keys().find(|field| !STATED.contains(&field.as_str())) {
        return Err(
            format!("{field} has no rg flag: a localSearch command cannot state it").into(),
        );
    }
    let terms: Vec<&str> = row
        .get("matchString")
        .and_then(Value::as_array)
        .map(|terms| terms.iter().filter_map(Value::as_str).collect())
        .filter(|terms: &Vec<&str>| !terms.is_empty())
        .ok_or("a localSearch command needs matchString terms")?;
    let text = |field: &str| row.get(field).and_then(Value::as_str);
    let on = |field: &str| row.get(field).and_then(Value::as_bool).unwrap_or(false);
    let mut out = vec!["rg".to_owned()];
    let mut flag = |word: &str| out.push(word.to_owned());
    match text("view").unwrap_or("content") {
        "content" => {}
        "files" => flag("-l"),
        "filesWithout" => flag("--files-without-match"),
        "countLines" => flag("-c"),
        "countMatches" => flag("--count-matches"),
        "matchOnly" => flag("-o"),
        other => return Err(format!("view {other} has no rg flag").into()),
    }
    match text("regexEngine").unwrap_or("literal") {
        "literal" if terms.iter().any(|term| has_regex_syntax(term)) => flag("-F"),
        "pcre2" => flag("-P"),
        _ => {}
    }
    let upper = terms
        .iter()
        .filter(|term| term.chars().any(char::is_uppercase))
        .count();
    match text("caseMode").unwrap_or("smart") {
        "insensitive" => flag("-i"),
        "smart" if upper == 0 => flag("-i"),
        "smart" if upper < terms.len() => flag("-S"),
        _ => {}
    }
    if on("wholeWord") {
        flag("-w");
    }
    if on("invertMatch") {
        flag("-v");
    }
    match text("multiline").unwrap_or("off") {
        "on" => flag("-U"),
        "dotall" => {
            flag("-U");
            flag("--multiline-dotall");
        }
        _ => {}
    }
    let mut words = Vec::new();
    if let Some(context) = row.get("contextLines") {
        let side = |name: &str| context.get(name).and_then(Value::as_u64).unwrap_or(0);
        let (before, after) = (side("before"), side("after"));
        if before == after && before > 0 {
            words.extend(["-C".to_owned(), before.to_string()]);
        } else {
            if before > 0 {
                words.extend(["-B".to_owned(), before.to_string()]);
            }
            if after > 0 {
                words.extend(["-A".to_owned(), after.to_string()]);
            }
        }
    }
    if let Some(kind) = text("fileType") {
        words.extend(["-t".to_owned(), kind.to_owned()]);
    }
    for (field, prefix) in [("include", ""), ("exclude", "!")] {
        for glob in row
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(glob) = glob.as_str() {
                words.extend(["-g".to_owned(), format!("{prefix}{glob}")]);
            }
        }
    }
    for (field, word) in WALK_SWITCHES {
        if on(field) {
            words.push(word.to_owned());
        }
    }
    if let Some(depth) = row.get("maxDepth").and_then(Value::as_u64) {
        words.extend(["--max-depth".to_owned(), depth.to_string()]);
    }
    if let Some(sort) = row.get("sort") {
        words.extend(flags::sort_words(sort)?);
    }
    match text("testCode").unwrap_or("include") {
        "include" => {}
        scope => words.push(format!("--tests={scope}")),
    }
    out.extend(words);
    let path = text("path").filter(|path| *path != ".");
    let dashed = |word: &str| word.starts_with('-');
    if let [term] = terms.as_slice()
        && !dashed(term)
    {
        if path.is_some_and(dashed) {
            out.push("--".to_owned());
        }
        out.push((*term).to_owned());
    } else {
        for term in &terms {
            out.extend(["-e".to_owned(), (*term).to_owned()]);
        }
        if path.is_some_and(dashed) {
            out.push("--".to_owned());
        }
    }
    out.extend(path.map(str::to_owned));
    Ok(out
        .iter()
        .map(|word| words::quoted(word))
        .collect::<Vec<_>>()
        .join(" "))
}

#[cfg(test)]
mod tests;
