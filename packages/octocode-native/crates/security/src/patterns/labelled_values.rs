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

use super::SecretPattern;

/// A value that only stands for a secret, but for an interpolation (`${…}`).
macro_rules! placeholder_word {
    () => {
        r###"(?-i:\$[A-Z_][A-Z0-9_]*)|\{\{[^{}\r\n]+\}\}|<[^<>\r\n]+>|%s|%\(\w+\)s|\[REDACTED[^\]\r\n]*\]|(?:pass(?:word|wd)|pwd|secret|token|api_?key|client_?secret|private_?key|secret_?key)|changeme|true|false|null|none|nil|void|yes|no|on|off|[0-9]{1,4}|pk\.eyJ[\w.-]+|pk_(?:live|test)_\w+|[/~.][^\s"'`]*"###
    };
}

/// A value that only stands for a secret: an interpolation (`${X}`, or
/// `${X:default}` whose default is itself a placeholder or under four bytes;
/// a lookup `${env:HOME}`, `${vault:path}` names a source and holds no
/// default), or a [`placeholder_word!`].
macro_rules! stands_for_secret {
    () => {
        concat!(
            r###"\$\{(?:env|sys|ctx|java|jndi|date|file|docker|main|web|base64|lower|upper|bundle|properties|ref|op|vault|secret|secrets|ssm|aws|gcp|azure|k8s|kube|sm):[^{}\s]*\}|\$\{[^{}\s:]+(?::-?(?:"###,
            placeholder_word!(),
            r###"|[^{}\s]{0,3}))?\}|"###,
            placeholder_word!()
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
            r###"|(?:workspace|catalog|npm|jsr|file|link|portal|patch|github|gitlab|bitbucket|gist):[^\s"'`,;&|(){}<>\[\]]*"###,
            r###"|git(?:\+(?:https?|ssh|file))?://(?:git@)?[^\s"'`@/?#,;&|(){}<>\[\]]+(?:[/#][^\s"'`?,;&|(){}<>\[\]]*)?"###,
            r###"|https?://[^\s"'`@/?#,;&|(){}<>\[\]]+/[^\s"'`?#,;&|(){}<>\[\]]*\.(?:tgz|tar\.gz|tar\.bz2|tar\.xz|zip|whl|gem|crate|jar)(?:#[^\s"'`,;&|(){}<>\[\]]*)?"###,
            r"|[a-z0-9_.-]+:[a-z0-9_.-]+:(?:",
            version!(),
            r"|[\[(][^\s\x22'`]*[\])]|latest\.[a-z]+)(?::[a-z0-9_.-]+)?(?:@[a-z0-9]+)?"
        )
    };
}

/// A Maven or Gradle coordinate whose group ends in the label: a dotted
/// group, `:` and an artifact, quoted whole with any further parts
/// (`"io.jsonwebtoken:jjwt-api"`, `"io.jsonwebtoken:jjwt-api:0.12.5"`), or
/// bare with its version (`packages=io.jsonwebtoken:jjwt-api:0.12.5`). Its
/// `:` joins the names of a dependency, no assignment, so a match through it
/// hides nothing. It starts at the quote or the group, before the
/// label-assignment branch could start inside the group. A key without a
/// version (`db.password:hunter2` in a `.properties` file) is no coordinate.
macro_rules! coordinate_group {
    ($label:expr) => {
        concat!(
            r###"(?:["'](?:[a-z0-9_-]+\.)+[a-z0-9_-]*"###,
            $label,
            r###":[a-z0-9_.-]+(?::[^\s"'`]*)?["']"###,
            r###"|(?:[a-z0-9_-]+\.)+[a-z0-9_-]*"###,
            $label,
            r###":[a-z0-9_.-]+:[0-9][a-z0-9_.+-]*(?::[a-z0-9_.-]+)?(?:[\s,;)\]}&"']|\z))(?P<template_coordinate>)"###
        )
    };
}

/// [`version_or_specifier!`] as the alternative a value branch takes it in.
#[cfg(test)]
pub(super) const VERSION_OR_SPECIFIER: &str = version_or_specifier!();

/// The operator and the value after a label that has been read: a template
/// (hides nothing), an interpolation's literal default, a quoted run, or a
/// bare word.
macro_rules! assigned_value {
    () => {
        concat!(
            r###"[ \t]*(?::=|=>|:|=)[ \t]*(?:["']?(?P<template>"###,
            stands_for_secret!(),
            "|",
            version_or_specifier!(),
            r###")["']?(?:[\s,;)}\]&"']|\z)"###,
            r###"|["']?\$\{[^{}\s:]+:-?(?P<secret_default>[^{}\s]{4,})\}"###,
            r###"|"(?P<secret_dq>[^A-Za-z0-9"\s\\]*[A-Za-z0-9][^"\s\\]{3,})(?:"|(?m:$))"###,
            r###"|'(?P<secret_sq>[^A-Za-z0-9'\s\\]*[A-Za-z0-9][^'\s\\]{3,})(?:'|(?m:$))"###,
            r###"|(?P<secret_bare>[^\s"'`\\(){}<>\[\],;&|=:!*][^\s"'`\\(){}<>\[\],;&]{3,})(?:[\s,;)}\]&"']|\z))"###
        )
    };
}

/// A URL query value after a label's `=`: the same template (hides nothing)
/// and a literal of four bytes at least that ends at the next `&`, `#`, blank
/// or quote. A URL's literal is a value in code too, never an identifier.
macro_rules! query_value {
    () => {
        concat!(
            r###"=(?:(?P<template_query>"###,
            stands_for_secret!(),
            "|",
            version_or_specifier!(),
            r###")(?:[\s,;)}\]&#"'`]|\z)"###,
            r###"|(?P<secret_query>[^\s"'`\\(){}<>\[\],;&|=:!*#][^\s"'`\\(){}<>\[\],;&#]{3,}))"###
        )
    };
}

/// A known secret key after `?` or `&` in a URL's query: the bare label, or
/// the label behind one prefix of a closed list, each a documented secret
/// parameter: `access_token` (RFC 6750 section 2.3), `refresh_token`,
/// `id_token` and `client_secret` (RFC 6749, OpenID Connect), `x-amz-security-token`
/// (AWS Signature Version 4), `x-api-key`, `x-auth-token`, `session_token`,
/// `bearer_token`, `private_key`. Any other key that merely ends in the label
/// (`page_token`, `next_token`, `sync_token`) names no credential.
macro_rules! query_key {
    ($label:expr) => {
        concat!(
            r###"[?&](?:x[_-])?(?:(?:access|auth|refresh|id|session|bearer|api|client|private|oauth|amz[_-]security)[_.-]?)?"###,
            $label
        )
    };
}

/// An unlisted query key that ends in the label (`page_token=`): a match
/// through it hides nothing, and it takes the key off the label-assignment
/// branch (which reads `token=` after any word character).
macro_rules! unlisted_query_key {
    ($label:expr) => {
        concat!(
            r###"[?&][\w.-]*"###,
            $label,
            r###"=(?P<template_unlisted_key>)"###
        )
    };
}

/// A quoted label word that is a ternary branch (`c ? 'password' : 'text'`),
/// not a key: a match through it hides nothing. It starts at the `?`, before
/// the label-assignment branch could start at the quote, so the branch's value
/// is never read as an assigned one.
macro_rules! ternary_branch {
    ($label:expr) => {
        concat!(
            r###"\?[ \t]*["'`]"###,
            $label,
            r###"["'`][ \t]*:(?P<template_ternary>)"###
        )
    };
}

/// Credential token names. A bare `token` or an arbitrary suffix can name
/// syntax, paging or synchronization data, so only these authentication
/// names and API keys imply a secret assignment. Provider-shaped values are
/// detected independently wherever they occur.
macro_rules! token_key {
    () => {
        r"(?:x[_-])?(?:(?:access|auth|refresh|id|session|bearer|api|client|oauth|amz[_-]security)[_.-]?token|api[_-]?key)"
    };
}

pub(super) const PATTERNS: &[SecretPattern] = &[
    SecretPattern {
        name: "passwordAssignment",
        // `pwd` is short enough to be an ordinary word: only quoted.
        regex: concat!(
            r###"(?i)(?:(?:(?m:^)|[^:?&])(?:pass(?:word|wd)["'`]?|["']pwd["'])"###,
            assigned_value!(),
            "|",
            query_key!(r"pass(?:word|wd)"),
            query_value!(),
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
            r###"(?i)(?:(?:(?m:^)|[^:?&])(?:(?:client[_-]?)?secret(?:[_-]?key)?|private[_-]?key)["'`]?"###,
            assigned_value!(),
            "|",
            query_key!(r"(?:(?:client[_-]?)?secret(?:[_-]?key)?|private[_-]?key)"),
            query_value!(),
            "|",
            unlisted_query_key!(r"(?:(?:client[_-]?)?secret(?:[_-]?key)?|private[_-]?key)"),
            "|",
            ternary_branch!(r"(?:(?:client[_-]?)?secret(?:[_-]?key)?|private[_-]?key)"),
            "|",
            coordinate_group!(r"(?:(?:client[_-]?)?secret(?:[_-]?key)?|private[_-]?key)"),
            ")"
        ),
    },
    SecretPattern {
        name: "tokenAssignment",
        regex: concat!(
            r###"(?i)(?:(?:(?m:^)|[^\w:?&])"###,
            token_key!(),
            r###"["'`]?"###,
            assigned_value!(),
            "|",
            "[?&]",
            token_key!(),
            query_value!(),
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
