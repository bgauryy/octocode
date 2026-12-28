//! What structureSearch reads and what it withholds: code shape matches a
//! file's text as written (the runtime masks its rows), and the path policy
//! withholds credential files (`.env`, private keys) from every operation,
//! named or walked. Every secret here is fake.

use super::*;

/// A fake GitHub token in a source file, and the same token in `.env` and
/// in a private key file beside it.
fn written_and_withheld() -> (Fixture, String) {
    let root = Fixture::new();
    let token = format!("ghp_{}", "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Jh1Gf0EdCbA1234");
    root.write(
        "config.ts",
        format!("export const TOKEN = \"{token}\";\nexport function use() {{ call(TOKEN); }}\n"),
    );
    root.write(".env", format!("TOKEN=\"{token}\"\n"));
    root.write(
        "id_rsa",
        format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{token}\n-----END OPENSSH PRIVATE KEY-----\n"
        ),
    );
    (root, token)
}

/// A file the policy does not withhold is read as written: match rows,
/// captures and symbols carry the secret the runtime then masks.
#[test]
fn a_secret_in_a_readable_file_is_returned_as_written() {
    let (root, token) = written_and_withheld();
    let file = root.0.join("config.ts");
    for row in [
        json!({"operation":"match","path":file,"rule":{"kind":"string"}}),
        json!({"operation":"match","path":file,"rule":{"pattern":"export const $N = $V"},"includeCaptures":true}),
        json!({"operation":"match","path":root.0,"parser":"typescript","rule":{"kind":"string"},"includeHidden":true}),
    ] {
        let out = run(&root.0, row.clone()).expect("match");
        assert!(out.to_string().contains(&token), "{row}: {out}");
    }
    let symbols = run(&root.0, json!({"operation":"symbols","path":file})).expect("symbols");
    assert_eq!(symbols["path"], "config.ts", "{symbols}");
    assert_eq!(symbols["symbols"][0]["symbolName"], "TOKEN", "{symbols}");
}

/// `.env` and a private key file are refused by name in every operation,
/// and a walk with `includeHidden` neither reads nor names them.
#[test]
fn the_path_policy_withholds_credential_files_from_every_operation() {
    let (root, token) = written_and_withheld();
    let (paths, _) = simple_policy(&root.0);
    for name in [".env", "id_rsa"] {
        let file = root.0.join(name);
        for row in [
            json!({"operation":"match","path":file,"parser":"typescript","rule":{"kind":"string"}}),
            json!({"operation":"symbols","path":file}),
            json!({"operation":"syntaxTree","path":file,"parser":"typescript"}),
        ] {
            let error = execute_row(row.clone(), &paths, &NeverCancel).expect_err("withheld");
            assert_eq!(error.code, ErrorCode::PathPolicyDenied, "{row}: {error:?}");
            assert!(!format!("{error:?}").contains(&token), "{row}: {error:?}");
        }
    }
    for row in [
        json!({"operation":"match","path":root.0,"parser":"typescript","rule":{"kind":"string"},"includeHidden":true}),
        json!({"operation":"symbols","path":root.0,"includeHidden":true}),
    ] {
        let out = execute_row(row.clone(), &paths, &NeverCancel).expect("walk");
        for withheld in [".env", "id_rsa"] {
            checks::assert_absent(&out, withheld);
        }
    }
}
