//! The known secret formats: one ordered list of provider token shapes,
//! private-key armors, connection strings and well-known credential keys
//! with a fixed value shape. Plain data, also read by the engine build script
//! to derive the detector's prescan gate. Each child module holds one
//! contiguous slice of the order; [`PATTERNS`] joins them.
//!
//! A pattern names a format, never a guess: no rule judges a value by its
//! length, entropy or look. The name-led slices are `labelled_values` and
//! `written_values`: a key that says it holds a password, secret or token,
//! assigned a literal that is no version or dependency specifier (a package name may end in a
//! label: `"jsonwebtoken": "^9.0.2"` holds no token).
//! A match redacts its `secret` capture group (or `secret_…`, one per branch
//! of an alternation) when it has one, else the whole match: an assignment
//! keeps its name, quotes and operator. A match whose `template` group took
//! part hides nothing: that branch spells a value that only stands for a
//! secret (`url_password!`).
//!
//! A pattern's left word boundary keeps a shape from matching inside a longer
//! word. A token a vendor opens with its own tag (`ghp_`, `glpat-`, `AKIA`) is
//! a secret wherever it starts, glued to letters, digits or `_` (minified
//! text, `Bearerghp_…`), so its pattern spells no left boundary; a token of
//! fixed length likewise spells no trailing `\b`. AWS key IDs keep theirs:
//! dropping it adds matches inside base64.

/// The header lines an armor may carry between its BEGIN line and its body
/// (PEM's `Proc-Type:` and `DEK-Info:`, PGP's `Version:` and `Comment:`, RFC
/// 4716's `Comment:` continued by a closing `\`), then the blank line that
/// ends them: they name the key and hold none of it, so a body's `secret`
/// group starts after them. A header holds no run of the armor's dashes, so it
/// is read to its own armor's end at most.
macro_rules! armor_headers {
    () => {
        r"(?:[ \t]*[A-Za-z][A-Za-z0-9_-]*:(?:(?:-{0,3}[^-\r\n])*-{0,3}\\\r?\n)*(?:-{0,3}[^-\r\n])*-{0,3}\r?\n)*(?:[ \t]*\r?\n)?"
    };
}

/// What ends a base64 run of a key written in source: a line end, or the
/// quoting, comment marks, concatenation and line continuation a key pasted
/// into code carries.
macro_rules! key_gap {
    () => {
        r###"(?:[ \t]*(?:\r?\n|["'`+,;*#>|\\]))+[ \t]*"###
    };
}

/// Key lines: base64 runs, each followed by a gap, or by blanks alone when
/// the run is longer than a few bytes (a key folded onto one line).
macro_rules! key_lines {
    () => {
        concat!(
            r###"(?:[A-Za-z0-9+/=]{16,}[ \t]+|[A-Za-z0-9+/=]+"###,
            key_gap!(),
            r###")*?(?:[A-Za-z0-9+/=]+)?"###
        )
    };
}

/// The body of a private-key armor, in the lines a key is written in: key
/// lines ([`key_lines!`]), after a gap, or after lines of words of its own
/// (a comment under the armor) that a line of key then follows. Code is none
/// of it (`";\nconst FOOTER = "`), so a BEGIN literal and an END literal in
/// two statements enclose no key, and the match ends where the shape does.
/// Lazy: the armor's own line break stays outside the capture. The words
/// hold no run of the armor's dashes, so a match never runs from one armor
/// across another.
macro_rules! key_body {
    () => {
        concat!(
            r###"(?:(?:"###,
            key_gap!(),
            r###")?"###,
            key_lines!(),
            r###"|(?:"###,
            key_gap!(),
            r###")?(?:[ \t]*(?:-{0,3}[^-\r\n])*-{0,3}\r?\n)+[ \t]*[A-Za-z0-9+/=]{16,}(?:"###,
            key_gap!(),
            r###")?"###,
            key_lines!(),
            r###")"###
        )
    };
}

/// A word that only stands for a secret, spelled without a quote or a blank.
macro_rules! placeholder_word {
    () => {
        r###"(?-i:\\*\$[A-Z_][A-Z0-9_]*)|%s|%\([A-Za-z0-9_]+\)s|\[REDACTED[^\] \t-\r"'`]*\]|(?:pass(?:word|wd)|pwd|secret|token|api_?key|client_?secret|private_?key|secret_?key)|changeme|true|false|null|none|nil|void|yes|no|on|off|[0-9]{1,4}|pk\.eyJ[A-Za-z0-9_.-]+|pk_(?:live|test)_[A-Za-z0-9_]+"###
    };
}

/// A path, which names where a secret lies. It holds no blank, no backtick and
/// none of `$ends`, what ends the value.
macro_rules! path {
    ($ends:literal) => {
        concat!(r"[/~.][^ \t-\r`", $ends, "]*")
    };
}

/// What names the variable of an interpolation that writes a default, and the
/// operator before the default: any name and `:`, `:-` or `:=`, or a shell's
/// variable in capitals and `-` or `=` alone (`${DB_PASS-…}`). A name with a
/// small letter may hold the `-` itself (`${db-password}`).
macro_rules! default_name {
    ($quotes:literal) => {
        concat!(
            r"(?:[^{} \t-\r:",
            $quotes,
            r"]+:[-=]?|(?-i:[A-Z0-9_]+)[-=])"
        )
    };
}

/// An interpolation: `${X}`, or `${X:default}` ([`default_name!`]) whose
/// default is itself a placeholder or under four bytes; a lookup `${env:HOME}`,
/// `${vault:path}` names a source and holds no default. It holds none of
/// `$quotes`, what ends the value: the text after a value never makes a
/// placeholder of it.
macro_rules! interpolation {
    ($quotes:literal) => {
        concat!(
            r"\\*\$\{(?:env|sys|ctx|java|jndi|date|file|docker|main|web|base64|lower|upper|bundle|properties|ref|op|vault|secret|secrets|ssm|aws|gcp|azure|k8s|kube|sm):[^{} \t-\r",
            $quotes,
            // A name: with no `-` or `=`, or with one that no shell variable in
            // capitals stands before.
            r"]*\}|\\*\$\{(?:[^{} \t-\r:=\-",
            $quotes,
            r"]+\}|[^{} \t-\r:=\-",
            $quotes,
            r"]*(?-i:[^{} \t-\r:=\-A-Z0-9_",
            $quotes,
            r"])[^{} \t-\r:",
            $quotes,
            r"]*\}|[-=][^{} \t-\r:",
            $quotes,
            r"]*\}|(?:[^{} \t-\r:",
            $quotes,
            "]+:-?|(?-i:[A-Z0-9_]+)[-=])(?:",
            placeholder_word!(),
            "|",
            path!(r###"{}"'"###),
            r"|<[^<>{} \t-\r",
            $quotes,
            r"]+>|[^{} \t-\r",
            $quotes,
            r"]{0,3})\})"
        )
    };
}

/// A URL's user and the `:` after it. It ends where the URL does: none of its
/// characters is a quote, a blank, a `/` or an `@`, so the text after a URL that
/// names no user is never read as one. An interpolation or a placeholder in it
/// (`${DB_USER:-app}`, `{{ user }}`, `<user>`) closes itself.
macro_rules! url_user {
    ($times:literal) => {
        concat!(
            r###"(?:\\*\$\{[^{}@\s"'`]*\}|\{\{[^{}@\r\n]*\}\}|<[^<>@\r\n]*>|\\+\$|[^\\/\s:@"'`])"###,
            $times,
            ":"
        )
    };
}

/// A password with a raw `/` in it (`hunter2/x9@db`). What stands before its
/// first `/` holds more than digits, so it is no port (`host:8080/@scope`), and
/// no mark of a template, an IPv6 address or a query.
macro_rules! slashed_password {
    () => {
        concat!(
            "[0-9]*",
            slashed_password!(@byte),
            "(?:[0-9]|",
            slashed_password!(@byte),
            ")*(?:/(?:[0-9]|",
            slashed_password!(@byte),
            ")*)+"
        )
    };
    (@byte) => {
        r###"(?:[^0-9/\s@"'`\\?#(){}<>\[\]$,;%:*]|%[0-9A-Fa-f]{2})"###
    };
}

/// A URL's userinfo password and the `@` after it: the `template` branch when it
/// is wholly an interpolation ([`interpolation!`]) or a template placeholder
/// (an environment variable's `$VAR` in capitals even where the pattern ignores
/// case, `{{…}}`, `<…>`, `%s`, `%(name)s`), which names where the secret comes
/// from and holds none of it, or the word a guide writes for a port
/// (`http://host:PORT/@scope`); the literal default an interpolation writes; else
/// `secret`, spelled by `$secret` (a class and its repetition) or a run that
/// holds an interpolation beside other characters; or the literal an expression
/// falls back to (`${process.env.PW || "…"}`). As in [`url_user!`], a quote,
/// a blank, a `/` or an `@` ends it, but a raw `/` ([`slashed_password!`]).
macro_rules! url_password {
    ($secret:literal) => {
        concat!(
            r"(?:(?P<template>(?i:",
            interpolation!("@"),
            r###")|(?-i:\\*\$[A-Z_][A-Z0-9_]*)|\{\{[^{}@\r\n]+\}\}|<[^<>@\r\n]+>|%s|%\([A-Za-z_][A-Za-z0-9_]*\)s|(?i:port)/[^\s@"'`]*)|"###,
            r###"\\*\$\{[^{}@\r\n"'`]*(?:\|\||\?\?)[ \t]*\\*["'`](?P<secret_fallback>[^{}@/\s"'`\\]{4,})\\*["'`]\}|"###,
            r"\\*\$\{",
            default_name!("@"),
            r"(?P<secret_default>[^{}@\s\x22'`]{4,})\}|(?P<secret>",
            $secret,
            "|",
            slashed_password!(),
            r###"|[^{}@/\s"'`\\]*(?:\\*\$\{[^{}@\s"'`]*\}[^{}@/\s"'`\\]*)+))@"###
        )
    };
}

mod ai_and_analytics;
mod auth_and_cloud;
mod dev_tooling;
mod git_hosting;
mod keys_and_databases;
// Its macros spell the keys and the operators `written_values` reads too.
#[macro_use]
mod labelled_values;
mod observability_and_payments;
mod platforms;
mod workspace_and_messaging;
mod written_values;

#[derive(Debug, Clone, Copy)]
pub(crate) struct SecretPattern {
    pub name: &'static str,
    pub regex: &'static str,
}

impl SecretPattern {
    /// Whether the pattern reads a text's escapes itself: it spells one of a
    /// blank (`\\n`, `\\+[nr]`), and no branch of it opens at a word's start,
    /// which an escape hides from it. Any other pattern reads an escaped line
    /// break or tab as the blank it stands for, so its prescan words hold none.
    pub(crate) fn reads_escapes(&self) -> bool {
        let regex = self.regex.strip_prefix("(?i)").unwrap_or(self.regex);
        let at_a_word =
            regex.starts_with(r"\b") || regex.contains(r"|\b") || regex.contains(r"(?:\b");
        !at_a_word
            && regex.split(r"\\").skip(1).any(|after_slash| {
                after_slash
                    .trim_start_matches(['+', '*', '{', '}', ',', '1', '2', '[', '"', '\''])
                    .starts_with(['n', 'r', 't'])
            })
    }
}

/// The grammar of versions and dependency specifiers a labelled rule takes
/// as a value that hides nothing, for the tests that compare the rules with
/// and without it.
#[cfg(test)]
pub(crate) const VERSION_OR_SPECIFIER: &str = labelled_values::VERSION_OR_SPECIFIER;

/// Secret patterns in evaluation order; a pattern's index is its identity.
pub(crate) static PATTERNS: &[SecretPattern] = &join::<PATTERN_COUNT>(&SLICES);

/// How many patterns [`PATTERNS`] holds.
pub(crate) const PATTERN_COUNT: usize = total(&SLICES);

/// The slices of [`PATTERNS`], in evaluation order.
const SLICES: [&[SecretPattern]; 10] = [
    ai_and_analytics::PATTERNS,
    auth_and_cloud::PATTERNS,
    platforms::PATTERNS,
    keys_and_databases::PATTERNS,
    dev_tooling::PATTERNS,
    observability_and_payments::PATTERNS,
    workspace_and_messaging::PATTERNS,
    git_hosting::PATTERNS,
    labelled_values::PATTERNS,
    written_values::PATTERNS,
];

/// The number of patterns in `slices`.
const fn total(slices: &[&[SecretPattern]]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < slices.len() {
        count += slices[index].len();
        index += 1;
    }
    count
}

/// `slices` joined in order into one table of exactly `N` patterns.
const fn join<const N: usize>(slices: &[&[SecretPattern]]) -> [SecretPattern; N] {
    let mut joined = [SecretPattern {
        name: "",
        regex: "",
    }; N];
    let mut filled = 0;
    let mut slice = 0;
    while slice < slices.len() {
        let mut index = 0;
        while index < slices[slice].len() {
            joined[filled] = slices[slice][index];
            filled += 1;
            index += 1;
        }
        slice += 1;
    }
    assert!(filled == N, "pattern count mismatch");
    joined
}
