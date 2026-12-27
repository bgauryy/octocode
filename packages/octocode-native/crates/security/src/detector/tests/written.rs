//! A labelled credential written as a formatted string or over several lines.
//! Fake values only.

use super::*;

fn read(text: &str, form: ValueForm) -> String {
    replaced(text, &secret_spans_in(text, form))
}

/// `text` hides each of `secrets`, read as `form`.
fn hides(text: &str, secrets: &[&str], form: ValueForm) {
    let shown = read(text, form);
    for secret in secrets {
        assert!(
            !shown.contains(secret),
            "{text:?} shows {secret}: {shown:?}"
        );
    }
    assert!(shown.contains("[REDACTED-"), "{text:?}: {shown:?}");
}

/// `text` reads as written in code and in a config file.
fn untouched(text: &str) {
    for form in [ValueForm::Code, ValueForm::Config] {
        assert_eq!(read(text, form), text, "{form:?}");
    }
}

/// A formatted string that interpolates nothing is a literal.
#[test]
fn a_formatted_string_that_interpolates_nothing_is_a_value() {
    for text in [
        r#"password = f"hunter2abc""#,
        r"DB_PASSWORD: str = f'hunter2abc'",
        r#"client_secret = rf"hunter2abc""#,
        r#"var password = $"hunter2abc";"#,
        r#"string ApiKey = $@"hunter2abc";"#,
        r#"val secret = s"hunter2abc""#,
        r#"password = f"""hunter2abc""""#,
        r#"{"source": "password = f\"hunter2abc\""}"#,
    ] {
        for form in [ValueForm::Code, ValueForm::Config] {
            hides(text, &["hunter2abc"], form);
        }
    }
}

/// One that interpolates is built when the program runs (a cache key, a test's
/// random value), and one that is a path, a placeholder or words writes no
/// secret.
#[test]
fn a_formatted_string_built_at_run_time_reads_as_written() {
    for text in [
        r#"password = f"{password}""#,
        r#"api_key = f"{user}:{key}""#,
        r#"request_count_api_key = f"{user_id}::{minute}::request_count""#,
        r#"api_key = f"sk-test-{uuid4().hex}""#,
        r#"api_key = f"os.environ/{name}""#,
        r#"api_key = f"{config['api key']}""#,
        r#"api_key = f"{os.environ["API_KEY"]}""#,
        r#"token = f"hunter2abc""#,
        r#"secret = f"/run/secrets/db""#,
        r#"secret = f"/run/secrets/{name}""#,
        r#"secret = f"{root}/secrets/{name}""#,
        r#"secret = f"projects/{project}/secrets/{name}/versions/latest""#,
        r#"access_token = f"Bearer {token}""#,
        r#"var label = wide ? password : $"hunter2abc";"#,
        r#"password = f"changeme""#,
        r#"api_key = f"v{n}""#,
    ] {
        untouched(text);
    }
}

/// A literal that opens on its key's line and is written on the next ones is
/// hidden to its end, its lines kept.
#[test]
fn a_literal_that_spans_lines_is_hidden_to_its_end() {
    for text in [
        "PASSWORD = \"\"\"\nhunter2abc\n\"\"\"\nNEXT = 1\n",
        "PASSWORD = '''\\\n  hunter2abc\n  '''\nNEXT = 1\n",
        "client_secret = \"\"\"\r\nhunter2abc\r\n\"\"\"\r\nNEXT = 1\r\n",
        "const apiKey = `\n  hunter2abc\n`;\nconst next = 1;\n",
        "secret = f\"\"\"\n    hunter2abc\n\"\"\"\n",
    ] {
        for form in [ValueForm::Code, ValueForm::Config] {
            hides(text, &["hunter2abc"], form);
        }
    }
    hides(
        "api_key = \"\"\"hunter2abc\nhunter3def\n  hunter4ghi\"\"\"\nnext = 1\n",
        &["hunter2abc", "hunter3def", "hunter4ghi"],
        ValueForm::Code,
    );
    let shown = redact(
        "password = \"\"\"\n  hunter2abc\n  hunter3def\n\"\"\"\nnext = 1\n",
        ValueForm::Code,
    )
    .expect("a secret");
    assert_eq!(
        shown.sanitized,
        "password = \"\"\"\n  [REDACTED-SPANNINGCREDENTIAL]\n  \n\"\"\"\nnext = 1\n"
    );
}

/// Prose, a template and a placeholder between such quotes hold no secret.
#[test]
fn a_spanning_literal_of_words_or_a_template_reads_as_written() {
    for text in [
        "password = \"\"\"\nAsk your administrator.\n\"\"\"\n",
        "password = \"\"\"\n${DB_PASSWORD}\n\"\"\"\n",
        "const secret = `\n  ${value}\n`;\n",
        "const secret = `\n  {{value}}\n`;\n",
        "const password = `\n  <div>\n    the field\n  </div>\n`;\n",
        "description = \"\"\"\nhunter2abc\n\"\"\"\n",
        // Two literals, each its own.
        "password = ``;\nhunter2abc\n``",
    ] {
        untouched(text);
    }
}

/// A YAML block scalar writes its value on the lines under its key. As a bare
/// value it is one only in a config file, and it ends where the block does.
#[test]
fn a_yaml_block_is_a_value_in_a_config_file() {
    for text in [
        "password: |\n  hunter2abc\nuser: admin\n",
        "password: >-\n  hunter2abc\n",
        "  api_key: |2+ # wrapped\r\n    hunter2abc\r\n  user: admin\r\n",
        "\"client_secret\": |\n\n  hunter2abc\n",
        "- password: |\n    hunter2abc",
        "+  password: |\n+    hunter2abc\n+  user: admin\n",
    ] {
        hides(text, &["hunter2abc"], ValueForm::Config);
        assert_eq!(read(text, ValueForm::Code), text);
    }
    let shown = redact(
        "stringData:\n  password: |\n    hunter2abc\n    hunter3def\n  username: admin\n  nested:\n    key: value\n",
        ValueForm::Config,
    )
    .expect("a secret");
    assert_eq!(
        shown.sanitized,
        "stringData:\n  password: |\n    [REDACTED-SPANNINGCREDENTIAL]\n    \n  username: admin\n  nested:\n    key: value\n"
    );
}

/// A block that holds a template, a placeholder or words holds no secret, and
/// an empty one takes no line that follows it.
#[test]
fn a_yaml_block_of_words_or_a_template_reads_as_written() {
    for text in [
        "password: |\n  {{ .Values.password }}\n",
        "password: |\n  {{password}}\n",
        "password: |\n  ${DB_PASSWORD}\n",
        "password: |\n  <your-password>\n",
        "secret: |\n  Ask your administrator.\n",
        "description: |\n  hunter2abc\n",
        "password: |\nusername: admin\n",
        "secret: |\n  nested:\n    key: value\n",
    ] {
        untouched(text);
    }
}

/// The `Basic` scheme and its credential share a line: an identifier on the next
/// line, after a comment that ends in the word, is code, not a credential.
#[test]
fn a_basic_scheme_takes_only_a_credential_on_its_own_line() {
    untouched("    // Basic\n    targetOptionDeclaration,\n");
    hides(
        "Authorization: Basic YWFhYTphYWFhYWFhYWFhYWFhYQ\n",
        &["YWFhYTphYWFhYWFhYWFhYWFhYQ"],
        ValueForm::Config,
    );
}
