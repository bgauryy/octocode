//! Credentials named by their label: a key that says what it holds
//! (`password`, `client_secret`, `api_key`, `access_token`) assigned a value, in
//! source (`=`, `:=`, `=>`), JSON, YAML, `.ini` or `.properties`.
//!
//! A contiguous slice of [`super::PATTERNS`]: its order is part of the
//! evaluation order. A label never follows a `:` (`arn:aws:…:secret:name`
//! names a resource, no assignment). Only the value is the match's `secret`; the label, its
//! quotes and the operator read as written. A label ends its key
//! (`max_tokens` is no `token`), and the value is a literal one reads as
//! text: a quoted run with no blank (a value everywhere), a URL query value
//! (`?access_token=…`, `&password=…`: a literal in code too), or a bare run of four
//! bytes at least (a value only in a config file: in code a bare word after a
//! label is an identifier, `ValueForm`). A bare value never starts with
//! `:` or `!` (a path `token::Brace`, a minified `!0`), `*` or `&` (a YAML
//! alias or anchor). A call, a subscript, a template or a placeholder
//! (`${X}`, `$X`, `{{x}}`, `<x>`, `%s`, `changeme`, a boolean or `null`,
//! `void`, a short number, a path, a publishable key a vendor documents as
//! public: Mapbox's `pk.eyJ…`, Stripe's `pk_live_…`) stands for a secret and
//! holds none, so its `template` branch hides nothing. A labelled rule hides
//! only a credential value: a version or a dependency specifier (`1.2.1`,
//! `^9.0.2`, `workspace:*`, `git+https://…` without credentials;
//! `version_or_specifier!`) is none, since a manifest assigns it to a
//! package whose name ends in a label (`pbkdf2-password`, `jsonwebtoken`),
//! so it takes the `template` branch too, as does a Maven coordinate whose
//! group ends in a label (`"io.jsonwebtoken:jjwt-api"`). An interpolation with
//! a default (`${MYSQL_PASS:petclinic}`) names where the secret comes from
//! and writes one: the default is the value when it is a literal of four
//! bytes at least, the variable and the braces read as written.
//!
//! Each class spells its ASCII members (` \t-\r` is every blank): the rules are the
//! largest of the list, and as a Unicode class each blank they hold would cost them
//! the lazy DFA on a text with one accented letter. No value or key is lost by it:
//! a class that excludes blanks takes every character outside ASCII.

use super::SecretPattern;

/// A whole value between two `$quote`s that only stands for a secret: an
/// [`interpolation!`], a template (`{{x}}`), a placeholder (`<x>`), a
/// [`placeholder_word!`], a [`path!`], the name of a kind of resource
/// (`projects/*/secrets/*`), or an expression joined to the string around the two
/// quotes (`'{"password":"'+pw+'"}'`). A value that holds a blank is never
/// taken as a secret, so none is spelled here: its text is read for the keys it
/// may hold (`{{ lookup('x', password='…') }}`).
macro_rules! quoted_placeholder {
    ($quote:literal) => {
        concat!(
            interpolation!($quote),
            r"|\{\{[^{} \t-\r",
            $quote,
            r"]+\}\}|<[^<> \t-\r",
            $quote,
            "]+>|",
            placeholder_word!(),
            "|",
            path!($quote),
            r"|[A-Za-z0-9_-]+(?:/(?:\*|[A-Za-z0-9_-]+))*/\*(?:/(?:\*|[A-Za-z0-9_-]+))*",
            r"|\\*[\x22'`][+.][^ \t-\r\\\x22'`]+[+.]\\*[\x22'`]"
        )
    };
}

/// A version: a dotted number (`1.2`, `1.2.3`, `v1.2.0`, `1.x`, `1.2.*`,
/// Gradle's `1.2.+`), or one number after a comparison operator (`^1`, `<2`,
/// RubyGems' `~> 3.1`, PEP 440's `~=1.4`, `==1.7.3`, `!=1.5`); then a
/// pre-release, build or qualifier tail: semver's `-beta.1` and `+build.5`
/// (Maven's `-SNAPSHOT`, a Go pseudo-version's `-20240101123456-abcdef123456`,
/// `+incompatible`), or a PEP 440 or Maven word (`rc1`, `.post1`, `.dev2`,
/// `.RELEASE`, `.M1`) and its further parts. A version's numbers have nine
/// digits at most (a date, `20240101`, has eight), so a run of digits a token
/// is made of (`123456.1234560123456789`) is no version; a tail never follows
/// a bare number or starts with another word, so `1.2.3x9Secret` is none.
macro_rules! version {
    () => {
        concat!(
            r"(?:(?:\^|~>?|[<>]=?|={1,3}|!=|~=)[ \t]*v?[0-9]{1,9}(?:\.(?:[0-9]{1,9}|[x*+]))*",
            r"|v?[0-9]{1,9}(?:\.(?:[0-9]{1,9}|[x*+]))+)",
            r"(?:(?:[-+][0-9a-z]+|\.?(?:alpha|beta|preview|pre|post|rev|rc|dev|final|release|snapshot|ga|cr|sp|[abcmr])[0-9]*)(?:[-+.][0-9a-z]+)*)?"
        )
    };
}

/// A version, a version range or a dependency specifier: what a manifest
/// assigns to a package name, never a credential, so a label that ends the
/// name (`pbkdf2-password`, `jsonwebtoken`, `@octokit/auth-token`) assigns no
/// secret. A [`version!`] or a range of them joined by blanks, `,`, `||` or
/// ` - ` (npm, Cargo, Composer, PEP 440, RubyGems); a Maven range
/// (`[1.0,2.0)`); any version (`*`, `x`); a dist-tag npm documents (`latest`,
/// `next`, `stable`, `beta`, `dev`, `canary`) or Gradle's `latest.release`;
/// a protocol of npm, Yarn, pnpm or JSR (`workspace:*`, `npm:pkg@1`,
/// `file:../x`, `link:`, `portal:`, `patch:`, `catalog:`, `jsr:`,
/// `github:user/repo`); a git dependency's URL (`git+https://…`, `git://…`)
/// or an archive's (`https://…/pkg-1.2.1.tgz`), whose host carries no
/// userinfo but `git@`; a Maven or Gradle coordinate with its version
/// (`org.x:spring-password:1.2.3`). A URL with credentials is none of
/// these: it stays a value, and its own rule hides its password.
macro_rules! version_or_specifier {
    () => {
        concat!(
            version!(),
            r"(?:(?:[ \t]*(?:,|\|\|)[ \t]*|[ \t]+(?:-[ \t]+)?)",
            version!(),
            r")*",
            r"|[\[(][ \t]*(?:v?[0-9]+(?:[.-][0-9a-z]+)*)?[ \t]*,[ \t]*(?:v?[0-9]+(?:[.-][0-9a-z]+)*)?[ \t]*[\])]",
            r"|\[v?[0-9]+(?:[.-][0-9a-z]+)*\]",
            r"|[x*]",
            r"|latest(?:\.(?:release|integration))?|next|stable|beta|dev|canary",
            r###"|(?:workspace|catalog|npm|jsr|file|link|portal|patch|github|gitlab|bitbucket|gist):[^ \t-\r"'`,;&|(){}<>\[\]]*"###,
            r###"|git(?:\+(?:https?|ssh|file))?://(?:git@)?[^ \t-\r"'`@/?#,;&|(){}<>\[\]]+(?:[/#][^ \t-\r"'`?,;&|(){}<>\[\]]*)?"###,
            r###"|https?://[^ \t-\r"'`@/?#,;&|(){}<>\[\]]+/[^ \t-\r"'`?#,;&|(){}<>\[\]]*\.(?:tgz|tar\.gz|tar\.bz2|tar\.xz|zip|whl|gem|crate|jar)(?:#[^ \t-\r"'`,;&|(){}<>\[\]]*)?"###,
            r"|[a-z0-9_.-]+:[a-z0-9_.-]+:(?:",
            version!(),
            r"|[\[(][^ \t-\r\x22'`]*[\])]|latest\.[a-z]+)(?::[a-z0-9_.-]+)?(?:@[a-z0-9]+)?"
        )
    };
}

/// A Maven or Gradle coordinate whose group ends in the label: a dotted
/// group, `:` and an artifact, quoted whole with any further parts
/// (`"io.jsonwebtoken:jjwt-api"`, `"io.jsonwebtoken:jjwt-api:0.12.5"`), or
/// bare with its version (`packages=io.jsonwebtoken:jjwt-api:0.12.5`). Its
/// `:` joins the names of a dependency, no assignment, so a match through it
/// hides nothing. It starts at the quote or the group, before the
/// label-assignment branch could start inside the group, and the scan goes on
/// after the artifact. A key without a version (`db.password:hunter2` in a
/// `.properties` file) is no coordinate.
macro_rules! coordinate_group {
    ($label:expr) => {
        concat!(
            r###"(?:["'](?:[a-z0-9_-]+\.)+[a-z0-9_-]*"###,
            $label,
            r###":[a-z0-9_.-]+(?P<template_coordinate>)(?::[^ \t-\r"'`]*)?\\*["']"###,
            r###"|(?:[a-z0-9_-]+\.)+[a-z0-9_-]*"###,
            $label,
            r###":[a-z0-9_.-]+(?P<template_coordinate_bare>):[0-9][a-z0-9_.+-]*(?::[a-z0-9_.-]+)?"###,
            value_end!(),
            ")"
        )
    };
}

/// [`version_or_specifier!`] as the alternative a value branch takes it in.
#[cfg(test)]
pub(super) const VERSION_OR_SPECIFIER: &str = version_or_specifier!();

/// What ends a value that stands in no quotes of its own: a mark, the quote or
/// the line break of the string that holds it, written as its escape (`\"`,
/// `\n`), or the text's end.
macro_rules! value_end {
    () => {
        r###"(?:[ \t-\r,;)}\]&"']|\\+["'nrt]|\z)"###
    };
}

/// What stands before a key: a line's start (in a string, the escape of the
/// line break), `$mark`, or the shell's `&&`, which starts a command (a URL's
/// query key follows a single `&`).
macro_rules! before_key {
    ($mark:literal) => {
        concat!("(?:(?m:^)|", $mark, r"|\\[nrt]|&&)")
    };
}

/// Any blanks of one line, a tab also as a string's escape.
macro_rules! blanks {
    () => {
        r"(?:[ \t]|\\+t)*"
    };
}

/// The line break a quoted value may stand after, with the blanks around it.
macro_rules! next_line {
    () => {
        concat!(r"(?:\r?\n|(?:\\+r)?\\+n)", blanks!())
    };
}

/// The quote that closes a key, if any. A text held in a string of another
/// language writes each of its quotes as an escape (`"PASSWORD=\"…\""`), once
/// more escaped for each string around that one. Here and in every other rule of
/// this file such a text is read as the plain one is.
macro_rules! key_quote {
    () => {
        r###"(?:\\*["'`])?"###
    };
}

/// A character of a quoted run with no blank, `$plain` aside, that the string
/// writes as an escape: an escaped backslash (`$unit`, a run of as many as one
/// takes at this depth), an escaped character (after a shorter run, `$odd`), or
/// the quote itself (`$inner`). An escaped line break or tab is a blank.
macro_rules! escaped_byte {
    ($quote:literal, $unit:literal, $odd:literal, $inner:literal) => {
        concat!(
            $unit,
            "|",
            $odd,
            r"[^ \t-\r\\nrt",
            $quote,
            "]|",
            $inner,
            $quote
        )
    };
}

/// A quoted literal that is a secret: a run with no blank, closed as it was
/// opened (`"`, `\"` one string deep, `\\"` or `\\\"` two deep) or, where `$line`
/// says so, by its line's end. What the string escapes is part of the value ([`escaped_byte!`]):
/// `ab\\cd`, `pa\"ss`, a shell's `pa\$\$`, JSON's `\/`.
macro_rules! quoted_secret {
    ($quote:literal, $name:expr) => {
        concat!(
            quoted_secret!(@one "", $quote, "|(?m:$)", $name, r"\\\\", r"\\", r"\\"),
            "|",
            quoted_secret!(@one r"\\", $quote, r"|(?m:$)|\\[nr]", concat!($name, "_once"), r"\\{4}", r"\\{1,3}", r"\\{3}"),
            "|",
            quoted_secret!(@one r"\\{2,3}", $quote, r"|(?m:$)|\\{1,2}[nr]", concat!($name, "_twice"), r"\\{8}", r"\\{1,7}", r"\\{6,7}")
        )
    };
    (@one $escape:literal, $quote:literal, $line:literal, $name:expr, $unit:literal, $odd:literal, $inner:literal) => {
        concat!(
            $escape,
            $quote,
            "(?P<",
            $name,
            ">(?:[^A-Za-z0-9",
            $quote,
            r" \t-\r\\]|",
            escaped_byte!($quote, $unit, $odd, $inner),
            ")*[A-Za-z0-9](?:[^",
            $quote,
            r" \t-\r\\]|",
            escaped_byte!($quote, $unit, $odd, $inner),
            "){3,})(?:",
            $escape,
            $quote,
            $line,
            ")"
        )
    };
}

/// A quoted literal that holds its own quote, escaped: always a value, so it is
/// read before a template, which would end at that quote, and it ends where
/// [`quoted_secret!`] does. `$exact` escapes the quote at this depth. A string
/// around this one in quotes of the other kind doubles the backslash alone
/// (`'{"password": "ab\\"cd9"}'`), which spells the quote as the end of a value that
/// ends in a backslash is spelled (`$doubled`): it is inside only where a word
/// follows it at once, as no code does a literal's end (C++'s `"C:\\"s + x` has a
/// suffix of two letters at most), and the run goes on to a quote that ends a value,
/// a mark or one of that string's `$holders` behind it.
macro_rules! quote_holding_secret {
    ($escape:literal, $quote:literal, $name:expr, $unit:literal, $odd:literal, $exact:literal, $doubled:literal, $holders:literal) => {
        concat!(
            $escape,
            $quote,
            "(?P<",
            $name,
            "_doubled>",
            quote_holding_secret!(@run $quote, $unit, $odd, concat!("|", $exact, $quote)),
            "(?:",
            $doubled,
            $quote,
            "[A-Za-z0-9]{3}",
            quote_holding_secret!(@run $quote, $unit, $odd, concat!("|", $exact, $quote)),
            ")+)",
            $escape,
            $quote,
            r"(?:[ \t-\r,;)}\]]|\\*",
            $holders,
            r"|\\+[nrt]|\z)|",
            quote_holding_secret!(@exact $escape, $quote, "|(?m:$)", $name, $unit, $odd, $exact)
        )
    };
    (@exact $escape:literal, $quote:literal, $line:literal, $name:expr, $unit:literal, $odd:literal, $exact:literal) => {
        concat!(
            $escape,
            $quote,
            "(?P<",
            $name,
            ">(?:",
            quote_holding_secret!(@run $quote, $unit, $odd, ""),
            $exact,
            $quote,
            ")+",
            quote_holding_secret!(@run $quote, $unit, $odd, ""),
            ")(?:",
            $escape,
            $quote,
            $line,
            ")"
        )
    };
    (@run $quote:literal, $unit:literal, $odd:literal, $more:expr) => {
        concat!("(?:[^", $quote, r" \t-\r\\]|", $unit, "|", $odd, r"[^ \t-\r\\nrt", $quote, "]", $more, ")*")
    };
}

/// A character of a value with no quotes: none that ends one, opens a call or a
/// group, or is a pipe. `$more` is what else ends it.
macro_rules! bare_byte {
    ($more:literal) => {
        concat!(r###"(?:[^ \t-\r"'`\\(){}<>\[\],;&|"###, $more, r"]|\\+\$)")
    };
}

/// A value of four bytes at least with no quotes. One `|` between two
/// characters is part of it (`1|Abc…`, a Laravel token); `||` is the shell's
/// operator and ends it.
macro_rules! bare_run {
    ($more:literal) => {
        concat!(
            r###"(?:[^ \t-\r"'`\\(){}<>\[\],;&|=:!*"###,
            $more,
            r"]|\\+\$)(?:(?:\|?",
            bare_byte!($more),
            r"){3,}|\|",
            bare_byte!($more),
            r"\|?",
            bare_byte!($more),
            "|",
            bare_byte!($more),
            r"\|",
            bare_byte!($more),
            ")"
        )
    };
}

/// An interpolation written with no quotes around it, that writes no literal
/// default (`literal_default!`).
macro_rules! bare_interpolation {
    () => {
        r###"\\*\$\{[^{} \t-\r:"'`\\]*(?::[-=]?[^{} \t-\r"'`\\]{0,3})?\}"###
    };
}

/// An interpolation that writes its default, a literal of four bytes at least:
/// what opens it, the interpolations it is nested in included, the default as
/// the group `$group`, and what closes them. It holds none of `$quotes`.
macro_rules! literal_default {
    ($group:expr, $quotes:literal) => {
        concat!(
            r"(?:\\*\$\{",
            default_name!($quotes),
            ")+(?P<",
            $group,
            r">[^{} \t-\r\\",
            $quotes,
            r"]{4,})\}+"
        )
    };
}

/// The operator after a label: an assignment, also one behind the type of the
/// declaration it belongs to (`const KEY: &str = "…"`, `password: string = "…"`,
/// `var password string = "…"`, `char password[] = "…"`). A type word is the
/// declaration's, never the value, so it comes first.
macro_rules! assignment {
    () => {
        concat!(
            r"(?:(?:\[[A-Za-z0-9_]*\]|(?:[?!]?",
            blanks!(),
            r":|[ \t]|\\+t)",
            blanks!(),
            r"(?:&(?:\\*'[a-z_][A-Za-z0-9_]*[ \t]+)?)?",
            r###"(?:(?:std::)?string|str|charsequence|secretstr|bytes|any|final|(?:optional|final|classvar)\[[^\[\]="'\r\n]*\])[?!]?"###,
            "(?:",
            blanks!(),
            r"\|",
            blanks!(),
            r"[a-z_][A-Za-z0-9_]*)*)",
            blanks!(),
            "=|",
            blanks!(),
            "(?::=|=>|:|=))",
            blanks!()
        )
    };
}

/// A name in capitals that ends in a credential's words (`DB_PASSWORD`,
/// `YOUR_TOKEN`): it names a variable and holds no secret.
macro_rules! variable_name {
    () => {
        r"(?-i:[A-Z][A-Z0-9_]*_(?:PASSWORD|PASSWD|PWD|SECRET(?:_KEY)?|PRIVATE_KEY|API_?KEY|ACCESS_KEY|TOKEN))"
    };
}

/// A value between two `$quote`s, its groups named after `$name`: one that holds
/// its own quote, what only stands for a secret (hides nothing), an
/// interpolation's literal default, or a secret. `$prefix` is what a language
/// writes before the opening quote (`b"…"`, `r#"…"#`, `@"…"`, a shell's `$'…'`, the
/// first two of three quotes).
macro_rules! quoted_value {
    ($quote:literal, $name:literal, $prefix:expr, $holders:literal) => {
        concat!(
            "(?:",
            $prefix,
            ")?(?:",
            quote_holding_secret!(
                "",
                $quote,
                concat!("secret_", $name, "_held"),
                r"\\\\",
                r"\\",
                r"\\",
                r"(?:\\\\)+",
                $holders
            ),
            "|",
            quote_holding_secret!(
                r"\\",
                $quote,
                concat!("secret_", $name, "_once_held"),
                r"\\{4}",
                r"\\{1,3}",
                r"\\{3}",
                r"(?:\\{4})+\\",
                $holders
            ),
            r"|\\*",
            $quote,
            "(?P<template_",
            $name,
            ">",
            quoted_placeholder!($quote),
            "|",
            version_or_specifier!(),
            "|",
            variable_name!(),
            r")(?:\\*",
            $quote,
            r"|(?m:$)|\\+[nr])|\\*",
            $quote,
            literal_default!(concat!("secret_default_", $name), $quote),
            r"(?:\\*",
            $quote,
            r"|(?m:$)|\\+[nr])|",
            quoted_secret!($quote, concat!("secret_", $name)),
            ")"
        )
    };
}

/// A value between two backticks, as JavaScript and Go write a literal and a dotenv
/// file a value: what only stands for a secret, or a secret. It may span lines, so
/// its line's end never closes it, and no manifest writes a version in one.
macro_rules! backtick_value {
    () => {
        concat!(
            r"(?:\\*`(?P<template_bt>",
            quoted_placeholder!("`"),
            "|",
            variable_name!(),
            r")\\*`|",
            quoted_secret!(@one "", "`", "", "secret_bt", r"\\\\", r"\\", r"\\"),
            ")"
        )
    };
}

/// What a language writes before a literal's opening quote.
macro_rules! literal_prefix {
    () => {
        "(?:[bclru][br8]?)?#{1,2}|[bclru][br8]?|@"
    };
}

/// The operator and the value after a label that has been read: a template
/// (hides nothing), an interpolation's literal default, a quoted run, or a
/// bare word. A quoted value may stand on the next line. A value is a template, or
/// a default, only when it is wholly one: what stands beside an interpolation
/// belongs to the value, which is hidden whole.
macro_rules! assigned_value {
    () => {
        concat!(
            assignment!(),
            "(?:(?P<next_line>",
            next_line!(),
            ")?(?:",
            quoted_value!(
                r###"""###,
                "dq",
                concat!(literal_prefix!(), r###"|(?:\\*"){2}"###),
                "['`]"
            ),
            "|",
            quoted_value!(
                "'",
                "sq",
                concat!(literal_prefix!(), r"|\\*\$|(?:\\*'){2}"),
                r###"["`]"###
            ),
            "|",
            backtick_value!(),
            ")|(?P<template_bare>",
            placeholder_word!(),
            "|",
            version_or_specifier!(),
            "|",
            variable_name!(),
            r")(?:\|\||",
            value_end!(),
            // An interpolation and a path close themselves, so a `|` ends them too.
            ")|(?P<template_source>(?:",
            interpolation!(r###""'"###),
            r###")+(?:/[^ \t-\r"'`|,;&)}\]]*)?|"###,
            path!(r###""'|,;&)}\]"###),
            r")(?:\||",
            value_end!(),
            ")|",
            literal_default!("secret_default_bare", r###""'`"###),
            r"(?:\||",
            value_end!(),
            // A bare value that writes a default: hidden in code too.
            ")|(?P<secret_default_beside>(?:",
            bare_byte!(""),
            "|",
            bare_interpolation!(),
            r")*(?:\\*\$\{",
            default_name!(r###""'`\\"###),
            r###"[^{} \t-\r"'`\\]{4,}\}(?:"###,
            bare_byte!(""),
            "|",
            bare_interpolation!(),
            r")*)+)(?:\||",
            value_end!(),
            // A default in a quoted run that holds a blank, or before a mark that
            // ends no value.
            r###")|(?:\\*["'`])?"###,
            literal_default!("secret_default_open", r###""'`"###),
            "|(?P<secret_bare>(?:",
            bare_byte!(""),
            "*",
            bare_interpolation!(),
            ")*",
            bare_run!(""),
            "(?:",
            bare_interpolation!(),
            r"(?:\|?",
            bare_byte!(""),
            r")*)*)(?:\||",
            value_end!(),
            "))"
        )
    };
}

/// What follows a label that is a key of JSON held in a string that doubles its
/// quotes (a CSV field, a C# verbatim string: `{""password"": ""…""}`): the
/// key's closing quote, the `:` and the value, judged as [`assigned_value!`]
/// judges a quoted one. Only a quoted key is read this way: `x = ""` assigns an
/// empty string.
macro_rules! doubled_quotes_value {
    () => {
        concat!(
            r###"""[ \t]*:[ \t]*""(?:(?P<template_doubled>"###,
            version_or_specifier!(),
            "|",
            quoted_placeholder!(r###"""###),
            r###")""|"###,
            literal_default!("secret_doubled_default", r###"""###),
            r###"""|(?P<secret_doubled>(?:[^A-Za-z0-9" \t-\r\\]|"###,
            escaped_byte!(r###"""###, r"\\\\", r"\\", r###"\\""###),
            r###")*[A-Za-z0-9](?:[^" \t-\r\\]|"###,
            escaped_byte!(r###"""###, r"\\\\", r"\\", r###"\\""###),
            r###"){3,})"")"###
        )
    };
}

/// A URL query value after a label's `=`: a placeholder word, a path or a
/// version (hides nothing; a bracketed placeholder is no literal, so the key's
/// `unlisted_query_key!` branch takes it) and a literal of four bytes at
/// least that ends at the next `&`, `#`, blank or quote. A URL's literal is a
/// value in code too, never an identifier.
macro_rules! query_value {
    () => {
        concat!(
            r###"=(?:(?P<template_query>"###,
            placeholder_word!(),
            "|",
            path!(r###""',;&)}\]"###),
            "|",
            version_or_specifier!(),
            r###")(?:[ \t-\r,;)}\]&#"'`]|\|\||\\+["'nrt]|\z)|(?P<secret_query>"###,
            bare_run!("#"),
            "))"
        )
    };
}

/// What stands before a key in a URL's query: `?` or `&`, also after an empty
/// parameter (`?a=1&&b=2`).
macro_rules! query_mark {
    () => {
        r"(?:\?|&&?)"
    };
}

/// A secret's key after [`query_mark!`] in a URL's query: the label, bare or
/// behind any prefix (`db_password`, `oauth_client_secret`), as an assignment
/// reads it. A token's key is a credential token's name (`named_token!`): one
/// that merely ends in `token` (`page_token`, `next_token`, `sync_token`) names
/// no credential.
macro_rules! query_key {
    ($label:expr) => {
        concat!(query_mark!(), "[A-Za-z0-9_.-]*", $label)
    };
}

/// An unlisted query key that ends in the label (`page_token=`): a match
/// through it hides nothing, and it takes the key off the label-assignment
/// branch (which reads `token=` after any word character).
macro_rules! unlisted_query_key {
    ($label:expr) => {
        concat!(
            r###"[?&][A-Za-z0-9_.-]*"###,
            $label,
            r###"=(?P<template_unlisted_key>)"###
        )
    };
}

/// A name that ends in the label and is a ternary branch (`c ? 'password' :
/// 'text'`, `c ? cfg.API_KEY : "none"`), not a key: a match through it hides
/// nothing. A name with no quotes is one when a blank, or no blank at all, stands
/// on both sides of it: `prod? password: "…"` is a key after a question. The match
/// starts at the `?`, before the label-assignment branch could start in the name,
/// so the branch's value is never read as an assigned one.
macro_rules! ternary_branch {
    ($label:expr) => {
        concat!(
            r###"\?(?:[ \t]*(?:\\*["'`]|"")[A-Za-z0-9_.-]*"###,
            $label,
            r###"(?:\\*["'`]|"")"###,
            blanks!(),
            r"|[ \t]+[A-Za-z0-9_.$]*",
            $label,
            r"[ \t]+|[A-Za-z0-9_.$]*",
            $label,
            "):(?P<template_ternary>)"
        )
    };
}

/// What follows a token key granted a permission level (`read`, `write`,
/// `none`): a GitHub workflow's `id-token: write` lets the job request an OIDC
/// token and holds none. A level is a whole value, quoted or bare, in a block or
/// a flow mapping; a match through it hides nothing. It comes before the value
/// an assignment gives the key, so the level is never read as one; a value that
/// only starts with a level's word (`writeAbc123`) is no level.
macro_rules! permission_grant {
    () => {
        concat!(
            r###"(?:\\*["'`]|"")?"###,
            blanks!(),
            ":",
            blanks!(),
            r###"(?:(?:\\*["']|"")(?P<template_permission>read|write|none)\\*["']|(?P<template_permission_bare>read|write|none)"###,
            value_end!(),
            ")"
        )
    };
}

/// A token key behind a prefix, assigned the name of a credential: a constant
/// that spells an operation, a grant, a header or a variable
/// (`opGetSessionToken = "GetSessionToken"`, `GRANT_TYPE_REFRESH_TOKEN =
/// "refresh_token"`, `headerAmzSessionToken = "x-amz-s3session-token"`). A name ends in the words of
/// a token key, in the one style it is written in, and holds nothing else, or is
/// the id of a Smithy shape (`smithy.api#httpApiKeyAuth`). A match through it
/// hides nothing, and it comes before the label-assignment branch, which starts
/// where it does.
macro_rules! credential_name {
    () => {
        concat!(
            r"(?:&&[A-Za-z0-9_.-]*|[A-Za-z0-9_.-])",
            token_key!(),
            key_quote!(),
            assignment!(),
            "(?:(?:",
            next_line!(),
            r###")?\\*["'`](?P<template_name>"###,
            credential_name!(@name),
            r###")\\*["'`]|(?P<template_name_bare>"###,
            credential_name!(@name),
            r")(?:\|\||",
            value_end!(),
            "))"
        )
    };
    (@name) => {
        concat!(
            token_key!(),
            r"|x-[a-z0-9-]+-(?:token|api-?key)",
            r"|(?-i:[a-z]+(?:\.[a-z0-9]+)+#[A-Za-z]+",
            r"|[A-Za-z0-9]*(?:(?:Access|Auth|Refresh|I[dD]|Session|Bearer|A(?:pi|PI)|Client|Security)Token|A(?:pi|PI)Key))"
        )
    };
}

/// Credential token names but an identity token's (`token_key!`).
macro_rules! named_token {
    () => {
        r"(?:(?:access|auth|refresh|session|bearer|api|client|oauth|amz[_-]security)[_.-]?token|api[_-]?key)"
    };
}

/// Credential token names. A bare `token` or an arbitrary suffix can name
/// syntax, paging or synchronization data, so only these authentication
/// names and API keys imply a secret assignment. Provider-shaped values are
/// detected independently wherever they occur.
macro_rules! token_key {
    () => {
        concat!(r"(?:x[_-])?(?:id[_.-]?token|", named_token!(), ")")
    };
}

/// A token key an assignment follows, and what stands before it: any prefix
/// (`SERVICE_API_KEY`, `stripe_api_key`, `serviceApiKey`). `id` ends ordinary
/// words (`valid_token`, `gridToken`), so it must start a word of the name: after
/// no letter, or where a capital starts it (`userIdToken`, `userIDToken`).
macro_rules! assigned_token_key {
    () => {
        concat!(
            "(?:",
            before_key!(r"[^:?&]|&&[A-Za-z0-9_.-]*"),
            named_token!(),
            "|(?:",
            before_key!(r"[^a-z:?&]|&&(?:[A-Za-z0-9_.-]*[0-9_.-])?"),
            r"(?:x[_-])?id|(?:&&[A-Za-z0-9_.-]*)?(?-i:[a-z0-9]I[dD]|[A-Z]Id))[_.-]?token)"
        )
    };
}

/// A password's key an assignment follows, and what stands before it. `pwd`
/// alone is the working directory of a shell: a key only when it is quoted
/// (`$quoted`) or ends a longer name (`DB_PWD`, `dbPwd`).
macro_rules! password_key {
    ($quoted:literal) => {
        concat!(
            "(?:",
            before_key!(r"[^:?&]|&&[A-Za-z0-9_.-]*"),
            "(?:pass(?:word|wd)|",
            $quoted,
            r")|(?:&&[A-Za-z0-9_.-]*)?(?:[_.-]pwd|(?-i:[a-z0-9]Pwd)))"
        )
    };
}

/// Names of a secret or of a private key.
macro_rules! secret_key {
    () => {
        r"(?:(?:client[_-]?)?secret(?:[_-]?(?:access[_-]?)?key)?|private[_-]?key)"
    };
}

/// An interpolation whose variable names a credential (`$label`; `$capitals`
/// as a shell spells it) and writes its default (`${DB_PASSWORD:-…}`): the
/// default is the value, whatever the interpolation is assigned to. A small
/// letter's name needs the shell's `:-` or `:=`, since it may hold a `-` itself
/// (`${db-password-file}`) or name a source (`${secret:path}`).
macro_rules! named_default {
    ($label:expr, $capitals:literal) => {
        concat!(
            r"\\*\$\{(?:[A-Za-z0-9_.-]*",
            $label,
            r":[-=]|(?-i:[A-Z0-9_]*",
            $capitals,
            r###")[:=\-])(?:\\*["'])?(?:(?P<template_named_default>"###,
            placeholder_word!(),
            "|",
            path!(r###"{}"'"###),
            r###")|(?P<secret_named_default>[^{}<>$ \t-\r"'`\\]{4,}))(?:\\*["'])?\}"###
        )
    };
}

// In each rule a query's branch comes before the assignment's: only they start
// at the same mark (`&&`), and a value with no quotes there is a query's.
pub(super) const PATTERNS: &[SecretPattern] = &[
    SecretPattern {
        name: "passwordAssignment",
        regex: concat!(
            "(?i)(?:",
            named_default!(r"(?:pass(?:word|wd)|[_.-]pwd)", "(?:PASS(?:WORD|WD)|_PWD)"),
            "|",
            query_key!(r"pass(?:word|wd)"),
            query_value!(),
            "|",
            password_key!(r###"["']pwd\\*["']"###),
            key_quote!(),
            assigned_value!(),
            "|",
            password_key!(r###"["']pwd"###),
            doubled_quotes_value!(),
            "|",
            unlisted_query_key!(r"pass(?:word|wd)"),
            "|",
            ternary_branch!(r"pass(?:word|wd)"),
            "|",
            coordinate_group!(r"pass(?:word|wd)"),
            ")"
        ),
    },
    SecretPattern {
        name: "secretAssignment",
        regex: concat!(
            "(?i)(?:",
            named_default!(
                secret_key!(),
                "(?:SECRET(?:_?(?:ACCESS_?)?KEY)?|PRIVATE_?KEY)"
            ),
            "|",
            query_key!(secret_key!()),
            query_value!(),
            "|",
            before_key!(r"[^:?&]|&&[A-Za-z0-9_.-]*"),
            secret_key!(),
            "(?:",
            key_quote!(),
            assigned_value!(),
            "|",
            doubled_quotes_value!(),
            ")",
            "|",
            unlisted_query_key!(secret_key!()),
            "|",
            ternary_branch!(secret_key!()),
            "|",
            coordinate_group!(secret_key!()),
            ")"
        ),
    },
    SecretPattern {
        name: "tokenAssignment",
        regex: concat!(
            "(?i)(?:",
            named_default!(
                named_token!(),
                "(?:(?:ACCESS|AUTH|REFRESH|SESSION|BEARER|API|CLIENT|OAUTH)_?TOKEN|API_?KEY)"
            ),
            "|",
            credential_name!(),
            "|",
            "(?:",
            query_mark!(),
            token_key!(),
            "|",
            query_key!(named_token!()),
            ")",
            query_value!(),
            "|",
            assigned_token_key!(),
            "(?:",
            permission_grant!(),
            "|",
            key_quote!(),
            assigned_value!(),
            "|",
            doubled_quotes_value!(),
            ")",
            "|",
            unlisted_query_key!(r"(?:token|api[_-]?key)"),
            "|",
            ternary_branch!(token_key!()),
            "|",
            coordinate_group!(token_key!()),
            ")"
        ),
    },
];
