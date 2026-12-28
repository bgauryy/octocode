//! The ripgrep flags a localSearch command takes, read with ripgrep's rules:
//! short flags bundle (`-nw`), a value follows its flag or joins it (`-C2`,
//! `--max-depth=2`), `--` ends the flags, a later case or engine flag wins,
//! and `-A`/`-B` win over `-C` for their own side.

use serde_json::{Map, Value, json};

/// The flags a command takes, for a refusal to name.
const SUPPORTED: &str = "-F -P -i -s -S -w -v | -l --files-without-match -c --count-matches -o | -A -B -C | -t TYPE -g GLOB ('!GLOB' excludes) --hidden --no-ignore -u -uu --max-depth N | -U --multiline-dotall | --sort/--sortr path|modified|accessed|created | --tests=exclude|only | -e PATTERN, then one PATH";

#[derive(Clone, Copy)]
enum Flag {
    Engine(&'static str),
    Case(&'static str),
    WholeWord,
    Invert,
    View(&'static str),
    After,
    Before,
    Context,
    Type,
    Glob,
    Pattern,
    MaxDepth,
    Hidden,
    NoIgnore,
    Unrestricted,
    Multiline,
    Dotall,
    Sort {
        reverse: bool,
    },
    Tests,
    /// `-m N`: a cap on each file's hits ([`Read::readings`]).
    PerFile,
    /// A flag of display or speed: it changes no evidence the reply carries.
    Ignored {
        takes_value: bool,
    },
    Refused(&'static str),
}

impl Flag {
    fn takes_value(self) -> bool {
        matches!(
            self,
            Self::After
                | Self::Before
                | Self::Context
                | Self::Type
                | Self::Glob
                | Self::Pattern
                | Self::MaxDepth
                | Self::Sort { .. }
                | Self::Tests
                | Self::PerFile
                | Self::Ignored { takes_value: true }
        )
    }
}

const RUNS: &str = "runs a program; localSearch reads files only";
const FROM_FILE: &str = "reads its input from a file; write the patterns or globs in the command";
const PER_FILE: &str = "stops each file after N hits; localSearch returns every hit, paged by size: drop it, or list each file once with -l, or count its hits with -c";

fn short(c: char) -> Option<Flag> {
    Some(match c {
        'F' => Flag::Engine("literal"),
        'P' => Flag::Engine("pcre2"),
        'i' => Flag::Case("insensitive"),
        's' => Flag::Case("sensitive"),
        'S' => Flag::Case("smart"),
        'w' => Flag::WholeWord,
        'v' => Flag::Invert,
        'l' => Flag::View("files"),
        'c' => Flag::View("countLines"),
        'o' => Flag::View("matchOnly"),
        'A' => Flag::After,
        'B' => Flag::Before,
        'C' => Flag::Context,
        't' => Flag::Type,
        'g' => Flag::Glob,
        'e' => Flag::Pattern,
        'd' => Flag::MaxDepth,
        '.' => Flag::Hidden,
        'u' => Flag::Unrestricted,
        'U' => Flag::Multiline,
        'n' | 'H' | 'N' | 'I' | 'p' | '0' => Flag::Ignored { takes_value: false },
        'M' | 'j' => Flag::Ignored { takes_value: true },
        'z' => Flag::Refused(RUNS),
        'L' => Flag::Refused("follows symlinks out of the searched scope"),
        'f' => Flag::Refused(FROM_FILE),
        'm' => Flag::PerFile,
        'r' => Flag::Refused("rewrites matches (--replace); localSearch shows what the files hold"),
        'T' => Flag::Refused("has no localSearch form: exclude a type's files with -g '!*.ext'"),
        'a' => Flag::Refused("searches binary files as text; localSearch skips binary files"),
        _ => return None,
    })
}

fn long(name: &str) -> Option<Flag> {
    Some(match name {
        "fixed-strings" => Flag::Engine("literal"),
        "pcre2" => Flag::Engine("pcre2"),
        "ignore-case" => Flag::Case("insensitive"),
        "case-sensitive" => Flag::Case("sensitive"),
        "smart-case" => Flag::Case("smart"),
        "word-regexp" => Flag::WholeWord,
        "invert-match" => Flag::Invert,
        "files-with-matches" => Flag::View("files"),
        "files-without-match" => Flag::View("filesWithout"),
        "count" => Flag::View("countLines"),
        "count-matches" => Flag::View("countMatches"),
        "only-matching" => Flag::View("matchOnly"),
        "after-context" => Flag::After,
        "before-context" => Flag::Before,
        "context" => Flag::Context,
        "type" => Flag::Type,
        "glob" => Flag::Glob,
        "regexp" => Flag::Pattern,
        "max-depth" => Flag::MaxDepth,
        "hidden" => Flag::Hidden,
        "no-ignore" => Flag::NoIgnore,
        "unrestricted" => Flag::Unrestricted,
        "multiline" => Flag::Multiline,
        "multiline-dotall" => Flag::Dotall,
        "sort" => Flag::Sort { reverse: false },
        "sortr" => Flag::Sort { reverse: true },
        "tests" => Flag::Tests,
        "line-number"
        | "with-filename"
        | "no-heading"
        | "heading"
        | "no-config"
        | "column"
        | "no-line-number"
        | "no-filename"
        | "pretty"
        | "trim"
        | "stats"
        | "json"
        | "vimgrep"
        | "null"
        | "max-columns-preview"
        | "no-messages"
        | "line-buffered"
        | "block-buffered"
        | "mmap"
        | "no-mmap" => Flag::Ignored { takes_value: false },
        "color"
        | "colour"
        | "colors"
        | "max-columns"
        | "threads"
        | "context-separator"
        | "field-context-separator"
        | "field-match-separator"
        | "path-separator"
        | "hyperlink-format" => Flag::Ignored { takes_value: true },
        "pre" | "pre-glob" | "hostname-bin" | "search-zip" => Flag::Refused(RUNS),
        "follow" => Flag::Refused("follows symlinks out of the searched scope"),
        "file" | "ignore-file" => Flag::Refused(FROM_FILE),
        "max-count" => Flag::PerFile,
        "files" => Flag::Refused("lists files without searching: list a tree with structureSearch"),
        "replace" | "passthru" | "passthrough" => Flag::Refused(
            "rewrites or passes through output (--replace, --passthru); localSearch shows what the files hold",
        ),
        "type-not" => {
            Flag::Refused("has no localSearch form: exclude a type's files with -g '!*.ext'")
        }
        "text" | "binary" => {
            Flag::Refused("searches binary files as text; localSearch skips binary files")
        }
        _ => return None,
    })
}

#[derive(Clone, Default)]
pub(super) struct Read {
    patterns: Vec<String>,
    positional: Vec<String>,
    engine: Option<&'static str>,
    case: Option<&'static str>,
    whole_word: bool,
    invert: bool,
    views: Vec<&'static str>,
    after: Option<u64>,
    before: Option<u64>,
    context: Option<u64>,
    types: Vec<String>,
    include: Vec<String>,
    exclude: Vec<String>,
    hidden: bool,
    no_ignore: bool,
    unrestricted: u8,
    max_depth: Option<u64>,
    multiline: bool,
    dotall: bool,
    sort: Option<Value>,
    tests: Option<String>,
    /// Whether the command caps each file's hits (`-m N`).
    per_file: bool,
}

/// What a command the caller wrote is read as when no one row states it:
/// one command per path it names, its cap on each file's hits left out.
pub(super) struct Readings {
    pub(super) commands: Vec<Read>,
    pub(super) uncapped: bool,
}

fn unsupported(flag: &str) -> String {
    format!("{flag} is unsupported in rgCommand. It takes: {SUPPORTED}.")
}

fn number(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("{flag} takes a number of lines or levels, not '{value}'."))
}

/// The words of a command, the program name gone, read as flags and
/// positionals.
pub(super) fn read(words: &[String]) -> Result<Read, String> {
    read_inner(words, false).map(|(read, _)| read)
}

pub(super) fn without_follow(words: &[String]) -> Option<Read> {
    let (read, dropped) = read_inner(words, true).ok()?;
    dropped.then_some(read)
}

fn read_inner(words: &[String], drop_follow: bool) -> Result<(Read, bool), String> {
    let mut read = Read::default();
    let mut dropped = false;
    let mut words = words.iter();
    let mut flags_end = false;
    while let Some(word) = words.next() {
        if flags_end || !word.starts_with('-') {
            read.positional.push(word.clone());
            continue;
        }
        if word == "-" {
            return Err("rgCommand reads files, not stdin: name a path instead of -.".to_owned());
        }
        if word == "--" {
            flags_end = true;
            continue;
        }
        if let Some(body) = word.strip_prefix("--") {
            let (name, joined) = match body.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (body, None),
            };
            let flag = long(name).ok_or_else(|| unsupported(word))?;
            if drop_follow && name == "follow" && joined.is_none() {
                dropped = true;
                continue;
            }
            let value = if flag.takes_value() {
                Some(match joined {
                    Some(value) => value,
                    None => words
                        .next()
                        .cloned()
                        .ok_or(format!("{word} needs a value."))?,
                })
            } else {
                if joined.is_some() && !matches!(flag, Flag::Refused(_)) {
                    return Err(format!(
                        "--{name} takes no value; remove '=...' (drop --{name} to keep the default)."
                    ));
                }
                None
            };
            read.apply(&format!("--{name}"), flag, value)?;
            continue;
        }
        let cluster: Vec<char> = word.chars().skip(1).collect();
        for (at, c) in cluster.iter().enumerate() {
            let shown = format!("-{c}");
            let flag = short(*c).ok_or_else(|| unsupported(&shown))?;
            if drop_follow && *c == 'L' {
                dropped = true;
                continue;
            }
            if flag.takes_value() {
                let rest: String = cluster[at + 1..].iter().collect();
                let value = if rest.is_empty() {
                    words
                        .next()
                        .cloned()
                        .ok_or(format!("{shown} needs a value."))?
                } else {
                    rest
                };
                read.apply(&shown, flag, Some(value))?;
                break;
            }
            read.apply(&shown, flag, None)?;
        }
    }
    Ok((read, dropped))
}

/// The sort key ripgrep names and the field value localSearch gives it.
const SORT_KEYS: [(&str, &str); 4] = [
    ("path", "path"),
    ("modified", "modifiedAt"),
    ("accessed", "accessedAt"),
    ("created", "createdAt"),
];

/// A row's `sort` as `--sort`/`--sortr` words: ripgrep's `--sort` is
/// ascending, `--sortr` descending; localSearch's time keys default to
/// descending and `path` to ascending.
pub(super) fn sort_words(sort: &Value) -> Result<Vec<String>, String> {
    let by = sort
        .get("by")
        .and_then(Value::as_str)
        .unwrap_or("traversal");
    if by == "traversal" {
        return Ok(Vec::new());
    }
    let key = SORT_KEYS
        .iter()
        .find(|(_, field)| *field == by)
        .map(|(key, _)| *key)
        .ok_or_else(|| format!("sort by {by} has no rg flag"))?;
    let descending = match sort.get("order").and_then(Value::as_str) {
        Some(order) => order == "desc",
        None => by != "path",
    };
    let flag = if descending { "--sortr" } else { "--sort" };
    Ok(vec![flag.to_owned(), key.to_owned()])
}

impl Read {
    fn apply(&mut self, shown: &str, flag: Flag, value: Option<String>) -> Result<(), String> {
        let value = value.unwrap_or_default();
        match flag {
            Flag::Engine(engine) => self.engine = Some(engine),
            Flag::Case(case) => self.case = Some(case),
            Flag::WholeWord => self.whole_word = true,
            Flag::Invert => self.invert = true,
            Flag::View(view) => {
                if !self.views.contains(&view) {
                    self.views.push(view);
                }
            }
            Flag::After => self.after = Some(number(shown, &value)?),
            Flag::Before => self.before = Some(number(shown, &value)?),
            Flag::Context => self.context = Some(number(shown, &value)?),
            Flag::Type => self.types.push(value),
            Flag::Glob => match value.strip_prefix('!') {
                Some(excluded) => self.exclude.push(excluded.to_owned()),
                None => self.include.push(value),
            },
            Flag::Pattern => self.patterns.push(value),
            Flag::MaxDepth => {
                let depth = number(shown, &value)?;
                if depth == 0 {
                    return Err(format!(
                        "{shown} 0 searches only the named path itself: read a file with localFetch, or give 1 or more."
                    ));
                }
                self.max_depth = Some(depth);
            }
            Flag::Hidden => self.hidden = true,
            Flag::NoIgnore => self.no_ignore = true,
            Flag::Unrestricted => self.unrestricted = self.unrestricted.saturating_add(1),
            Flag::Multiline => self.multiline = true,
            Flag::Dotall => self.dotall = true,
            Flag::Sort { reverse } => {
                if value == "none" {
                    self.sort = None;
                } else {
                    let field = SORT_KEYS
                        .iter()
                        .find(|(key, _)| *key == value)
                        .map(|(_, field)| *field)
                        .ok_or(format!(
                            "{shown} takes path, modified, accessed or created, not '{value}'."
                        ))?;
                    let order = if reverse { "desc" } else { "asc" };
                    self.sort = Some(json!({"by": field, "order": order}));
                }
            }
            Flag::Tests => {
                if !matches!(value.as_str(), "include" | "exclude" | "only") {
                    return Err(format!(
                        "--tests takes include, exclude or only (test files and dirs by convention, Rust #[cfg(test)] items), not '{value}'."
                    ));
                }
                self.tests = Some(value);
            }
            Flag::PerFile => {
                number(shown, &value)?;
                self.per_file = true;
            }
            Flag::Ignored { .. } => {}
            Flag::Refused(why) => return Err(format!("{shown} {why}.")),
        }
        Ok(())
    }

    /// Whether rg's `-c` of `patterns` counts matches, not lines: under
    /// `-U`, when a pattern can match a line break (`rg --help`, `-c/--count`:
    /// "equivalent to --count-matches"; PCRE2 always), unless inverted (rg
    /// counts the lines it prints). Such a command is the count-matches
    /// search.
    fn counts_matches(&self, patterns: &[String]) -> bool {
        use octocode_engine::types::{PatternSyntax, TextSearchOptions};
        let syntax = match self.engine {
            Some("literal") => PatternSyntax::Literal,
            Some("pcre2") => PatternSyntax::Pcre2,
            _ => PatternSyntax::Regex,
        };
        self.multiline
            && !self.invert
            && patterns.iter().any(|pattern| {
                octocode_engine::search::text_search::spans_line_breaks(&TextSearchOptions {
                    pattern: pattern.clone(),
                    syntax,
                    whole_word: Some(self.whole_word),
                    multiline: Some(true),
                    multiline_dotall: Some(self.dotall),
                    ..TextSearchOptions::default()
                })
            })
    }

    /// The command without its cap on each file's hits, once per path it
    /// names; `None` when it caps none and names one path or none.
    pub(super) fn readings(mut self) -> Option<Readings> {
        let uncapped = std::mem::take(&mut self.per_file);
        let commands = match self.clone().per_path() {
            Some(commands) => commands,
            None if uncapped => vec![self],
            None => return None,
        };
        Some(Readings { commands, uncapped })
    }

    /// The command once per path it names, in their order; `None` when it
    /// names one or none. A path named again (`src src/`) is searched once:
    /// its second answer would repeat the first.
    fn per_path(self) -> Option<Vec<Self>> {
        let first = usize::from(self.patterns.is_empty());
        if self.positional.len() <= first + 1 {
            return None;
        }
        let (pattern, paths) = self.positional.split_at(first);
        let mut seen = std::collections::HashSet::new();
        let distinct = paths.iter().filter(|path| {
            let folder = path.strip_suffix('/').unwrap_or(path);
            seen.insert(folder.strip_prefix("./").unwrap_or(folder))
        });
        let one = |path: &String| Self {
            positional: pattern.iter().chain([path]).cloned().collect(),
            ..self.clone()
        };
        Some(distinct.map(one).collect())
    }

    /// The localSearch query the flags and positionals state.
    pub(super) fn into_row(mut self) -> Result<Map<String, Value>, String> {
        let mut patterns = if self.patterns.is_empty() {
            if self.positional.is_empty() {
                return Err(format!(
                    "rgCommand names no pattern: write rg [flags] PATTERN [PATH]. It takes: {SUPPORTED}."
                ));
            }
            vec![self.positional.remove(0)]
        } else {
            std::mem::take(&mut self.patterns)
        };
        if self.positional.len() > 1 {
            let most = crate::contracts::schema_facts::batch_limit(crate::id::ToolId::LocalSearch)
                .map(|limit| format!(", and a call takes at most {limit} queries in all"))
                .unwrap_or_default();
            return Err(format!(
                "rgCommand searches one path per query: each path is a query{most} (paths given: {}: {}).",
                self.positional.len(),
                self.positional.join(", ")
            ));
        }
        if self.per_file {
            return Err(format!("-m {PER_FILE}."));
        }
        if self.views.len() > 1 {
            return Err(
                "Give one of -l, --files-without-match, -c, --count-matches or -o.".to_owned(),
            );
        }
        if self.types.len() > 1 {
            return Err("Give one -t TYPE; add more file kinds with -g '*.ext'.".to_owned());
        }
        if self.unrestricted > 2 {
            return Err(
                "-uuu searches binary files as text; localSearch skips binary files: use -uu."
                    .to_owned(),
            );
        }
        if self.dotall && !self.multiline {
            return Err("--multiline-dotall needs -U.".to_owned());
        }
        let view = match self.views.first().copied() {
            Some("countLines") if self.counts_matches(&patterns) => Some("countMatches"),
            view => view,
        };
        let context = self.context.is_some() || self.after.is_some() || self.before.is_some();
        if context && view.is_some() {
            return Err(
                "-A/-B/-C show lines around matching lines: drop them, or drop -l, -c, --count-matches, --files-without-match or -o."
                    .to_owned(),
            );
        }
        // An empty pattern matches every line, whatever stands beside it.
        let lines = !matches!(view, Some("countMatches" | "matchOnly")) && !self.whole_word;
        if !lines && patterns.iter().any(String::is_empty) {
            return Err(
                "An empty pattern has no hit to count or show; use -c '' to count matching lines."
                    .to_owned(),
            );
        }
        if lines && patterns.iter().any(String::is_empty) {
            patterns = vec!["^".to_owned()];
            self.engine = None;
        }
        let mut row = Map::new();
        let mut put = |field: &str, value: Value| {
            row.insert(field.to_owned(), value);
        };
        put("matchString", json!(patterns));
        if let Some(path) = self.positional.pop() {
            put("path", json!(path));
        }
        put("regexEngine", json!(self.engine.unwrap_or("rust")));
        put("caseMode", json!(self.case.unwrap_or("sensitive")));
        if self.whole_word {
            put("wholeWord", json!(true));
        }
        if self.invert {
            put("invertMatch", json!(true));
        }
        if let Some(view) = view {
            put("view", json!(view));
        }
        if context {
            let around = self.context.unwrap_or(0);
            put(
                "contextLines",
                json!({
                    "before": self.before.unwrap_or(around),
                    "after": self.after.unwrap_or(around),
                }),
            );
        }
        if let Some(kind) = self.types.pop() {
            put("fileType", json!(kind));
        }
        if !self.include.is_empty() {
            put("include", json!(self.include));
        }
        if !self.exclude.is_empty() {
            put("exclude", json!(self.exclude));
        }
        if self.hidden || self.unrestricted >= 2 {
            put("includeHidden", json!(true));
        }
        if self.no_ignore || self.unrestricted >= 1 {
            put("includeIgnored", json!(true));
        }
        if let Some(depth) = self.max_depth {
            put("maxDepth", json!(depth));
        }
        if self.multiline {
            put(
                "multiline",
                json!(if self.dotall { "dotall" } else { "on" }),
            );
        }
        if let Some(sort) = self.sort {
            put("sort", sort);
        }
        if let Some(tests) = self.tests {
            put("testCode", json!(tests));
        }
        Ok(row)
    }
}
