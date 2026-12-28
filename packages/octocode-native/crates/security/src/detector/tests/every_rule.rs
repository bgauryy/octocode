//! What holds for every rule, whatever it reads: a key is read behind any
//! prefix as it is read alone, masking a value changes only that value, a text
//! held in a string hides what it hides alone, and a long line is read in linear
//! work. Fake values only.

use super::exempt::escaped;
use super::*;
use regex_automata::hybrid::dfa::{Cache as DfaCache, DFA};
use regex_automata::util::start;
use regex_automata::{Anchored, MatchKind};

const FORMS: [ValueForm; 2] = [ValueForm::Code, ValueForm::Config];

/// A value no known secret is spelled like.
const FAKE: &str = "hunter2xFake9";

fn read(text: &str, form: ValueForm) -> String {
    replaced(text, &secret_spans_in(text, form))
}

fn ranges(text: &str, form: ValueForm) -> Vec<Range<usize>> {
    secret_spans_in(text, form)
        .into_iter()
        .map(|span| span.range)
        .collect()
}

/// The first of each kind of failure a property meets, and how many there are.
#[derive(Default)]
struct Failures(std::collections::BTreeMap<String, (usize, String)>);

impl Failures {
    fn add(&mut self, kind: &str, seen: impl FnOnce() -> String) {
        self.0
            .entry(kind.to_owned())
            .or_insert_with(|| (0, seen()))
            .0 += 1;
    }

    fn assert_none(&self) {
        let lines: Vec<String> = self
            .0
            .iter()
            .map(|(kind, (count, first))| format!("{kind}: {count}, first {first}"))
            .collect();
        assert!(
            lines.is_empty(),
            "{} kinds:\n{}",
            lines.len(),
            lines.join("\n")
        );
    }
}

/// The credential names a labelled rule reads, as the words they are made of.
const KEYS: &[&[&str]] = &[
    &["password"],
    &["passwd"],
    &["secret"],
    &["secret", "key"],
    &["client", "secret"],
    &["private", "key"],
    &["api", "key"],
    &["access", "token"],
    &["auth", "token"],
    &["refresh", "token"],
    &["id", "token"],
    &["session", "token"],
    &["bearer", "token"],
    &["api", "token"],
    &["client", "token"],
    &["oauth", "token"],
];

/// Names that only look like one, or hold one and name another thing.
const ORDINARY: &[&[&str]] = &[
    &["token"],
    &["valid", "token"],
    &["grid", "token"],
    &["void", "token"],
    &["next", "page", "token"],
    &["csrf", "token"],
    &["max", "tokens"],
    &["tokenizer"],
    &["api", "key", "id"],
    &["access", "token", "url"],
    &["password", "hash"],
    &["public", "key"],
];

/// `words` in each style a name is written in.
fn styles(words: &[&str]) -> [String; 5] {
    let capital = |word: &str| format!("{}{}", word[..1].to_uppercase(), &word[1..]);
    let camel: String = words.iter().map(|word| capital(word)).collect();
    [
        words.join("_").to_uppercase(),
        words.join("_"),
        words.join("-"),
        words.join("."),
        format!("{}{}", words[0], &camel[words[0].len()..]),
    ]
}

/// What is assigned to a key: quoted and bare, secret and not.
const ASSIGNED: &[&str] = &[
    "=\"hunter2xFake9\"",
    " = 'hunter2xFake9'",
    ": \"hunter2xFake9\", b: 1",
    "\": \"hunter2xFake9\"}",
    ": string = \"hunter2xFake9\";",
    "=hunter2xFake9",
    ": hunter2xFake9 # note",
    "=${X:-hunter2xFake9}",
    "=${X}",
    "=$TOKEN",
    ": changeme",
    ": \"^1.2.3\"",
    "=/run/secrets/x",
    ": write",
    "\": \"read\"",
    " = os.environ[\"X\"]",
    " == \"hunter2xFake9\"",
    "(\"hunter2xFake9\")",
];

/// Every credential name reads the same alone and behind a prefix, in each style.
#[test]
fn a_prefixed_key_is_read_as_the_key_alone() {
    let mut failures = Failures::default();
    let mut hidden = 0;
    for words in KEYS {
        for prefix in [&["foo"][..], &["my", "app2"]] {
            let prefixed: Vec<&str> = prefix.iter().chain(*words).copied().collect();
            for (key, long) in styles(words).iter().zip(styles(&prefixed)) {
                if key.contains('.') && !matches!(words, [_] | ["api" | "id", "token"]) {
                    // A dot joins the prefix and the name, not a name's own words.
                    continue;
                }
                for before in ["", "const ", "{\"", "x = 1; ", "a&&"] {
                    for assigned in ASSIGNED {
                        for form in FORMS {
                            // A bare value there may be a query's, whose secret
                            // keys are a closed list.
                            if before == "a&&" && *assigned == "=hunter2xFake9" {
                                continue;
                            }
                            let alone = read(&format!("{before}{key}{assigned}"), form);
                            let expected = alone.replacen(
                                &format!("{before}{key}"),
                                &format!("{before}{long}"),
                                1,
                            );
                            hidden += usize::from(alone.contains("[REDACTED-"));
                            let line = format!("{before}{long}{assigned}");
                            let out = read(&line, form);
                            if out != expected {
                                failures.add(&format!("{long} {form:?}"), || {
                                    format!("{line} -> {out}, alone {alone}")
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(hidden > ASSIGNED.len() * KEYS.len(), "{hidden} hidden");
    failures.assert_none();
}

/// The examples of the security guide, each behind a prefix.
#[test]
fn a_prefixed_credential_is_hidden() {
    for (line, kept) in [
        (
            format!("const SERVICE_API_KEY = \"{FAKE}\";"),
            "const SERVICE_API_KEY = \"",
        ),
        (
            format!("export MY_ACCESS_TOKEN=\"{FAKE}\""),
            "export MY_ACCESS_TOKEN=\"",
        ),
        (
            format!("x = {{stripe_api_key: \"{FAKE}\"}}"),
            "x = {stripe_api_key: \"",
        ),
        (
            format!("const serviceApiKey = \"{FAKE}\";"),
            "const serviceApiKey = \"",
        ),
        (
            format!("{{\"userIdToken\": \"{FAKE}\"}}"),
            "{\"userIdToken\": \"",
        ),
        (format!("{{\"db_pwd\": \"{FAKE}\"}}"), "{\"db_pwd\": \""),
        (format!("DB_PWD=\"{FAKE}\""), "DB_PWD=\""),
        (format!("dbPwd: '{FAKE}'"), "dbPwd: '"),
        (format!("&&MY_API_KEY=\"{FAKE}\""), "&&MY_API_KEY=\""),
    ] {
        for form in FORMS {
            let out = read(&line, form);
            assert!(
                out.starts_with(kept) && !out.contains(FAKE),
                "{form:?}: {out}"
            );
        }
    }
}

/// An ordinary name is no credential's, whatever it ends in or holds.
#[test]
fn an_ordinary_name_that_holds_a_key_name_stays() {
    for words in ORDINARY {
        for key in styles(words) {
            for prefix in ["", "my_", "my-", "x."] {
                for form in FORMS {
                    for line in [
                        format!("{prefix}{key} = \"{FAKE}\""),
                        format!("{{\"{prefix}{key}\": \"{FAKE}\"}}"),
                        format!("{prefix}{key}: {FAKE}"),
                    ] {
                        assert_eq!(read(&line, form), line, "{form:?}");
                    }
                }
            }
        }
    }
}

/// A constant that spells the name of a credential, a header or a grant holds none.
#[test]
fn a_prefixed_key_assigned_a_credentials_name_stays() {
    for line in [
        "const opGetSessionToken = \"GetSessionToken\"",
        "GRANT_TYPE_REFRESH_TOKEN = 'refresh_token'",
        "expectedSessionToken := \"AWS_SESSION_TOKEN\"",
        "LoadIdToken: \"loadIdToken\",",
        "opUpdateApiKey = \"UpdateApiKey\"",
        "export GEMINI_API_KEY=\"YOUR_API_KEY\"",
        "  openai_api_key: OPENAI_API_KEY",
        "c ? 'my_api_key' : 'other_name'",
        "headerAmzSessionToken = \"x-amz-s3session-token\"",
        "SchemeIDHTTPAPIKey = \"smithy.api#httpApiKeyAuth\"",
        "const ENV_DB_PASSWORD = \"DB_PASSWORD\";",
        "const DB_PASSWORD = \"DB_PASSWORD\";",
        "envClientSecret: 'OAUTH_CLIENT_SECRET',",
        "passwordVar := `PGPASSWORD_FILE`; secretEnv = `JWT_SECRET`",
        "  db_password: DB_PASSWORD",
        "const k = useProd ? PROD_API_KEY : \"fallback-name\";",
        "const k = c ? cfg.password : 'fallback-name';",
        "k=c?e.apiKey:\"fallback-name\"",
        "w(`{\"secret\": \"`+secretName+`\",\"a\":1}`)",
        "'{\"password\":\"'.$row.'\"}'",
        "set the db_password: `projects/*/secrets/*/versions/*`",
    ] {
        for form in FORMS {
            assert_eq!(read(line, form), line, "{form:?}");
        }
    }
    // A value that says more than a name is one.
    for value in [
        "prod-api-key-7",
        "MyTokenIsFake9",
        "s3cr3t_token",
        "x-9f8e7d6c5b4a",
        "fake.api#s3cr3t9",
        "FAKE_PASSWORD_9x",
    ] {
        for line in [
            format!("SERVICE_API_KEY=\"{value}\""),
            format!("DB_PASSWORD = '{value}'"),
            format!("prod? secret: \"{value}\""),
        ] {
            let out = read(&line, ValueForm::Code);
            assert!(!out.contains(value), "{out}");
        }
    }
}

/// The pieces a value is written of, and whether each holds a literal secret.
const PIECES: &[(&str, bool)] = &[
    ("${X}", false),
    ("${X:-prod}", false),
    ("${X:-Fake9default}", true),
    ("Fake9literal", true),
    ("-", false),
];

/// What follows a quoted value, and a bare one, on its line.
const AFTER_QUOTED: &[&str] = &[
    "",
    "||echo x",
    " && y",
    ",\"host\":\"db.local\"}",
    "; z = \"w\"",
];
const AFTER_BARE: &[&str] = &[
    "",
    "||echo x",
    "&&echo x",
    " || echo x",
    " # note",
    ";echo x",
];

/// A value made of interpolations, defaults and literals shows no literal part
/// of it, and nothing around it changes.
#[test]
fn a_value_of_several_pieces_is_hidden_whole_and_alone() {
    let mut failures = Failures::default();
    let mut values: Vec<(String, bool)> = Vec::new();
    for (first, a) in PIECES {
        values.push(((*first).to_owned(), *a));
        for (second, b) in PIECES {
            values.push((format!("{first}{second}"), a | b));
            for (third, c) in PIECES {
                values.push((format!("{first}{second}{third}"), a | b | c));
            }
        }
    }
    for key in ["password", "client_secret", "SERVICE_API_KEY"] {
        for (value, secret) in &values {
            for (open, close, afters) in [
                ("=", "", AFTER_BARE),
                ("=\"", "\"", AFTER_QUOTED),
                (": '", "'", AFTER_QUOTED),
                ("\": \"", "\"", AFTER_QUOTED),
            ] {
                for after in afters {
                    let (head, tail) = (format!("{key}{open}"), format!("{close}{after}"));
                    let line = format!("{head}{value}{tail}");
                    let out = read(&line, ValueForm::Config);
                    let kept = out
                        .strip_prefix(&head)
                        .and_then(|rest| rest.strip_suffix(&tail));
                    if kept.is_none() {
                        failures.add(&format!("{open} {after:?} changes"), || {
                            format!("{line} -> {out}")
                        });
                    }
                    if *secret && out.contains("Fake9") {
                        failures.add(&format!("{open} {after:?} prints"), || {
                            format!("{line} -> {out}")
                        });
                    }
                }
            }
        }
    }
    failures.assert_none();
}

/// Samples of pattern `idx` that fit one line of ordinary text, with what they
/// hide: a control character or a backslash a class drew is a letter, a blank a
/// space. Each closes the quotes it opens.
fn one_line_samples(idx: usize, rng: &mut Lcg, count: usize) -> Vec<(String, Vec<Range<usize>>)> {
    matching_samples(idx, rng)
        .into_iter()
        .map(|text| {
            text[BEFORE.len()..text.len() - AFTER.len()]
                .chars()
                .map(|c| match c {
                    c if c.is_whitespace() => ' ',
                    c if c.is_control() || c == '\\' || !c.is_ascii() => 'q',
                    c => c,
                })
                .collect::<String>()
        })
        .filter(|text| {
            ascii_pattern_regex(idx).is_match(text)
                // Doubled quotes are the escape of another string.
                && !text.contains("\"\"")
                && ['"', '\'', '`']
                    .iter()
                    .all(|&quote| text.matches(quote).count() % 2 == 0)
        })
        .map(|text| {
            let hidden = ranges(&text, ValueForm::Config);
            (text, hidden)
        })
        .filter(|(text, hidden)| {
            // A value that opens a quote closes it.
            let quote = |at: Option<char>| at.filter(|c| ['"', '\'', '`'].contains(c));
            !hidden.is_empty()
                && hidden.iter().all(|range| {
                    let open = quote(text[..range.start].chars().next_back());
                    open.is_none() || open == quote(text[range.end..].chars().next())
                })
        })
        .take(count)
        .collect()
}

/// Every rule gives the properties below a sample, but those whose match is
/// several lines of a file or holds an escape of its own.
#[test]
fn every_rule_has_a_sample_of_one_line() {
    const SEVERAL_LINES: &[&str] = &[
        "firebaseServiceAccountPrivateKey",
        "dockerConfigAuth",
        "kubeconfigIdToken",
        "kubeconfigRefreshToken",
        "spanningCredential",
    ];
    let mut rng = Lcg(0x0e11);
    let without: Vec<&str> = (0..PATTERNS.len())
        .filter(|&idx| one_line_samples(idx, &mut rng, 1).is_empty())
        .map(|idx| PATTERNS[idx].name)
        .filter(|name| !SEVERAL_LINES.contains(name))
        .collect();
    assert_eq!(without, Vec::<&str>::new());
}

/// The rules that hide a block of lines: a private key's body.
const BLOCKS: &[&str] = &[
    "base64PemPrivateKey",
    "rsaPrivateKey",
    "opensshPrivateKey",
    "ssh2PrivateKey",
    "puttyPrivateKey",
    "firebaseServiceAccountPrivateKey",
    "openvpnClientPrivateKey",
    "secretKeyArmor",
    "pgpPrivateKeyBlock",
    "privateKeyPem",
];

/// The rules whose value is a literal of SQL, which may hold blanks and span lines.
const SENTENCES: &[&str] = &["sqlUserPassword"];

/// What no value holds, whatever rule hides it: a line break, a blank, or a quote
/// that ends the literal it stands in. A value in no quotes of its own holds none,
/// but an apostrophe in a `"` literal. SQL's literals hold blanks, lines and
/// doubled quotes.
fn misplaced(text: &str, value: &Range<usize>, sql: bool) -> Option<&'static str> {
    let secret = &text[value.clone()];
    let undoubled = secret.replace("\"\"", "__").replace("\'\'", "__");
    let secret = if sql { &undoubled } else { secret };
    if !sql && secret.contains(['\n', '\r']) {
        return Some("a line break");
    }
    if !sql && secret.contains(char::is_whitespace) {
        return Some("a blank");
    }
    let slashes = |before: &str| before.len() - before.trim_end_matches('\\').len();
    let before = &text[..value.start];
    let open = before
        .chars()
        .next_back()
        .filter(|c| ['"', '\'', '`'].contains(c));
    let depth = slashes(&before[..before.len() - usize::from(open.is_some())]);
    let ends = secret.match_indices(['"', '\'', '`']).any(|(at, quote)| {
        let written = slashes(&secret[..at]);
        match open {
            Some(open) => quote.starts_with(open) && written % (2 * (depth + 1)) == depth,
            // SQL's third literal is closed by the `$tag$` that opened it.
            None => !sql && (quote != "'" || !before.contains('"')),
        }
    });
    ends.then_some("a quote")
}

/// A masked value ends where the literal that holds it does, whatever is written
/// after it: no rule but a key block's reads over a closing quote or a line end, so
/// none deletes the code that follows.
#[test]
fn no_rule_reads_a_value_over_its_closing_quote_or_its_line() {
    let mut rng = Lcg(0xc105e);
    let mut failures = Failures::default();
    let mut read = 0;
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        if BLOCKS.contains(&pattern.name) {
            continue;
        }
        for (sample, hidden) in one_line_samples(idx, &mut rng, 12) {
            for at in hidden.iter().cloned().flatten() {
                for inside in [
                    "\"",
                    "'",
                    "`",
                    " ",
                    "\n",
                    "\";\nimport x from \"",
                    "', '",
                    "\\\\\"s+\"",
                ] {
                    let line = format!("{}{inside}{}", &sample[..at], &sample[at..]);
                    read += 1;
                    for value in ranges(&line, ValueForm::Config) {
                        let sql = SENTENCES.contains(&pattern.name);
                        let Some(what) = misplaced(&line, &value, sql) else {
                            continue;
                        };
                        failures.add(&format!("{} {what}", pattern.name), || {
                            format!("{line:?} hides {:?}", &line[value.clone()])
                        });
                    }
                }
            }
        }
    }
    assert!(read > 100 * PATTERNS.len(), "{read} lines");
    failures.assert_none();
}

/// A URL's user and password end where the URL's own text does: a quote, a blank, a
/// `/` or an `@`, whatever the scheme and whatever follows.
#[test]
fn a_url_holds_its_user_and_password_alone() {
    let mut failures = Failures::default();
    for scheme in [
        "postgresql",
        "postgres",
        "mysql",
        "jdbc:mysql",
        "jdbc:postgresql",
        "mongodb",
        "mongodb+srv",
        "redis",
        "rediss",
        "bolt",
        "timescaledb",
        "clickhouse",
        "cassandra",
        "amqp",
        "https",
        "postgresql+psycopg2",
        "s3",
    ] {
        // A URL that names no user, then text of any kind up to an `@`.
        for url in [
            "localhost:5432/app",
            "localhost:5432",
            "localhost/a:b",
            "h:1/x?y:z",
        ] {
            for after in [
                "\"; import x from \"@scope/pkg\"",
                "\";\nimport x from \"@scope/pkg\";",
                "', 'a:b', 'me@h.example:7687/x'",
                "`, `x:y@h.example:8123/x`",
                " or write to me@h.example:9042/x",
                "/b:c@h.example:7687/x",
                "\n# a: b\n@decorator:9042/x",
            ] {
                let line = format!("u = {}{scheme}://{url}{after}", after[..1].trim());
                for form in FORMS {
                    for line in [line.clone(), format!("s = \"{}\"", escaped(&line, '"'))] {
                        let out = read(&line, form);
                        if out != line {
                            failures.add(&format!("{scheme} {url} {after:?}"), || out);
                        }
                    }
                }
            }
        }
        // A user of any spelling, and a password.
        for user in [
            "app",
            "${DB_USER:-app}",
            "$DB_USER",
            "{{ db_user }}",
            "<user>",
            "a.b%40c",
        ] {
            let tail = "@db.local:7687/app";
            let url = format!("u: {scheme}://{user}:{FAKE}{tail}");
            for form in FORMS {
                let out = read(&url, form);
                if out.contains(FAKE)
                    || !out.starts_with(&url[..url.len() - FAKE.len() - tail.len()])
                    || !out.ends_with(tail)
                {
                    failures.add(&format!("{scheme} {user}"), || format!("{url} -> {out}"));
                }
            }
        }
    }
    failures.assert_none();
}

/// The forms a language assigns a literal in: what opens it and what closes it.
const LITERALS: &[(&str, &str)] = &[
    ("\"", "\""),
    ("'", "'"),
    ("`", "`"),
    ("$'", "'"),
    ("b\"", "\""),
    ("r'", "'"),
    ("r#\"", "\"#"),
    ("@\"", "\""),
    ("\"\"\"", "\"\"\""),
    ("'''", "'''"),
];

/// Every credential name hides a literal in each form a language writes one, on its
/// line and on the next, in a file and in a string that holds the file.
#[test]
fn a_key_hides_a_literal_of_any_form_on_its_line_or_the_next() {
    let mut failures = Failures::default();
    for words in KEYS {
        let prefixed: Vec<&str> = ["my"].iter().chain(*words).copied().collect();
        let quoted = format!("\"{}\":", words.join("_"));
        for key in styles(words).iter().chain(&styles(&prefixed)) {
            if key.contains('.') && !matches!(words, [_] | ["api" | "id", "token"]) {
                continue;
            }
            for assign in [
                format!("{key} ="),
                format!("{key}="),
                format!("const {key} :="),
                format!("{key}:"),
                format!("{key}: string ="),
                format!("{key} =>"),
                quoted.clone(),
            ] {
                for gap in ["", " ", "\n  ", "\r\n\t", " \n"] {
                    if gap.is_empty() && assign == format!("{key}:") && key.contains('.') {
                        // `"io.x.password:bom"` is a package's coordinate.
                        continue;
                    }
                    for (open, close) in LITERALS {
                        let line = format!("{assign}{gap}{open}{FAKE}{close}, x: 1");
                        let held = |text: &str| {
                            escaped(text, '"')
                                .replace('\n', "\\n")
                                .replace('\r', "\\r")
                                .replace('\t', "\\t")
                        };
                        let once = format!("s = \"{}\"", held(&line));
                        let twice = format!("s = \"{}\"", held(&held(&line)));
                        for line in [line, once, twice] {
                            for form in FORMS {
                                let out = read(&line, form);
                                let (head, tail) = line.split_once(FAKE).expect("a value");
                                let hidden = out
                                    .strip_prefix(head)
                                    .and_then(|rest| rest.strip_suffix(tail))
                                    .is_some_and(|value| value.starts_with("[REDACTED-"));
                                if !hidden {
                                    failures.add(&format!("{open} after {gap:?}"), || {
                                        format!("{form:?}: {line:?} -> {out:?}")
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    failures.assert_none();
}

/// A quoted run on the line after a key's `:` that has a `:` of its own is the first
/// field of a mapping, not the key's value.
#[test]
fn a_quoted_key_on_the_next_line_stays() {
    for line in [
        "secret:\n  \"description\": \"one two\"",
        "password:\r\n  'minLength' : 12",
        "\"access_token\":\n  \"description\": x y",
    ] {
        for form in FORMS {
            assert_eq!(read(line, form), line, "{form:?}");
        }
    }
    let line = format!("secret:\n  \"password\": \"{FAKE}\"");
    let out = read(&line, ValueForm::Code);
    assert_eq!(out, line.replace(FAKE, "[REDACTED-PASSWORDASSIGNMENT]"));
}

/// A literal that ends in an escaped backslash ends at its quote, so the code after
/// it stays; a quote the literal escapes is its own, also where a string in quotes of
/// the other kind doubles the backslash.
#[test]
fn a_literal_that_ends_in_a_backslash_ends_there() {
    for key in ["dir_secret", "DB_PASSWORD", "apiKey"] {
        for (value, hidden) in [("C:\\\\", false), ("C:\\\\fake9\\\\", true)] {
            for code in [
                "s+\"file.txt\";",
                "s + x;",
                "s+x+\"\";",
                ", b: \"c\"",
                "in y",
            ] {
                let line = format!("auto {key}=\"{value}\"{code}");
                let held = format!("s = \"{}\"", escaped(&line, '"'));
                for form in FORMS {
                    for (line, value) in [(&line, value.to_owned()), (&held, escaped(value, '"'))] {
                        let out = read(line, form);
                        let (head, tail) = line.split_once(&value).expect("a value");
                        assert!(
                            out.starts_with(head) && out.ends_with(tail),
                            "{form:?}: {line} -> {out}"
                        );
                        assert_eq!(out.contains("[REDACTED-"), hidden, "{form:?}: {line}");
                    }
                }
            }
        }
    }
    let line = r#"const s = '{"password": "ab\\"cd9x", "host": "db"}';"#;
    assert_eq!(
        read(line, ValueForm::Code),
        r#"const s = '{"password": "[REDACTED-PASSWORDASSIGNMENT]", "host": "db"}';"#
    );
}

/// What a match of any rule hides does not grow or shrink with the text that
/// follows it: a blank, a closing quote, a shell operator.
#[test]
fn the_text_after_a_match_of_every_rule_reads_as_written() {
    let mut rng = Lcg(0xa17e);
    let mut failures = Failures::default();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        for (sample, hidden) in one_line_samples(idx, &mut rng, 24) {
            for after in [
                " x",
                "||echo x",
                "&&echo x",
                " || echo x",
                "\" x",
                "' x",
                "\"},{\"a\":1",
            ] {
                // A quote that follows a quote is an escape in SQL.
                if after.starts_with('"') && sample.ends_with('"') {
                    continue;
                }
                let line = format!("{sample}{after}");
                if ranges(&line, ValueForm::Config) != hidden {
                    failures.add(&format!("{} {after:?}", pattern.name), || {
                        format!("{sample} -> {}", read(&line, ValueForm::Config))
                    });
                }
            }
        }
    }
    failures.assert_none();
}

/// A match of any rule between two lines of a text hides the same bytes when a
/// string holds the text and writes the line breaks, or tabs, as escapes.
#[test]
fn a_match_of_every_rule_after_an_escaped_blank_is_read_as_after_the_blank() {
    let mut rng = Lcg(0xb1a);
    let mut failures = Failures::default();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        for (sample, _) in one_line_samples(idx, &mut rng, 12) {
            for (blank, escape) in [("\n", "\\n"), ("\t", "\\t"), ("\r\n", "\\r\\n")] {
                let plain = format!("x{blank}{sample}{blank}y");
                let write = |text: &str, depth: usize| {
                    let mut text = text.replace(blank, escape).replace('"', "\\\"");
                    if depth == 2 {
                        text = text.replace('\\', "\\\\").replace('"', "\\\"");
                    }
                    text
                };
                for depth in [1, 2] {
                    let hidden = ranges(&plain, ValueForm::Config);
                    let want: Vec<String> = hidden
                        .iter()
                        .map(|range| write(&plain[range.clone()], depth))
                        .collect();
                    let line = format!("const s = \"{}\";", write(&plain, depth));
                    let got: Vec<&str> = ranges(&line, ValueForm::Config)
                        .into_iter()
                        .map(|range| &line[range])
                        .collect();
                    if got != want {
                        failures.add(&format!("{} {escape}", pattern.name), || {
                            format!("{line}\n   hides {got:?}\n   plain {want:?}")
                        });
                    }
                }
            }
        }
    }
    failures.assert_none();
}

/// A line break inside a match but outside its secret, as between a label and its
/// value (JSON printed with the value on the next line), reads the same when a
/// string holds the text and writes it as an escape.
#[test]
fn a_line_break_inside_a_match_of_every_rule_is_read_in_a_string_too() {
    let mut rng = Lcg(0x11b);
    let mut failures = Failures::default();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        for (sample, hidden) in one_line_samples(idx, &mut rng, 24) {
            for (at, _) in sample.match_indices(' ') {
                if hidden.iter().any(|range| range.contains(&at)) {
                    continue;
                }
                let plain = format!("{}\n{}", &sample[..at], &sample[at + 1..]);
                let secrets = |text: &str, escapes: &str| -> Vec<String> {
                    let read = |range: Range<usize>| text[range].replace(escapes, "\n");
                    ranges(text, ValueForm::Config)
                        .into_iter()
                        .map(read)
                        .collect()
                };
                let want = secrets(&plain, "\n");
                let held = escaped(&plain.replace('\n', "\u{1}"), '"').replace('\u{1}', "\\n");
                let got = secrets(&format!("const s = \"{held}\";"), "\\n");
                if got
                    != want
                        .iter()
                        .map(|value| escaped(value, '"'))
                        .collect::<Vec<_>>()
                {
                    failures.add(pattern.name, || {
                        format!("{held}\n   hides {got:?}\n   plain {want:?}")
                    });
                }
            }
        }
    }
    failures.assert_none();
}

/// A reader of one pattern that counts the bytes its searches step over: the
/// forward search of every position a scan starts from, to where no longer match
/// is possible.
struct Counted {
    dfa: DFA,
    cache: DfaCache,
}

impl Counted {
    fn of(idx: usize) -> Self {
        let source = regex_forms::ascii_source(PATTERNS[idx].regex);
        let dfa = DFA::builder()
            .configure(
                DFA::config()
                    .match_kind(MatchKind::LeftmostFirst)
                    .cache_capacity(16 << 20),
            )
            .syntax(regex_automata::util::syntax::Config::new().crlf(true))
            .build(&source)
            .expect(PATTERNS[idx].name);
        let cache = dfa.create_cache();
        Self { dfa, cache }
    }

    /// The bytes a search of `text` from `from` steps over.
    fn steps(&mut self, text: &str, from: usize, anchored: Anchored) -> usize {
        let config = start::Config::new()
            .anchored(anchored)
            .look_behind(from.checked_sub(1).map(|at| text.as_bytes()[at]));
        let mut state = self
            .dfa
            .start_state(&mut self.cache, &config)
            .expect("a start state");
        for (nth, &byte) in text.as_bytes()[from..].iter().enumerate() {
            state = self
                .dfa
                .next_state(&mut self.cache, state, byte)
                .expect("a state");
            if state.is_dead() {
                return nth + 1;
            }
        }
        text.len() - from
    }

    /// The bytes a whole scan of `text` steps over, given up past `most`.
    fn scan(&mut self, idx: usize, text: &str, most: usize) -> usize {
        let regex = ascii_pattern_regex(idx);
        let groups = Groups::of(regex);
        let mut captures = regex.create_captures();
        let mut steps = 0;
        scan::secrets(
            text,
            |from, anchored| {
                steps += self.steps(text, from, anchored);
                if steps > most {
                    return None;
                }
                regex.search_captures(&scan::input(text, from, anchored), &mut captures);
                groups.read(text, &captures, ValueForm::Config)
            },
            |_| {},
        );
        steps
    }
}

/// A line of twice as many matches of any rule costs about twice the work, and
/// each byte is read a few times at most, whatever stands between the matches.
#[test]
fn every_rule_reads_a_line_of_its_matches_in_linear_work() {
    const ITEMS: usize = 60;
    /// How many times a scan may step over one byte.
    const READS: usize = 20;
    let mut rng = Lcg(0x11ea);
    let mut failures = Failures::default();
    for (idx, pattern) in PATTERNS.iter().enumerate() {
        let mut counted = Counted::of(idx);
        for (sample, _) in one_line_samples(idx, &mut rng, 4) {
            for between in [",", "\",\"", " ", ";", "|", "\\n", "/", "&", ""] {
                let line = |items: usize| format!("{sample}{between}").repeat(items);
                let (one, two) = (line(ITEMS), line(2 * ITEMS));
                let most = READS * two.len();
                let (once, twice) = (counted.scan(idx, &one, most), counted.scan(idx, &two, most));
                if twice > most || twice > 2 * once + 2 * sample.len() + once / 4 {
                    failures.add(&format!("{} {between:?}", pattern.name), || {
                        format!("{once} then {twice} of {} bytes, {sample:?}", two.len())
                    });
                }
            }
        }
    }
    failures.assert_none();
}

/// Base64 of `bytes`, as Docker writes an `auth` field.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | u32::from(group.get(at).copied().unwrap_or(0))
        });
        for at in 0..4 {
            out.push(if at <= group.len() {
                char::from(ALPHABET[(bits >> (18 - 6 * at) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

/// The `auth` of a registry's entry is `user:password` in base64, wherever the
/// `:` falls; a value that decodes to no `:` is another setting.
#[test]
fn a_registry_auth_is_a_secret_only_when_it_decodes_to_a_user_and_a_password() {
    let entry = |key: &str, auth: &str| format!("{{\"{key}\": {{\"auth\": \"{auth}\"}}}}");
    for user in ["a", "ab", "fake", "robot$ci", "jörg"] {
        for password in [
            "x9z",
            "hunter2",
            "fake:9:fake",
            "p\u{e4}ssword-9",
            "0123456789abcdef",
        ] {
            let auth = base64(format!("{user}:{password}").as_bytes());
            for key in [
                "registry.example.com",
                "https://index.docker.io/v1/",
                "localhost:5000",
                "localhost",
            ] {
                let line = entry(key, &auth);
                for form in FORMS {
                    let out = read(&line, form);
                    assert_eq!(
                        out,
                        entry(key, "[REDACTED-DOCKERCONFIGAUTH]"),
                        "{form:?}: {user} {password}"
                    );
                }
            }
        }
    }
    let newline = base64(b"ci:hunter2xFake9\n");
    let line = entry("localhost", &newline);
    assert!(!read(&line, ValueForm::Code).contains(&newline));
    let colonless = base64(b"no colon in these bytes");
    let no_user = base64(b":hunter2xFake9");
    let no_password = base64(b"00000000-0000-0000-0000-000000000000:");
    let control = base64(b"a:b\x01c");
    let not_text = base64(b"a:b\xff\xfec");
    for value in [
        "certificates",
        "anonymousAccessNone",
        "bearerTokenOnly1",
        "kerberos",
        "oauth2ClientCredentials+",
        "Override",
        "none",
        colonless.as_str(),
        no_user.as_str(),
        no_password.as_str(),
        control.as_str(),
        not_text.as_str(),
    ] {
        let line = entry("api.example.com", value);
        for form in FORMS {
            assert_eq!(read(&line, form), line, "{form:?}");
        }
    }
}

/// The literal default in a URL's password is hidden as an assigned one is; a
/// placeholder, a lookup and a plain variable read as written.
#[test]
fn a_literal_default_in_a_url_password_is_hidden() {
    for scheme in [
        "mongodb",
        "redis",
        "postgresql",
        "postgres",
        "mysql",
        "amqp",
        "https",
        "jdbc:mysql",
        "bolt",
    ] {
        let url = |password: &str| format!("url: {scheme}://app:{password}@db.local:7687/app");
        for (password, kept) in [
            ("${DB_PASS:-hunter2xFake9}", "${DB_PASS:-"),
            ("${DB_PASS:hunter2xFake9}", "${DB_PASS:"),
            ("${A}hunter2xFake9", ""),
            ("${A:-prod}-hunter2xFake9", ""),
            ("hunter2xFake9${A}", ""),
            (
                "${process.env.PW || \"hunter2xFake9\"}",
                "${process.env.PW || \"",
            ),
            ("${cfg.pw ?? 'hunter2xFake9'}", "${cfg.pw ?? '"),
        ] {
            for form in FORMS {
                let out = read(&url(password), form);
                assert!(!out.contains(FAKE), "{form:?}: {out}");
                assert!(
                    out.starts_with(&url(kept)[..url(kept).len() - "@db.local:7687/app".len()])
                );
                assert!(out.ends_with("@db.local:7687/app"), "{form:?}: {out}");
            }
        }
        for password in [
            "${DB_PASS}",
            "${DB_PASS:-}",
            "${DB_PASS:-changeme}",
            "${env:DB_PASS}",
        ] {
            for form in FORMS {
                assert_eq!(read(&url(password), form), url(password), "{form:?}");
            }
        }
    }
}

/// A URL that ends its literal names no user: what follows it up to the next `@`
/// is other text.
#[test]
fn the_text_between_a_url_and_the_next_at_sign_reads_as_written() {
    for line in [
        "{\"url\":\"https://docs.example.com\",\"email\":\"team@example.com\"}",
        "return r===\"https://api.example.com\"?n:`${n}@${r}`",
        "const u=`https://api.example.com`,v=x?y:`z@1`",
    ] {
        for form in FORMS {
            assert_eq!(read(line, form), line, "{form:?}");
            let held = format!("const s = \"{}\";", escaped(line, '"'));
            assert_eq!(read(&held, form), held, "{form:?}");
        }
    }
}
