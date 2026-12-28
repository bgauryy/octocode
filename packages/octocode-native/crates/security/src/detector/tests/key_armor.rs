//! A private-key armor hides only a body shaped as key lines: code between
//! two armor literals is no body.

use super::*;

fn read(text: &str) -> String {
    replaced(text, &secret_spans_in(text, ValueForm::Config))
}

const BODY: &str = "MIIEpQIBAAKCAQEAunterminatedKeyBodyAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[test]
fn armor_literals_in_two_statements_enclose_no_key() {
    let text = "const A = \"-----BEGIN RSA PRIVATE KEY-----\";\nconst FOOTER = \"-----END RSA PRIVATE KEY-----\";\n";
    assert_eq!(read(text), text);
    let wide = "a = \"-----BEGIN RSA PRIVATE KEY-----\"; b = c(\"x\"); d = \"-----END RSA PRIVATE KEY-----\";\n";
    assert_eq!(read(wide), wide);
    let open = "const A = \"-----BEGIN OPENSSH PRIVATE KEY-----\";\nconst x = 1;\nconst B = \"-----END OPENSSH PRIVATE KEY-----\";\n";
    assert_eq!(read(open), open);
}

#[test]
fn every_key_form_keeps_its_body_hidden() {
    let forms = [
        format!("-----BEGIN RSA PRIVATE KEY-----\n{BODY}\n{BODY}\n-----END RSA PRIVATE KEY-----\n"),
        format!(
            "k = \"-----BEGIN RSA PRIVATE KEY-----\\n{BODY}\\n-----END RSA PRIVATE KEY-----\\n\"\n"
        ),
        format!(
            "k = \"-----BEGIN RSA PRIVATE KEY-----\\n\" +\n  \"{BODY}\\n\" +\n  \"-----END RSA PRIVATE KEY-----\";\n"
        ),
        format!("# -----BEGIN RSA PRIVATE KEY-----\n# {BODY}\n# -----END RSA PRIVATE KEY-----\n"),
        format!("-----BEGIN RSA PRIVATE KEY----- {BODY} {BODY} -----END RSA PRIVATE KEY-----\n"),
        format!(
            "-----BEGIN RSA PRIVATE KEY-----\r\nProc-Type: 4,ENCRYPTED\r\n\r\n{BODY}\r\n-----END RSA PRIVATE KEY-----\r\n"
        ),
        format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{BODY}\n-----END OPENSSH PRIVATE KEY-----\n"),
        format!(
            "-----BEGIN PGP SECRET KEY BLOCK-----\nVersion: x\n\n{BODY}\n=abcd\n-----END PGP SECRET KEY BLOCK-----\n"
        ),
        format!("---- BEGIN SSH2 PRIVATE KEY ----\n{BODY}\n---- END SSH2 PRIVATE KEY ----\n"),
        format!("-----BEGIN PRIVATE KEY-----\\n{BODY}\\n-----END PRIVATE KEY-----\\n"),
    ];
    for form in forms {
        let out = read(&form);
        assert!(!out.contains(&BODY[8..40]), "{form} -> {out}");
        assert!(out.contains("[REDACTED-"), "{form} -> {out}");
        assert!(out.contains("BEGIN"), "{out}");
    }
}

/// A key in a string that holds its file on one line hides exactly what the file
/// does: the body, with the armor, its header lines and every escape around it
/// as written.
#[test]
fn an_armored_key_held_in_a_string_hides_exactly_what_its_file_hides() {
    let headers = [
        "",
        "Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,3E1714DE130BC5E8\n\n",
        "Version: GnuPG v1.4.10 (GNU/Linux)\nComment: of \"fake\" keys\n\n",
        "Comment: fake\n",
        "\n",
    ];
    for name in [
        "RSA PRIVATE KEY",
        "EC PRIVATE KEY",
        "ENCRYPTED PRIVATE KEY",
        "PRIVATE KEY",
        "OPENSSH PRIVATE KEY",
        "PGP PRIVATE KEY BLOCK",
        "PGP SECRET KEY BLOCK",
        "SSH2 PRIVATE KEY",
    ] {
        for header in headers {
            for line in ["\n", "\r\n"] {
                let file = format!(
                    "-----BEGIN {name}-----\n{header}{BODY}\n{BODY}\nAb3=\n-----END {name}-----\n"
                )
                .replace('\n', line);
                let hidden = read(&file);
                assert!(!hidden.contains(&BODY[8..40]), "{hidden}");
                assert!(hidden.contains(&header.replace('\n', line)), "{hidden}");
                // A file keeps its line breaks, a string on one line has none.
                let body = format!("{BODY}{line}{BODY}{line}Ab3=");
                let placeholder = read(&file.replacen(&body, BODY, 1));
                for depth in 1..=2 {
                    let write = |text: &str| {
                        (0..depth).fold(text.to_owned(), |text, _| {
                            text.replace('\\', "\\\\")
                                .replace('"', "\\\"")
                                .replace('\n', "\\n")
                                .replace('\r', "\\r")
                        })
                    };
                    let held = format!("k = \"{}\";", write(&file));
                    let expected = format!("k = \"{}\";", write(&placeholder));
                    assert_eq!(read(&held), expected, "{name} {header:?} {line:?}");
                }
            }
        }
    }
}

/// The other files of several lines: a string hides what the file hides, with
/// the line breaks inside the secret as it writes them.
#[test]
fn a_file_of_several_lines_held_in_a_string_hides_what_it_hides_alone() {
    let opaque = "fakeRefresh9.Opaque-Value_0123456789";
    let openssh = format!("b3BlbnNzaC1rZXktdjEA{}", "Ab9+".repeat(12));
    for (file, secret) in [
        (
            format!(
                "PuTTY-User-Key-File-3: ssh-ed25519\nPublic-Lines: 1\n{BODY}\nPrivate-Lines: 2\n{}\n{}\nPrivate-MAC: {}\n",
                "Cd3=".repeat(16),
                "Ef5=".repeat(8),
                "ab12".repeat(16)
            ),
            vec!["Cd3=".repeat(16), "Ef5=".repeat(8), "ab12".repeat(16)],
        ),
        (
            format!(
                "users:\n- user:\n    auth-provider:\n      config:\n        client-id: x\n\n        id-token: {opaque}\n        refresh-token: {opaque}2\n      name: oidc\n"
            ),
            vec![opaque.to_owned()],
        ),
        (
            format!("untrusted comment: minisign encrypted secret key\n{BODY}==\n"),
            vec![BODY.to_owned()],
        ),
        (
            format!("{openssh}\n{BODY}\n"),
            vec![openssh.clone(), BODY.to_owned()],
        ),
    ] {
        for line in ["\n", "\r\n"] {
            let file = file.replace('\n', line);
            let shown = |text: &str| {
                let escapes = ["\\\\r", "\\\\n", "\\r", "\\n", "\r", "\n", " "];
                let mut text = text.to_owned();
                for escape in escapes {
                    text = text.replace(escape, "");
                }
                text
            };
            let hidden = read(&file);
            for secret in &secret {
                assert!(!hidden.contains(secret.as_str()), "{hidden}");
            }
            for depth in 1..=2 {
                let held = (0..depth).fold(file.clone(), |text, _| {
                    text.replace('\\', "\\\\")
                        .replace('\n', "\\n")
                        .replace('\r', "\\r")
                });
                let out = read(&format!("\"{held}\""));
                assert_eq!(shown(&out), format!("\"{}\"", shown(&hidden)), "{line:?}");
            }
        }
    }
}
