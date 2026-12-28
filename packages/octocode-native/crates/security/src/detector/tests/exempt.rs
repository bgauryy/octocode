//! Text a rule reads and hides nothing of (a permission level, a template, a
//! placeholder, a version, a coordinate, a ternary branch, a paging key, a bare
//! word in code) changes nothing about what is hidden beside it: a secret on the
//! same line is redacted exactly as it is when it stands alone. Fake values only.

use super::*;

const FORMS: [ValueForm; 2] = [ValueForm::Code, ValueForm::Config];

/// What separates two entries of one line, and the line's own end.
const DELIMITERS: &[&str] = &[
    " ", "\t", ",", ", ", ";", "}", "]", ")", "}, {", "\n", "\r\n", "&&", " && ", " || ", " | ",
];

/// A shell operator glued to the text before it. A value with no quotes may hold
/// a `|`, so what is hidden may take the operator with it.
const GLUED_PIPES: &[&str] = &["||", "|", "|| "];

/// A value no known secret is spelled like.
const FAKE: &str = "hunter2xFake9";

/// A label of each labelled rule.
const LABELS: &[&str] = &["db_password", "client_secret", "access_token", "api_key"];

/// The bare words of code among the exempt values.
const IDENTIFIERS: &[&str] = &["userPass1", "req.headers.authorization"];

/// Whether `exempt` after `at` is spelled like a URL's query
/// (`&&password=userPass1`), whose value is hidden in code too.
fn reads_as_query(at: &str, exempt: &str) -> bool {
    at == "&&"
        && IDENTIFIERS
            .iter()
            .any(|word| exempt.ends_with(&format!("={word}")))
}

/// The bare key of `label`: what a query names a secret by, and a ternary
/// branch is quoted as.
fn key(label: &str) -> &str {
    label.trim_start_matches("db_")
}

fn read(text: &str, form: ValueForm) -> String {
    replaced(text, &secret_spans_in(text, form))
}

/// The assignments of `label` that hide nothing, read as `form`.
fn exempt(label: &str, form: ValueForm) -> Vec<String> {
    let mut values = vec![
        "${DB_PASS}",
        "\"${DB_PASS:-}\"",
        "${DB_PASS:changeme}",
        "${vault:secret/data/app}",
        "$DB_PASS",
        "{{ vault.pw }}",
        "\"{{vault.pw}}\"",
        "<your-value>",
        "\"<your-value>\"",
        "'<your-value>'",
        "%s",
        "%(name)s",
        "[REDACTED-GITHUBTOKENS]",
        "\"[REDACTED-GITHUBTOKENS]\"",
        "\"password\"",
        "changeme",
        "\"changeme\"",
        "true",
        "null",
        "void",
        "1234",
        "/run/secrets/db",
        "\"/cb?a=1,b;c=(d)\"",
        "\"${cfg['pw']}\"",
        "\"{{lookup('env','X')}}\"",
        "\"./pw.txt\"",
        "~/x?y",
        "pk_live_fake1",
        "1.2.3",
        "\"^9.0.2\"",
        ">=1.0 <2",
        "[1.0,2.0)",
        "\"workspace:*\"",
        "file:../x",
        "git+https://github.com/user/repo.git",
        "org.x:spring-web:1.2.3",
    ];
    if form == ValueForm::Code {
        values.extend(IDENTIFIERS);
    }
    let mut lines: Vec<String> = values
        .into_iter()
        .flat_map(|value| {
            [
                format!("{label}: {value}"),
                format!("\"{label}\": {value}"),
                format!("{label}={value}"),
            ]
        })
        .collect();
    if label == "access_token" {
        lines.extend(["write", "\"read\"", "'none'"].map(|level| format!("id-token: {level}")));
        lines.push("\"id-token\": \"write\"".to_owned());
    }
    lines.extend([
        format!("c ? '{}' : 'text'", key(label)),
        "/x?next_token=Abc123Def456".to_owned(),
        format!("/x?next_{label}=changeme"),
        format!("/x?{label}=$TOKEN"),
        format!("/x?{label}=changeme"),
        format!("\"io.x.{label}:api:0.12.5\""),
        "mongodb://app:${DB_PASS}@db/app".to_owned(),
    ]);
    if form == ValueForm::Code {
        lines.push(format!("io.x.{label}:api:0.12.5"));
    }
    lines
}

/// The spellings of a secret under `label`, read as `form`.
fn secrets(label: &str, form: ValueForm) -> Vec<String> {
    let mut lines = vec![
        format!("{label}: \"{FAKE}\""),
        format!("{label}='{FAKE}'"),
        format!("\"{label}\": \"{FAKE}\""),
        format!("{label}: \"<{FAKE}\""),
        format!("{label}: \"{{{{{FAKE}\""),
        format!("{label}: \"${{{FAKE}\""),
        format!("{label}: \"12&{FAKE}\""),
        format!("{label}: 'changeme,{FAKE}'"),
        format!("{label}=${{DB_PASS:-{FAKE}}}"),
        format!("/x?{}={FAKE}", key(label)),
        format!("mongodb://app:{FAKE}@db/app"),
    ];
    if form == ValueForm::Config {
        lines.push(format!("{label}: {FAKE}"));
        lines.push(format!("{label}={FAKE}"));
    }
    lines
}

/// The three lines a permission grant left in the clear.
#[test]
fn a_secret_after_a_permission_grant_is_hidden() {
    for line in [
        format!("id-token: \"write\" access_token: \"{FAKE}\""),
        format!("{{id-token: write,access_token: \"{FAKE}\"}}"),
        format!("id-token: write access_token: \"{FAKE}\""),
    ] {
        for form in FORMS {
            let out = read(&line, form);
            assert!(!out.contains(FAKE), "{form:?}: {out}");
            assert!(out.contains("write"), "{form:?}: {out}");
        }
    }
}

/// `text` as a string literal between two `quote`s writes it.
pub(super) fn escaped(text: &str, quote: char) -> String {
    text.replace('\\', r"\\")
        .replace(quote, &format!("\\{quote}"))
}

/// `line` inside each string a file of another language holds it in: JSON, a
/// dotenv line or a command in JavaScript, Rust, YAML and shell, one escape deep
/// and two, and in the strings that escape nothing (none when the string
/// cannot hold the line, or its quote belongs to no language `form` reads).
fn contained(line: &str, form: ValueForm) -> Vec<String> {
    let once = escaped(line, '"');
    let mut strings = vec![
        format!("const s = \"{once}\";"),
        format!("body: \"{once}\""),
        format!("curl -d \"{{{once}}}\" https://h.example/x"),
        format!(
            "const s = \"{{\\\"body\\\":\\\"{}\\\"}}\";",
            escaped(&once, '"')
        ),
        format!("const s = '{}';", escaped(line, '\'')),
        format!("let s = r#\"{line}\"#;"),
    ];
    if !line.contains('\'') {
        strings.push(format!("body: '{line}'"));
        strings.push(format!("curl -d '{{{line}}}' https://h.example/x"));
    }
    if form == ValueForm::Code && !line.contains('`') {
        strings.push(format!("const s = `{line}`;"));
    }
    strings
}

/// The lines read by a property that differ from what it expects, by the text
/// they share: how many, and the first.
#[derive(Default)]
struct Differ {
    lines: usize,
    by_text: std::collections::BTreeMap<String, (usize, String)>,
}

impl Differ {
    fn expect(&mut self, shared: &str, form: ValueForm, line: &str, expected: &str) {
        self.judge(shared, form, line, |out| out == expected);
    }

    fn judge(&mut self, shared: &str, form: ValueForm, line: &str, good: impl Fn(&str) -> bool) {
        self.lines += 1;
        let out = read(line, form);
        if !good(&out) {
            self.by_text
                .entry(format!("{form:?}: {shared}"))
                .or_insert_with(|| (0, format!("{line:?}\n      -> {out:?}")))
                .0 += 1;
        }
    }

    fn assert_none(&self) {
        assert!(
            self.by_text.is_empty(),
            "{} of {} lines differ:\n{}",
            self.by_text.values().map(|(count, _)| count).sum::<usize>(),
            self.lines,
            self.by_text
                .iter()
                .map(|(shared, (count, first))| format!("{shared}: {count}, first {first}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// The JSON entries of `label` that hold a secret.
fn json_secrets(label: &str, _: ValueForm) -> Vec<String> {
    ["", "<", "{{", "${", "12&", "changeme,", "${DB_PASS:-"]
        .iter()
        .map(|before| {
            let after = if before.ends_with('-') { "}" } else { "" };
            format!("\"{label}\": \"{before}{FAKE}{after}\"")
        })
        .collect()
}

/// Each exempt text of every label with each of its `secrets` beside it, read as
/// `form`: the exempt text, the secret and the secret as it is redacted alone.
fn pairs(
    form: ValueForm,
    secrets: fn(&str, ValueForm) -> Vec<String>,
    mut each: impl FnMut(&str, &str, &str),
) {
    for label in LABELS {
        let secrets: Vec<(String, String)> = secrets(label, form)
            .into_iter()
            .map(|secret| {
                let alone = read(&secret, form);
                assert!(!alone.contains(FAKE), "{form:?}: {alone}");
                (secret, alone)
            })
            .collect();
        for exempt in exempt(label, form) {
            assert_eq!(read(&exempt, form), exempt, "{form:?}: not exempt alone");
            for (secret, alone) in &secrets {
                each(&exempt, secret, alone);
            }
        }
    }
}

/// Exempt text before, after and between secrets on one line, with every
/// delimiter: each secret is redacted as it is alone, and the exempt text reads
/// as written.
#[test]
fn exempt_text_changes_nothing_of_a_secret_beside_it() {
    let mut differ = Differ::default();
    for form in FORMS {
        pairs(form, secrets, |exempt, secret, alone| {
            for at in DELIMITERS.iter().filter(|at| !reads_as_query(at, exempt)) {
                for (line, expected) in [
                    (
                        format!("{exempt}{at}{secret}"),
                        format!("{exempt}{at}{alone}"),
                    ),
                    (
                        format!("{secret}{at}{exempt}"),
                        format!("{alone}{at}{exempt}"),
                    ),
                    (
                        format!("{{{secret}{at}{exempt}{at}{secret}{at}{secret}}}"),
                        format!("{{{alone}{at}{exempt}{at}{alone}{at}{alone}}}"),
                    ),
                ] {
                    differ.expect(exempt, form, &line, &expected);
                }
            }
            for at in GLUED_PIPES {
                let line = format!("{exempt}{at}{secret}{at}{exempt}");
                differ.judge(exempt, form, &line, |out| !out.contains(FAKE));
            }
        });
    }
    differ.assert_none();
}

/// JSON entries held in a string of another file, escaped once or twice, with
/// exempt text between them: each secret is redacted as it is in plain JSON, and
/// the string around it, its escapes included, reads as written.
#[test]
fn json_held_in_a_string_is_redacted_as_plain_json() {
    let mut differ = Differ::default();
    for form in FORMS {
        pairs(form, json_secrets, |exempt, secret, alone| {
            for at in [", ", ",", "&&", "; "]
                .into_iter()
                .filter(|at| !reads_as_query(at, exempt))
            {
                let line = format!("{secret}{at}{exempt}{at}{secret}");
                let expected = format!("{alone}{at}{exempt}{at}{alone}");
                for (held, expected) in contained(&line, form)
                    .iter()
                    .zip(contained(&expected, form))
                {
                    differ.expect(exempt, form, held, &expected);
                }
            }
        });
    }
    differ.assert_none();
}

/// The lines as files write them: only the value is masked, at each depth, in
/// every outer quote; a placeholder reads as written.
#[test]
fn escaped_json_in_a_string_hides_only_the_value() {
    for (before, after) in [
        (r#"curl -d "{\"password\":\""#, r#"\"}" https://h.example"#),
        (r#"curl -d '{\"password\":\""#, r#"\"}' https://h.example"#),
        (
            r#"  body: "{\"user\": \"a\", \"db_password\": \""#,
            r#"\"}""#,
        ),
        (
            r#"const s = "{\\\"body\\\":\\\"{\\\"password\\\": \\\""#,
            r#"\\\"}";"#,
        ),
        (r#"let s = "{\"password\":\""#, r#"\",\"n\":1}";"#),
        (r"const s = '{\'password\': \'", r"\'}';"),
    ] {
        for form in FORMS {
            assert_eq!(
                read(&format!("{before}{FAKE}{after}"), form),
                format!("{before}[REDACTED-PASSWORDASSIGNMENT]{after}"),
                "{form:?}"
            );
            for exempt in ["changeme", "${DB_PASS}", "<your-password>", "^1.2.3"] {
                let line = format!("{before}{exempt}{after}");
                assert_eq!(read(&line, form), line, "{form:?}");
            }
        }
    }
}

/// How a string literal between `"` or `'` writes `text` (JSON, JavaScript,
/// Rust, YAML).
fn literal(text: &str, quote: char) -> String {
    escaped(text, quote)
        .replace('\n', r"\n")
        .replace('\r', r"\r")
        .replace('\t', r"\t")
}

/// How a shell writes `text` between double quotes.
fn shell(text: &str) -> String {
    escaped(text, '"').replace('$', r"\$").replace('`', r"\`")
}

/// The strings that hold a text, one deep and two: what stands before it, how
/// the string writes it, and what closes the string.
type Holder = (&'static str, fn(&str) -> String, &'static str);
const HOLDERS: &[Holder] = &[
    ("const s = \"", |text| literal(text, '"'), "\";"),
    ("const s = '", |text| literal(text, '\''), "';"),
    ("bash -c \"", shell, "\" x"),
    (
        "const s = \"{\\\"body\\\":\\\"",
        |text| literal(&literal(text, '"'), '"'),
        "\\\"}\";",
    ),
    (
        "{\"run\": \"bash -c \\\"",
        |text| literal(&shell(text), '"'),
        "\\\"\"}",
    ),
    (
        "const s = '{\"body\":\"",
        |text| literal(&literal(text, '"'), '\''),
        "\"}';",
    ),
    (
        "const s = \"f(\\'",
        |text| literal(&literal(text, '\''), '"'),
        "\\')\";",
    ),
];

/// Values a key may be assigned, secret or not, as the plain text spells them.
const VALUES: &[&str] = &[
    FAKE,
    "pa$$word1",
    "$ecret$word1",
    "it's2xab",
    "a\"b12x",
    "pa`ss1x",
    "<hunter2xFake9",
    "changeme,hunter2xFake9",
    r"ab\\cd1234",
    r#"pa\"ss99x"#,
    r"pa\'ss99x",
    r"ab\/cd1234==",
    r"\\hunter2xFake9\\",
    r"caf\u00e9-Fake9",
    "'+pass+'",
    "\"+pass+\"",
    "${DB_PASS:-hunter2xFake9}",
    "${DB_PASS:-}",
    "${DB_PASS:changeme}",
    "${vault:secret/data/app}",
    "${cfg['pw']}",
    "$DB_PASS",
    "{{vault.pw}}",
    "{{lookup('env','X')}}",
    "<your-value>",
    "[password]",
    "%s",
    "%(name)s",
    "[REDACTED-GITHUBTOKENS]",
    "password",
    "changeme",
    "true",
    "void",
    "1234",
    "/run/secrets/db",
    "./pw.txt",
    "pk_live_fake1",
    "1.2.3",
    "^9.0.2",
    ">=1.0 <2",
    "workspace:*",
    "org.x:spring-web:1.2.3",
    "read",
    "write",
    "two words",
    "abc",
    "",
];

/// What may follow an assignment.
const AFTER_LINE: &[&str] = &["", ", b: 1", "; x", "\nb=1", "\tb", "}", " && y"];

/// The assignments of `label` a file may hold, secret or not.
fn assignments(label: &str) -> Vec<String> {
    let keys = [
        label.to_owned(),
        format!("\"{label}\""),
        format!("'{label}'"),
        format!("a,\n{label}"),
        format!("&&{}", label.to_uppercase()),
        format!("c ? '{}'", key(label)),
        format!("\"io.x.{label}:api\", \"{label}\""),
    ];
    let operators = [
        ": ",
        "=",
        " = ",
        "\t:=\t",
        " => ",
        ": string = ",
        ": &'static str = ",
    ];
    let mut lines = Vec::new();
    // Every value under every key, behind two operators in turn.
    for (nth_key, key) in keys.iter().enumerate() {
        for (nth, value) in VALUES.iter().enumerate() {
            for turn in 0..2 {
                let operator = operators[(nth_key + nth + turn) % operators.len()];
                for (open, close) in [("\"", "\""), ("'", "'"), ("", ""), ("\"", "\nb")] {
                    // A value that holds its own quote as it is is another text.
                    let quoted = value.replace(&format!("\\{open}"), "");
                    if open.is_empty() || !quoted.contains(open) {
                        lines.push(format!("{key}{operator}{open}{value}{close}"));
                    }
                }
            }
        }
    }
    for value in VALUES
        .iter()
        .filter(|value| !value.contains(['"', '\'', '`']))
    {
        lines.push(format!("/x?a=1&{}={value}&b=2", key(label)));
        lines.push(format!("/x?next_{label}={value}"));
        if !value.contains([' ', '/', '@']) {
            lines.push(format!("mongodb://app:{value}@db/app"));
        }
    }
    lines
}

/// A text held in a string hides exactly what the same text hides in the plain:
/// no less, and no more.
#[test]
fn a_text_held_in_a_string_hides_exactly_what_it_hides_plain() {
    let mut differ = Differ::default();
    for form in FORMS {
        for label in LABELS.iter().chain(&["id-token"]) {
            for (line, after) in assignments(label).iter().zip(AFTER_LINE.iter().cycle()) {
                let plain = format!("{line}{after}");
                let hidden = read(&plain, form);
                for (open, write, close) in HOLDERS {
                    // An open literal ends with its line. Where the line break is
                    // escaped deeper than the quote, it stands in the literal.
                    if line.ends_with("\nb") && write("\n").len() > write("\"").len() {
                        continue;
                    }
                    differ.expect(
                        &format!("{open} {line:?}"),
                        form,
                        &format!("{open}{}{close}", write(&plain)),
                        &format!("{open}{}{close}", write(&hidden)),
                    );
                }
            }
        }
    }
    differ.assert_none();
}

/// JSON in a CSV field or a C# verbatim string, whose quotes are doubled, hides
/// exactly what the plain JSON hides.
#[test]
fn json_with_doubled_quotes_hides_exactly_what_it_hides_plain() {
    let mut differ = Differ::default();
    for form in FORMS {
        for label in LABELS.iter().chain(&["id-token"]) {
            for value in VALUES.iter().filter(|value| !value.contains('"')) {
                for plain in [
                    format!("{{\"{label}\":\"{value}\"}}"),
                    format!("{{\"a\": \"\", \"{label}\": \"{value}\", \"b\": \"\"}}"),
                    format!("c ? \"{}\" : \"{value}\"", key(label)),
                ] {
                    let hidden = read(&plain, form);
                    for (open, close) in [("1,\"", "\",2"), ("var s = @\"", "\";")] {
                        let write = |text: &str| text.replace('"', "\"\"");
                        differ.expect(
                            &plain,
                            form,
                            &format!("{open}{}{close}", write(&plain)),
                            &format!("{open}{}{close}", write(&hidden)),
                        );
                    }
                }
            }
        }
    }
    differ.assert_none();
    for line in [
        "password=\"\"+pass+\"\"",
        "{\"password\":\"\",\"username\":\"\"}",
        "if (password == \"\" || name == \"\")",
    ] {
        for form in FORMS {
            assert_eq!(read(line, form), line, "{form:?}");
        }
    }
}

/// A WireGuard key is hidden on its own line and in a string that holds its
/// file; a public key of the same shape reads as written.
#[test]
fn a_wireguard_key_is_hidden_in_a_one_line_string() {
    const KEY: &str = "ZmFrZS1mYWtlLWZha2UtZmFrZS1mYWtlLWZha2UtMDE=";
    for name in ["PrivateKey", "PresharedKey"] {
        for (before, after) in [
            (format!("[Peer]\n{name} = "), "\nEndpoint = h:1\n"),
            (
                format!("s = \"[Peer]\\n{name} = "),
                "\\nEndpoint = h:1\\n\"",
            ),
            (format!("s = \"{name}="), "\";"),
            (format!("s = \"{{\\\"{name}\\\": \\\""), "\\\"}\";"),
            (format!("wg set wg0 '{name} = "), "' # x"),
        ] {
            for form in FORMS {
                let out = read(&format!("{before}{KEY}{after}"), form);
                assert!(!out.contains(KEY), "{form:?}: {out}");
                assert!(out.starts_with(&before) && out.ends_with(after), "{out}");
            }
        }
    }
    for line in [
        format!("s = \"[Peer]\\nPublicKey = {KEY}\\n\""),
        format!("integrity: sha256-{KEY}"),
    ] {
        for form in FORMS {
            assert_eq!(read(&line, form), line, "{form:?}");
        }
    }
}

/// A sample of every pattern, held in a string: what it hides alone is hidden.
#[test]
fn a_match_of_every_pattern_is_hidden_in_a_string() {
    let mut rng = Lcg(0xe5c);
    let mut left = std::collections::BTreeMap::<&str, (usize, String)>::new();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        for text in matching_samples(idx, &mut rng).into_iter().take(12) {
            let sample = &text[BEFORE.len()..text.len() - AFTER.len()];
            if sample.contains(|c: char| c.is_control() || c == '\\' || !c.is_ascii()) {
                continue;
            }
            let once = escaped(sample, '"');
            for line in [
                format!("const s = \"{once}\";"),
                format!("const s = \"{}\";", escaped(&once, '"')),
            ] {
                let out = read(&line, ValueForm::Config);
                for span in secret_spans_in(sample, ValueForm::Config) {
                    let secret = &sample[span.range];
                    if secret.len() > 8 && out.contains(secret) {
                        let entry = left.entry(pattern.name).or_insert((0, line.clone()));
                        entry.0 += 1;
                    }
                }
            }
        }
    }
    assert!(left.is_empty(), "{} patterns: {left:#?}", left.len());
}

/// A shell assignment glued to an operator is judged as the assignment alone; a
/// URL's query keeps the treatment of a query, also with an empty parameter.
#[test]
fn a_shell_assignment_after_an_operator_is_no_query_key() {
    for at in ["&&", "||", ";", "|", " && "] {
        for form in FORMS {
            for (key, quote) in [
                ("DB_PASSWORD", "\""),
                ("ACCESS_TOKEN", "'"),
                ("SECRET", "\""),
            ] {
                let alone = read(&format!("{key}={quote}{FAKE}{quote} run"), form);
                assert!(!alone.contains(FAKE), "{form:?}: {alone}");
                let line = format!("cd /srv/x{at}{key}={quote}{FAKE}{quote} run");
                assert_eq!(
                    read(&line, form),
                    format!("cd /srv/x{at}{alone}"),
                    "{form:?}"
                );
            }
        }
    }
    for (line, expected) in [
        (
            format!("/x?a=1&password={FAKE}&b=2"),
            "/x?a=1&password=[REDACTED-PASSWORDASSIGNMENT]&b=2",
        ),
        (
            format!("/x?a=1&&password={FAKE}&b=2"),
            "/x?a=1&&password=[REDACTED-PASSWORDASSIGNMENT]&b=2",
        ),
        (
            format!("/x?a=1&page_token={FAKE}&b=2"),
            "/x?a=1&page_token=hunter2xFake9&b=2",
        ),
        (
            format!("/x?a=1&user_password={FAKE}&b=2"),
            "/x?a=1&user_password=[REDACTED-PASSWORDASSIGNMENT]&b=2",
        ),
        (
            "\"/x?a=1&password=\"+password+\"&b=2\"".to_owned(),
            "\"/x?a=1&password=\"+password+\"&b=2\"",
        ),
    ] {
        for form in FORMS {
            assert_eq!(read(&line, form), expected, "{form:?}");
        }
    }
}

/// A bare word that hides nothing may be the next key, and a value that hides
/// nothing may hold a query with a secret.
#[test]
fn a_value_that_hides_nothing_is_read_for_what_it_holds() {
    for line in [
        format!("a.password = b.password = \"{FAKE}\""),
        format!("a.password=b.password=\"{FAKE}\""),
        format!("this.password = password = \"{FAKE}\""),
        format!("api_key = x_api_key = api_key = '{FAKE}'"),
        format!("password=https://h.example/cb?password={FAKE}"),
        format!("password=https://h.example/cb?password=12&u=a&password={FAKE}"),
        format!("password: \"/cb?a=1&password={FAKE}\""),
        format!("password: ./cb?next_password=x?password={FAKE}"),
        format!("password: file:../x?password={FAKE}"),
        format!("password: {{{{ lookup('x', password='{FAKE}') }}}}"),
        format!("password: \"{{{{ lookup('x', password='{FAKE}') }}}}\""),
    ] {
        for form in FORMS {
            let out = read(&line, form);
            assert!(!out.contains(FAKE), "{form:?}: {line} -> {out}");
        }
    }
}

/// A quoted value is a placeholder only when it is wholly one: a secret that
/// starts like a placeholder, then holds a mark that ends a bare value, is
/// hidden whole, also when the mark is its own escaped quote and the line ends
/// before the closing one. Text after the value never makes a placeholder of it.
#[test]
fn a_quoted_value_that_starts_like_a_placeholder_is_hidden_whole() {
    for start in [
        "12", "no", "changeme", "$DB_PASS", "%s", "${X}", "{{x}}", "<x>", "1.2.3",
    ] {
        for mark in [',', ';', '&', ')', '}', ']'] {
            for line in [
                format!("password: \"{start}{mark}{FAKE}\""),
                format!("password: '{start}{mark}{FAKE}'"),
            ] {
                for form in FORMS {
                    let out = read(&line, form);
                    assert!(
                        out.contains("[REDACTED-") && !out.contains(FAKE) && !out.contains(start),
                        "{form:?}: {line} -> {out}"
                    );
                }
            }
        }
        for quote in ['"', '\''] {
            for close in [quote.to_string(), String::new()] {
                let line = |value: &str| format!("password: {quote}{value}{close}\nb: 1");
                let value = format!("{start}\\{quote}{FAKE}\\{quote}");
                for form in FORMS {
                    assert_eq!(
                        read(&line(&value), form),
                        line("[REDACTED-PASSWORDASSIGNMENT]"),
                        "{form:?}: {value}"
                    );
                }
            }
        }
    }
    for line in [
        format!("<input password=\"<{FAKE}\" /> x"),
        format!("{{\"db\":{{\"password\":\"{{{{{FAKE}\"}}}}"),
        format!("{{\"password\":\"${{{FAKE}\",\"n\":1}}"),
    ] {
        for form in FORMS {
            let out = read(&line, form);
            assert!(!out.contains(FAKE), "{form:?}: {line} -> {out}");
        }
    }
}

/// An Azure client secret, known by its own form, is hidden with any delimiter
/// on either side.
#[test]
fn a_known_form_is_hidden_at_every_delimiter() {
    let azure = format!(
        "aB3{}~{}",
        "8Q",
        "fakeSecret".repeat(4).get(..34).expect("34")
    );
    for at in DELIMITERS {
        let line = format!("x{at}{azure}{at}{azure}{at}y");
        for form in FORMS {
            let out = read(&line, form);
            assert!(!out.contains(&azure), "{form:?}: {out}");
        }
    }
}

/// A declaration's type stands between a key and its value and hides neither:
/// the value is judged as it is without the type, and the type reads as written.
#[test]
fn a_declared_type_between_a_key_and_its_value_hides_nothing() {
    for (before, after) in [
        ("const API_KEY", ": &str ="),
        ("const API_KEY", ": &'static str ="),
        ("const password", ": string ="),
        ("password", "?: string | undefined ="),
        ("val password", ": String ="),
        ("let password", ": String? ="),
        ("password", ": str="),
        ("password", ": Optional[str] ="),
        ("password", ": str | None ="),
        ("var password", " string ="),
        ("char password", "[] ="),
        ("char password", "[MAX_LEN] ="),
    ] {
        for form in FORMS {
            for quote in ['"', '\''] {
                let line = format!("{before}{after} {quote}{FAKE}{quote};");
                let untyped = read(&format!("{before} = {quote}{FAKE}{quote};"), form);
                assert!(!untyped.contains(FAKE), "{form:?}: {untyped}");
                let expected = untyped.replacen(" =", after, 1);
                assert_eq!(read(&line, form), expected, "{form:?}: {line}");
            }
            for value in ["\"changeme\"", "\"${DB_PASS}\"", "None"] {
                let line = format!("{before}{after} {value};");
                assert_eq!(read(&line, form), line, "{form:?}");
            }
        }
    }
}

/// Every entry of a Docker config's `auths` hides its `auth`, the later ones
/// too, also in a part of the file that starts after `auths`; a word under an
/// `auth` reads as written.
#[test]
fn every_docker_registry_entry_hides_its_auth() {
    // Base64 of `ci:fake-one`, `ci:fake-two!`, `ci:fake-third`.
    let values = [
        "Y2k6ZmFrZS1vbmU=",
        "Y2k6ZmFrZS10d28h",
        "Y2k6ZmFrZS10aGlyZA==",
    ];
    let entries: Vec<String> = ["ghcr.io", "https://index.docker.io/v1/", "localhost"]
        .iter()
        .zip(values)
        .map(|(host, value)| format!("\"{host}\": {{\"auth\": \"{value}\"}}"))
        .collect();
    let whole = format!("{{\"auths\": {{{}}}}}", entries.join(", "));
    for text in [whole.as_str(), &entries[1], &entries[2]] {
        for form in FORMS {
            let out = read(text, form);
            for value in values {
                assert!(!out.contains(value), "{form:?}: {out}");
            }
            assert!(out.contains("\"auth\": \"[REDACTED-"), "{form:?}: {out}");
        }
    }
    for line in [
        r#"{"api.example.com": {"auth": "basic"}}"#,
        r#"{"api.example.com": {"auth": "required"}}"#,
        r#"{"auths": {"ghcr.io": {"auth": "certificates"}}}"#,
        r#"{"user": {"auth": "Override"}}"#,
    ] {
        for form in FORMS {
            assert_eq!(read(line, form), line, "{form:?}");
        }
    }
}

/// Two samples of one pattern with a blank between them, which every pattern
/// reads as the end of a value: what either hides alone is hidden beside the
/// other.
#[test]
fn a_match_leaves_the_next_one_of_every_pattern() {
    let mut rng = Lcg(0x2bad);
    let mut left = Vec::new();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        let samples: Vec<String> = matching_samples(idx, &mut rng)
            .into_iter()
            .take(6)
            .map(|text| text[BEFORE.len()..text.len() - AFTER.len()].to_owned())
            .collect();
        for (first, second) in samples.iter().zip(samples.iter().skip(1)) {
            let hidden: Vec<Range<usize>> = secret_spans_in(second, ValueForm::Config)
                .into_iter()
                .map(|span| span.range)
                .collect();
            for at in [" ", "\t", "\n", "\r\n"] {
                let line = format!("{first}{at}{second}");
                let offset = line.len() - second.len();
                let spans = secret_spans_in(&line, ValueForm::Config);
                if hidden.iter().any(|alone| {
                    !spans.iter().any(|span| {
                        span.range.start <= alone.start + offset
                            && alone.end + offset <= span.range.end
                    })
                }) {
                    left.push(format!("{}: {line:?}", pattern.name));
                }
            }
        }
    }
    assert!(
        left.is_empty(),
        "{} lines:\n{}",
        left.len(),
        left.join("\n")
    );
}

/// A scan reads each byte of one long run a bounded number of times, whatever
/// keys the run repeats: the bytes every search of it covered, counted.
#[test]
fn a_run_of_keys_is_read_in_linear_time() {
    const READS: usize = 8;
    const UNITS: &[&str] = &[
        "password=",
        "a.password=",
        "password=a?",
        "password=/x?",
        "password=/password=",
        "?password=/x",
        "?password=aaaa",
        "?password=file:x",
        "?a_password=",
        "password=x&password=",
        "password=<a",
        "password=1.2,",
        "password=${a:",
        "\"a.password:b:c",
        "&&password=aaaa",
        "&&a_password=",
        "password=aaaa|",
        "?password=aaaa|password:",
        "\\\"password\\\":",
        "\\\"password\\\":\\\"aaaa",
        "password\\\\\\",
        "password=\\\\\\",
        "password:\\\"/x",
        "\\npassword=/x",
    ];
    for (name, label) in [
        ("passwordAssignment", "password"),
        ("secretAssignment", "client_secret"),
        ("tokenAssignment", "api_key"),
        ("tokenAssignment", "idToken"),
    ] {
        let idx = PATTERNS
            .iter()
            .position(|pattern| pattern.name == name)
            .expect("pattern");
        let regex = pattern_regex(idx);
        let groups = Groups::of(regex);
        for (unit, form) in UNITS
            .iter()
            .flat_map(|unit| FORMS.map(|form| (unit.replace("password", label), form)))
        {
            let text = unit.repeat(4000);
            let mut captures = regex.create_captures();
            let mut covered = 0;
            scan::secrets(
                &text,
                |from, anchored| {
                    regex.search_captures(&scan::input(&text, from, anchored), &mut captures);
                    covered += captures.get_match().map_or(0, |hit| hit.end() - from);
                    assert!(
                        covered <= READS * text.len(),
                        "{form:?}: {unit:?} repeated is read more than {READS} times, at {from}"
                    );
                    groups.read(&text, &captures, form)
                },
                |_| {},
            );
        }
    }
}
