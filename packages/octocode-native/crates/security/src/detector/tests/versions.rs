//! A version or a dependency specifier is never a credential: a labelled rule
//! (a key ending in `password`, `secret`, `token`, `api_key`, …) hides only a
//! credential value, so a manifest that names a package such as
//! `pbkdf2-password` or `jsonwebtoken` reads as written, in every manifest
//! form, while every credential the rules hid before stays hidden.

use super::sampling::Lcg;
use super::*;
use crate::patterns::VERSION_OR_SPECIFIER;
use regex_automata::meta::Regex;
use std::ops::Range;

/// The labelled rules: the patterns of the `labelled_values` slice.
fn labelled() -> Vec<usize> {
    let found: Vec<usize> = PATTERNS
        .iter()
        .enumerate()
        .filter(|(_, pattern)| pattern.name.ends_with("Assignment"))
        .map(|(idx, _)| idx)
        .collect();
    assert!(!found.is_empty());
    found
}

/// Label words of each labelled rule: its bare label, a key that ends in it
/// (a package name), and a spelling the rule's label list adds.
fn labels(name: &str) -> &'static [&'static str] {
    match name {
        "passwordAssignment" => &["password", "db_password", "pbkdf2-password", "PASSWD"],
        "secretAssignment" => &["secret", "client_secret", "secret_key", "private-key"],
        "tokenAssignment" => &["access_token", "auth_token", "api_key", "x-api-key"],
        other => panic!("{other}: name its label words here"),
    }
}

/// Versions, version ranges and dependency specifiers, as manifests write
/// them: semver and its ranges (npm, Cargo, Composer), PEP 440 (pip,
/// Poetry), RubyGems, Go modules, Maven and Gradle, and the npm, Yarn, pnpm
/// and JSR protocols. Credential-free URLs of a git or archive dependency.
const VERSION_FORMS: &[&str] = &[
    "1.2.1",
    "0.5",
    "^1.2",
    "~1.2.3",
    ">=1.0 <2",
    "1.x",
    "1.2.*",
    "*",
    "x",
    "latest",
    "next",
    "beta",
    "canary",
    "1.2.3-beta.1",
    "1.0.0-alpha.1+build.5",
    "v1.2.0",
    "v0.0.0-20240101123456-abcdef123456",
    "v2.0.0+incompatible",
    "1.2.3.RELEASE",
    "1.2.3-SNAPSHOT",
    "1.7.3rc1",
    "1.0.post1.dev2",
    "~> 3.1",
    "==1.7.3",
    "~=1.4",
    "!=1.5",
    ">=1.0,<2.0",
    ">=0.5, <0.7",
    ">=1.0.0 || <0.5.0",
    "1.2.3 - 2.0.0",
    "^1 || ^2",
    "[1.0,2.0)",
    "1.2.+",
    "latest.release",
    "workspace:*",
    "workspace:^1.2.3",
    "npm:pkg@1",
    "npm:@scope/pkg@^1.2",
    "file:../x",
    "link:../x",
    "portal:../x",
    "catalog:",
    "catalog:react18",
    "jsr:@std/path@^1.0",
    "patch:y-token@npm%3A1.0.0#~/.yarn/patches/y.patch",
    "github:user/repo",
    "github:user/repo#v1.2",
    "gitlab:user/repo",
    "git+https://github.com/user/repo.git",
    "git+ssh://git@github.com:user/repo.git#v1.0.0",
    "git://github.com/user/repo.git#semver:^1.0",
    "https://registry.npmjs.org/pbkdf2-password/-/pbkdf2-password-1.2.1.tgz",
    "https://registry.npmjs.org/@scope/pkg/-/pkg-1.0.0.tgz",
    "org.x:spring-password:1.2.3",
    "com.auth0:java-jwt:4.4.0",
    "io.jsonwebtoken:jjwt-api:0.12.5",
];

/// The assignments a labelled rule reads, each with the value forms it
/// takes: JSON and single-quoted maps, TOML, YAML and `.env` or
/// `.properties` bare values, and a URL query.
fn assignments(label: &str, value: &str) -> Vec<String> {
    let mut lines = vec![
        format!("\"{label}\": \"{value}\","),
        format!("{{'{label}': '{value}'}}"),
        format!("{label} = \"{value}\""),
        format!("{label}: {value}"),
        format!("{label}={value}"),
    ];
    if !value.contains([' ', '&', '#', '?']) {
        lines.push(format!("GET /x?{label}={value}&page=2 HTTP/1.1"));
    }
    lines
}

/// No labelled rule hides a version or a specifier: each rule matches every
/// assignment of every form in [`VERSION_FORMS`] (its label is read) and
/// takes the value through the branch that hides nothing, so no span is
/// left in either value form and no request is refused.
#[test]
fn no_labelled_rule_hides_a_version_or_specifier() {
    let mut read = 0;
    for idx in labelled() {
        let regex = pattern_regex(idx);
        let groups = Groups::of(regex);
        for label in labels(PATTERNS[idx].name) {
            for value in VERSION_FORMS {
                for line in assignments(label, value) {
                    let mut matched = false;
                    for captures in regex.captures_iter(&line) {
                        matched = true;
                        let found = groups.read(&line, &captures, ValueForm::Config);
                        assert_eq!(
                            found.and_then(|found| line.get(found.secret()?)),
                            None,
                            "{}: {line}",
                            PATTERNS[idx].name
                        );
                    }
                    assert!(matched, "{} reads no label in {line}", PATTERNS[idx].name);
                    for form in [ValueForm::Code, ValueForm::Config] {
                        assert_eq!(secret_spans_in(&line, form), Vec::new(), "{form:?}: {line}");
                    }
                    assert!(!holds_credential_as_request(&line), "refused: {line}");
                    read += 1;
                }
            }
        }
    }
    assert!(read >= VERSION_FORMS.len() * labelled().len());
}

/// Dependency lines of every manifest form, each naming a package whose name
/// ends in a label word: they read as written in both value forms and a
/// request may search for them.
const MANIFEST_LINES: &[&str] = &[
    // package.json, also minified.
    r#"    "pbkdf2-password": "1.2.1","#,
    r#"    "jsonwebtoken": "^9.0.2","#,
    r#"    "@types/jsonwebtoken": "~9.0.5","#,
    r#"    "csrf-token": ">=1.0 <2","#,
    r#"    "secure-password": "1.x","#,
    r#"    "client-secret": "*","#,
    r#"    "x-api-key": "latest","#,
    r#"    "generate-password": "workspace:*","#,
    r#"    "secret-key": "npm:pkg@1","#,
    r#"    "passport-token": "file:../x","#,
    r#"    "private-key": "link:../private-key","#,
    r#"    "jwt-token": "github:user/repo","#,
    r#"    "git-token": "git+https://github.com/user/repo.git#v1.2.0","#,
    r#"    "tar-password": "https://registry.npmjs.org/tar-password/-/tar-password-1.2.1.tgz""#,
    r#"{"dependencies":{"pbkdf2-password":"1.2.1","jsonwebtoken":"^9.0.2"}}"#,
    // Composer.
    r#"    "vendor/password": "^1.2","#,
    // Cargo.toml.
    r#"password-hash = "0.5""#,
    r#"password-hash = { version = "0.5", features = ["alloc"] }"#,
    r#"rpassword = "7.3.1""#,
    r#"jsonwebtoken = "9.3.0""#,
    r#"jsonwebtoken = { version = "9.3", default-features = false }"#,
    r#"rpassword = "=7.3.1""#,
    r#"secret = ">=0.5, <0.7""#,
    // requirements.txt.
    "django-password-validators==1.7.3",
    "pyjwt-token>=2.8,<3",
    "passlib-password~=1.7",
    r#"secret-token[extra]==1.0 ; python_version >= "3.8""#,
    // pyproject.toml (Poetry).
    r#"flask-password = "^1.0""#,
    r#"django-password = { version = "^1.0", optional = true }"#,
    r#"jwt-token = ">=1.0,<2.0""#,
    r#"fernet-secret = "1.0.0rc1""#,
    // Gemfile and Gemfile.lock.
    r#"gem "bcrypt-password", "~> 3.1""#,
    r#"gem "jwt-token", ">= 1.0", "< 2""#,
    "    bcrypt-password (3.1.20)",
    // go.mod.
    "\tgithub.com/x/password v1.2.0",
    "require github.com/x/token v0.0.0-20240101123456-abcdef123456 // indirect",
    // pom.xml.
    "<artifactId>spring-password</artifactId>",
    "<version>1.2.3.RELEASE</version>",
    "<password.version>1.2</password.version>",
    // Gradle and its version catalog.
    "implementation 'org.x:spring-password:1.2.3'",
    r#"implementation("org.x:spring-password:1.2.3")"#,
    r#"spring-password = "org.x:spring-password:1.2.3""#,
    r#"spring-password = "1.2.3""#,
    r#"jjwt-token = { module = "io.jsonwebtoken:jjwt-api", version.ref = "jjwt" }"#,
    r#"jjwt = "io.jsonwebtoken:jjwt-api:0.12.5""#,
    r#"auth-token = { module = "com.example.auth-token:client", version = "1.0.0" }"#,
    // YAML lock and config forms (pnpm, Yarn Berry).
    "      jsonwebtoken: 9.0.2",
    "      secure-password: ^4.0.0",
    r#"    jsonwebtoken: "npm:^9.0.2""#,
];

/// Dependency lines of manifests read as code (go.mod, Gradle scripts): a
/// bare word after a label is an identifier there, as in every code file.
const CODE_MANIFEST_LINES: &[&str] = &[
    "replace github.com/x/password => github.com/y/password v1.2.0",
    "spark.jars.packages=org.apache.hadoop:hadoop-aws:3.3.4,io.jsonwebtoken:jjwt-api:0.12.5",
    r#"implementation(group = "io.jsonwebtoken", name = "jjwt-api", version = "0.12.5")"#,
];

#[test]
fn every_manifest_form_reads_as_written() {
    let mut hidden = Vec::new();
    let lines = MANIFEST_LINES
        .iter()
        .map(|line| (line, [ValueForm::Code, ValueForm::Config].as_slice()))
        .chain(
            CODE_MANIFEST_LINES
                .iter()
                .map(|line| (line, [ValueForm::Code].as_slice())),
        );
    for (line, forms) in lines {
        for &form in forms {
            let spans = secret_spans_in(line, form);
            if !spans.is_empty() {
                hidden.push(format!("{form:?}: {}", replaced(line, &spans)));
            }
        }
        if holds_credential_as_request(line) {
            hidden.push(format!("refused: {line}"));
        }
    }
    assert_eq!(hidden, Vec::<String>::new());
}

/// A URL or a specifier that carries a credential, and any value that is not
/// a version or a specifier, stays hidden: the specifier forms admit no
/// userinfo but `git@`, and an archive URL ends in its archive's name.
#[test]
fn a_specifier_or_url_that_carries_a_credential_stays_hidden() {
    for (line, secret) in [
        (
            r#""git-token": "git+https://user:s3cretPass@github.com/user/repo.git""#,
            "s3cretPass",
        ),
        (
            r#""tar-password": "https://user:s3cretPass@registry.example/x-1.0.0.tgz""#,
            "s3cretPass",
        ),
        (
            r#"access_token = "https://hooks.example.com/services/T000/B000/XXXXsecret""#,
            "XXXXsecret",
        ),
        (r#"password = "1.2.3x9Secret""#, "1.2.3x9Secret"),
        (r#"password = "1.2.3.4abc""#, "1.2.3.4abc"),
        (r#"password = "x-secret-123""#, "x-secret-123"),
        (r#"api_key = "12345678""#, "12345678"),
        (
            r#"access_token: "123456.1234560123456789""#,
            "123456.1234560123456789",
        ),
        (
            r#"access_token = "npm_s3cretT0kenValue""#,
            "npm_s3cretT0kenValue",
        ),
        (
            r#"secret = "latest-and-greatest-9""#,
            "latest-and-greatest-9",
        ),
        (r#"password = "(hunter2)""#, "hunter2"),
    ] {
        for form in [ValueForm::Code, ValueForm::Config] {
            let out = replaced(line, &secret_spans_in(line, form));
            assert!(!out.contains(secret), "{form:?}: {line} -> {out}");
            assert!(out.contains("[REDACTED-"), "{form:?}: {line} -> {out}");
        }
    }
}

/// A labelled rule compiled from `source` as the detector compiles it.
fn compile(source: &str) -> Regex {
    super::super::regex_forms::builder(4 << 20)
        .build(&super::super::regex_forms::ascii_word_boundaries(source))
        .expect("labelled rule")
}

/// The secrets the labelled rule `regex` finds in `text` read as `form`, by the
/// detector's own steps ([`scan::secrets`]).
fn secrets_by(regex: &Regex, text: &str, form: ValueForm) -> Vec<Range<usize>> {
    let groups = Groups::of(regex);
    let mut captures = regex.create_captures();
    let mut found = Vec::new();
    scan::secrets(
        text,
        |from, anchored| {
            regex.search_captures(&scan::input(text, from, anchored), &mut captures);
            groups.read(text, &captures, form)
        },
        |secret| {
            if !secret.is_empty() && !is_hidden(text.get(secret.clone()).unwrap_or_default()) {
                found.push(secret);
            }
        },
    );
    found
}

/// Credentials the labelled rules hide in every form a test of this crate
/// names: maps, assignments, `.env` and `.properties`, query strings, an
/// interpolation's default, kubeconfig and Docker fields.
const POSITIVES: &[&str] = &[
    r#"password = "SuperSecretPw123""#,
    "db_password = 'hunter2x!'",
    "password: s3cretYamlPw",
    "db.password=prop-secret-123",
    r#""password": "Tr0ub4dor&3xK9","#,
    r#""client_secret": "abc123def456""#,
    r#"api_key: "0123456789abcdef0123456789abcdef""#,
    r#"SECRET_KEY="django-insecure-k3y9""#,
    "'pwd' => 'p4ssw0rd'",
    "auth_token := abc123xyz9",
    "password: hunter2",
    "secret: sunshine",
    r#"{"password": "letmein1"}"#,
    r#"fetch("/x?token=abc123xyz&page=2")"#,
    "GET /v1?access_token=Abc123Def456 HTTP/1.1",
    "spring.datasource.password=${MYSQL_PASS:petclinic}",
    "PASSWORD=${DB_PASS:-hunter2x}",
    "ALTER USER u PASSWORD 'S3cretPw!';",
    "        refresh-token: 'fake-planted-refresh-0004'",
    r#"  "identitytoken": "fake-planted-identity-token-0001","#,
    "password: 12345678",
    "spring.datasource.password:hunter2x",
    "db.password:hunter2:x1",
];

/// Where a labelled rule's coordinate branch opens (`|"io.…token:artifact"`),
/// the branch a label inside a dependency's coordinate takes, and the two
/// marks it closes after: its second form's group, then that form's end.
const COORDINATE_OPEN: &str = r#"|(?:["'](?:[a-z0-9_-]+\.)+"#;
const COORDINATE_CLOSE: [&str; 2] = ["(?P<template_coordinate_bare>)", r"|\z))"];

/// A branch that matches nothing, in place of a value's versions.
const NO_VALUE: &str = r"[^\s\S]";

/// `source` without its coordinate branch, or `None` when it has none.
fn without_coordinate_branch(source: &str) -> Option<String> {
    let open = source.rfind(COORDINATE_OPEN)?;
    let mut close = open;
    for mark in COORDINATE_CLOSE {
        close += source[close..].find(mark)? + mark.len();
    }
    Some(format!("{}{}", &source[..open], &source[close..]))
}

/// Whether the match of `after` that covers `span` of `text` took its
/// value as a version or a specifier (its template text is wholly one) or
/// went through the coordinate branch: what the change declares.
fn released_by_declared_forms(
    after: &Regex,
    declared: &Regex,
    text: &str,
    span: &Range<usize>,
) -> bool {
    let names: Vec<Option<&str>> = group_names(after).collect();
    after.captures_iter(text).any(|captures| {
        let whole = captures.get_group(0).expect("match");
        whole.start <= span.start
            && span.end <= whole.end
            && names.iter().enumerate().any(|(group, name)| {
                let Some(found) = captures.get_group(group) else {
                    return false;
                };
                match name {
                    Some("template_coordinate" | "template_coordinate_bare") => true,
                    Some(
                        "template_dq" | "template_sq" | "template_bare" | "template_query"
                        | "template_doubled",
                    ) => declared.is_match(text.get(found.range()).unwrap_or_default()),
                    _ => false,
                }
            })
    })
}

/// The redaction spans of every labelled rule are the ones it found before
/// it took versions, specifiers and coordinates as values that hide nothing
/// (its regex without [`VERSION_OR_SPECIFIER`] and without its coordinate
/// branch), except spans that are wholly a version or a specifier, or an
/// artifact named after a coordinate's group: on samples of every pattern,
/// the crates' own sources, the credential forms the tests name, and every
/// manifest line.
#[test]
fn labelled_spans_differ_only_on_versions_and_specifiers() {
    let alternative = format!("|{VERSION_OR_SPECIFIER}");
    let declared = Regex::new(&format!("(?i)^(?:{VERSION_OR_SPECIFIER})$")).expect("grammar");
    let mut texts: Vec<String> = POSITIVES.iter().map(|line| (*line).to_owned()).collect();
    texts.extend(MANIFEST_LINES.iter().map(|line| (*line).to_owned()));
    let mut rng = Lcg(0x7e55);
    texts.extend((0..PATTERNS.len()).flat_map(|idx| matching_samples(idx, &mut rng)));
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut stack = vec![crates];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "rs" || ext == "json" || ext == "toml")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                texts.push(text);
            }
        }
    }
    let (mut kept, mut released) = (0, 0);
    let mut changed = Vec::new();
    for idx in labelled() {
        let after = PATTERNS[idx].regex;
        assert!(
            after.contains(&alternative),
            "{}: takes no version as a value that hides nothing",
            PATTERNS[idx].name
        );
        let before = without_coordinate_branch(after)
            .unwrap_or_else(|| panic!("{}: no coordinate branch", PATTERNS[idx].name));
        let before = before
            .replace(&alternative, "")
            .replace(VERSION_OR_SPECIFIER, NO_VALUE);
        let before = compile(&before);
        let after = compile(after);
        for text in &texts {
            for form in [ValueForm::Code, ValueForm::Config] {
                let old = secrets_by(&before, text, form);
                let new = secrets_by(&after, text, form);
                for span in &new {
                    if !old.contains(span) {
                        changed.push(format!(
                            "{} {form:?} hides more: {:?}",
                            PATTERNS[idx].name,
                            &text[span.clone()]
                        ));
                    }
                }
                for span in &old {
                    if new.contains(span) {
                        kept += 1;
                    } else if released_by_declared_forms(&after, &declared, text, span) {
                        released += 1;
                    } else {
                        changed.push(format!(
                            "{} {form:?} no longer hides: {:?}",
                            PATTERNS[idx].name,
                            &text[span.clone()]
                        ));
                    }
                }
            }
        }
    }
    assert_eq!(changed, Vec::<String>::new());
    assert!(kept >= 2 * POSITIVES.len(), "{kept} spans kept");
    assert!(released > 0, "no version was hidden before");
}
