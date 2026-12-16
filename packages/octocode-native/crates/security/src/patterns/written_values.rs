//! Credentials named by their label, as [`super::labelled_values`] reads them,
//! whose value is written in a form of its own: a formatted string
//! (`password = f"…"`, `$"…"`), or a value that spans lines (a triple-quoted or
//! backtick literal, a YAML block scalar).
//!
//! The keys, the operators and what only stands for a secret are
//! `labelled_values`' own; these rules stand apart so its three, the largest of
//! the list, keep fitting the lazy DFA.

use super::SecretPattern;

/// The key of a credential an assignment follows: the keys of
/// `labelled_values`' three rules.
macro_rules! credential_key {
    () => {
        concat!(
            "(?:",
            password_key!(r###"["']pwd\\*["']"###),
            "|",
            before_key!(r"[^:?&]|&&[A-Za-z0-9_.-]*"),
            secret_key!(),
            "|",
            assigned_token_key!(),
            ")",
            key_quote!()
        )
    };
}

/// A ternary's branch that ends in a credential's name ([`ternary_branch!`]).
macro_rules! credential_branch {
    () => {
        ternary_branch!(concat!(
            r"(?:pass(?:word|wd)|",
            secret_key!(),
            "|",
            token_key!(),
            ")"
        ))
    };
}

/// A formatted string between two `$quote`s that interpolates nothing, so the
/// source writes its whole value: a placeholder or a path, or a secret. One that
/// holds an interpolation (`f"{user}::{minute}::count"`, `f"sk-test-{uuid4()}"`)
/// is built when the program runs, as a cache key or a test's value is, and
/// reads as written.
macro_rules! formatted_value {
    ($quote:literal, $name:literal) => {
        concat!(
            "(?:",
            $quote,
            $quote,
            r")?\\*",
            $quote,
            "(?:(?P<template_",
            $name,
            ">",
            placeholder_word!(),
            "|",
            path!($quote),
            r")|(?P<secret_",
            $name,
            r">(?:[^A-Za-z0-9{} \t-\r\\",
            $quote,
            r"]|\\+[^ \t-\r\\nrt])*[A-Za-z0-9](?:[^{} \t-\r\\",
            $quote,
            r"]|\\+[^ \t-\r\\nrt]){3,}))\\*",
            $quote
        )
    };
}

/// A line break, the blanks and the empty lines after it, and the mark a patch
/// writes before a line.
macro_rules! next_lines {
    () => {
        r"[ \t]*(?:\r?\n[+-]?[ \t]*)+"
    };
}

/// The text of a literal over several lines, none of which holds a blank, and
/// its closing `$close`: what only stands for a secret, or a value.
/// `$quote` is the mark neither holds.
macro_rules! spanning_value {
    ($open:literal, $close:literal, $quote:literal, $name:literal) => {
        concat!(
            $open,
            r"(?:\\?",
            next_lines!(),
            ")?(?:(?P<template_",
            $name,
            ">",
            quoted_placeholder!($quote),
            "|",
            variable_name!(),
            ")|(?P<secret_",
            $name,
            ">[^A-Za-z0-9 \\t-\\r",
            $quote,
            "]*[A-Za-z0-9][^ \\t-\\r",
            $quote,
            "]{3,}(?:",
            next_lines!(),
            "[^ \\t-\\r",
            $quote,
            "]+)*))(?:",
            next_lines!(),
            r")?[ \t]*",
            $close
        )
    };
}

/// A line of a YAML block under its key: a run with no blank that is no key of
/// its own (`nested:`).
macro_rules! block_line {
    () => {
        r"[^ \t-\r]{3,}[^ \t-\r:]"
    };
}

pub(super) const PATTERNS: &[SecretPattern] = &[
    SecretPattern {
        name: "formattedCredential",
        regex: concat!(
            "(?i)(?:",
            credential_key!(),
            assignment!(),
            r"(?:[fst]|[fst]r|r[fst]|\$@?|@\$)(?:",
            formatted_value!(r###"""###, "dq"),
            "|",
            formatted_value!("'", "sq"),
            ")|",
            credential_branch!(),
            ")"
        ),
    },
    SecretPattern {
        name: "spanningCredential",
        regex: concat!(
            "(?i)(?:",
            credential_key!(),
            "(?:",
            assignment!(),
            "(?:[bfrstu]{1,2})?(?:",
            spanning_value!(r###"""""###, r###"""""###, r###"""###, "dq"),
            "|",
            spanning_value!("'''", "'''", "'", "sq"),
            "|",
            spanning_value!("`", "`", "`", "bt"),
            ")|",
            blanks!(),
            r":[ \t]*[|>][+-]?[0-9]?[+-]?(?:[ \t]+#[^\r\n]*)?[ \t]*\r?\n(?:[+-]?[ \t]*\r?\n)*[+-]?[ \t]+(?:(?P<template_block>",
            quoted_placeholder!(""),
            ")|(?P<secret_bare_block>",
            block_line!(),
            r"(?:[ \t]*\r?\n[+-]?[ \t]+",
            block_line!(),
            r")*))[ \t]*(?:\r?\n|\z)",
            ")|",
            credential_branch!(),
            ")"
        ),
    },
];
