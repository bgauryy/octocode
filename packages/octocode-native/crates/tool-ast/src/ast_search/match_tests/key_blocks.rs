//! Rows cut from private-key blocks and keyed secrets: structureSearch
//! matches and shows a source as written (its path policy decides which
//! files it reads; no text of a file it reads is withheld). Every key here
//! is fake.

use super::*;

fn key_file() -> (String, Vec<String>) {
    let body = (0..4)
        .map(|at| format!("{at}Qx7Zk2Vb9Ls4Tm6Yp1Wn8Rd3Hc5Gj0Fa7Eu2Si9Oq4Lk6Xv1Bz3Nm8Pt5Dy{at}"))
        .collect::<Vec<_>>();
    let mut lines = vec!["const k = \"-----BEGIN RSA PRIVATE KEY-----\\n\" +".to_owned()];
    lines.extend(body.iter().map(|line| format!("  \"{line}\\n\" +")));
    lines.push("  \"-----END RSA PRIVATE KEY-----\";".to_owned());
    lines.push("const other = \"plain text\";".to_owned());
    (format!("{}\n", lines.join("\n")), body)
}

#[test]
fn every_row_and_capture_shows_a_key_block_as_written() {
    let (text, body) = key_file();
    let root = Fixture::new();
    let path = root.write("k.js", text);
    let rows = [
        json!({"operation":"match","path":path,"rule":{"kind":"string"}}),
        json!({"operation":"match","path":path,"rule":{"kind":"string"},"includeCaptures":true}),
        json!({"operation":"match","path":path,"rule":{"pattern":"$A + $B"},"includeCaptures":true}),
        json!({"operation":"match","path":root.0,"parser":"javascript","rule":{"kind":"string"}}),
    ];
    for row in rows {
        let out = run(&root.0, row.clone()).expect("match");
        let shown = out.to_string();
        // Each line of the block is a string of the source: matched and
        // shown as written.
        for line in &body {
            assert!(shown.contains(line.as_str()), "{row}: {shown}");
        }
    }
    let out = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"kind":"string"}}),
    )
    .expect("match");
    assert!(out.to_string().contains("plain text"), "{out}");
}

/// A key in a string parses as the string it is: a call after the key's
/// string is still found, and a capture of the key's call shows the key as
/// written.
#[test]
fn a_key_in_a_string_keeps_the_parse_and_every_match() {
    const BODY: &str = "MIIEpQIBAAKCAQEA7Yn8xK2vJ9qLmN3pQrStWzHvuy3fEWJr5musirUr5JYe5CMp";
    let root = Fixture::new();
    let path = root.write(
        "k.rs",
        format!(
            "fn t() {{\n    let a = f(1).expect(\"one\");\n    let out = split(\n        \"head\\n-----BEGIN RSA PRIVATE KEY-----\\n{BODY}\",\n        None,\n    )\n    .expect(\"after the key\");\n    let b = g(2).expect(\"three\");\n}}\n"
        ),
    );
    for row in [
        json!({"operation":"match","path":path,"rule":{"pattern":"$X.expect($Y)"}}),
        json!({"operation":"match","path":path,"rule":{"pattern":"$X.expect($Y)"},"includeCaptures":true}),
        json!({"operation":"match","path":path,"rule":{"pattern":"$X.expect($Y)"},"view":"countMatches"}),
    ] {
        let out = run(&root.0, row.clone()).expect("match");
        let shown = out.to_string();
        assert!(shown.contains("\"matchCount\":3"), "{row}: {shown}");
        if row["includeCaptures"] == true {
            assert!(shown.contains(BODY), "{row}: the key as written: {shown}");
        }
    }
}

/// A body written after a BEGIN armor on the line of a format string
/// (`"…KEY-----\n{body}\n");`, a test that builds a key file, or the key
/// itself) parses as written: every call after it is still found, and the
/// key's call shows the key.
#[test]
fn a_key_after_an_armor_in_a_string_keeps_every_later_match() {
    const BODY: &str = "MIIEpQIBAAKCAQEAunterminatedKeyBodyAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let root = Fixture::new();
    let path = root.write(
        "k.rs",
        format!(
            "fn t() {{\n    let file = format!(\"ok\\n-----BEGIN OPENSSH PRIVATE KEY-----\\n{{body}}\\n\");\n    let a = file.clone();\n    let b = a.clone();\n}}\n\nfn u() {{\n    let key = f(\"-----BEGIN OPENSSH PRIVATE KEY-----\\n{BODY}\\n\");\n    let c = key.clone();\n}}\n"
        ),
    );
    for row in [
        json!({"operation":"match","path":path,"rule":{"pattern":"$X.clone()"}}),
        json!({"operation":"match","path":path,"rule":{"pattern":"$X.clone()"},"view":"countMatches"}),
        json!({"operation":"match","path":root.0,"parser":"rust","rule":{"pattern":"$X.clone()"}}),
    ] {
        let out = run(&root.0, row.clone()).expect("match");
        let shown = out.to_string();
        assert!(shown.contains("\"matchCount\":3"), "{row}: {shown}");
    }
    let out = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"pattern":"f($K)"},"includeCaptures":true}),
    )
    .expect("match");
    assert!(out.to_string().contains(BODY), "the key as written: {out}");
}

/// Two keys on one line with code between them parse as the strings they
/// are: no recovered parse, every call found, and the keys shown as written.
#[test]
fn two_keys_on_one_line_parse_as_written() {
    const BODY: &str = "MIIEpQIBAAKCAQEA7Yn8xK2vJ9qLmN3pQrStWzHvuy3fEWJr5musirUr5JYe5CMp";
    let root = Fixture::new();
    let path = root.write(
        "k.js",
        format!(
            "const k = [\n  \"-----BEGIN RSA PRIVATE KEY-----\",\n  \"{BODY}\", '{BODY}',\n  \"-----END RSA PRIVATE KEY-----\"];\nf(1);\ng(2);\n"
        ),
    );
    let out = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"pattern":"$F($A)"},"includeCaptures":true}),
    )
    .expect("match");
    assert_ne!(out["isPartial"], json!(true), "{out}");
    assert!(
        !out.to_string().contains("parseRecovered"),
        "a key string parses: {out}"
    );
    assert_eq!(out["matchCount"], json!(2), "f(1) and g(2): {out}");
    let strings = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"kind":"string"}}),
    )
    .expect("match");
    assert!(
        strings.to_string().contains(BODY),
        "the keys as written: {strings}"
    );
}

/// A file with no key keeps its rows as they are.
#[test]
fn a_file_with_no_key_block_is_not_touched() {
    let root = Fixture::new();
    let path = root.write(
        "a.js",
        "const a = \"MIIEpQIBAAKCAQEAplainBase64LookingStringValue00\";\n",
    );
    let out = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"kind":"string"}}),
    )
    .expect("match");
    assert!(
        out.to_string().contains("plainBase64LookingStringValue00"),
        "{out}"
    );
}

/// A string cut from a keyed secret is shown as written, as the other
/// members are.
#[test]
fn a_keyed_secret_cut_from_its_line_is_shown_as_written() {
    let scalar = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    let public = "Public0Coordinate9Stays8Readable7Always6Ab";
    let root = Fixture::new();
    let path = root.write(
        "k.ts",
        format!(
            "export const k = {{\n  region: \"eu\",\n  x: \"{public}\",\n  aws_secret_access_key: \"{scalar}\",\n}};\n"
        ),
    );
    let out = run(
        &root.0,
        json!({"operation":"match","path":path,"rule":{"kind":"string"}}),
    )
    .expect("match");
    let shown = out.to_string();
    assert!(shown.contains(scalar), "{shown}");
    assert!(shown.contains(public), "{shown}");
}
