use super::*;
use octocode_test_support::json_fixture;
use serde_json::json;

/// `value` through the output gate, emails masked when `emails`.
fn seal(value: Value, emails: bool) -> Value {
    if !emails {
        return Sanitized::sealed(value).into_value();
    }
    ContentSecurity::new()
        .seal_output(value, emails, || Ok::<_, std::convert::Infallible>(()))
        .unwrap_or_else(|never| match never {})
        .into_value()
}

#[test]
fn sanitizer_preserves_non_secret_next_query_and_location() {
    // A benign, non-secret-shaped string passes through unchanged — the
    // continuation stays executable and the location is untouched.
    let mut value = json_fixture(
        r#"{
            "content": "token ghp_secretvalue12",
            "next": {
                "nextPage": {
                    "tool": "localFetch",
                    "query": {
                        "queries": [{"path": "/repo/ghp_secretvalue12.rs", "offset": 2}]
                    },
                    "confidence": "exact"
                }
            },
            "location": {"path": "/tmp/ghp_secretvalue12/repo"}
        }"#,
    );
    value = seal(value, false);
    assert_eq!(
        value.pointer("/next/nextPage/query/queries/0/path"),
        Some(&json!("/repo/ghp_secretvalue12.rs"))
    );
    assert_eq!(
        value.pointer("/location/path"),
        Some(&json!("/tmp/ghp_secretvalue12/repo"))
    );
    // The executable tool identifier survives verbatim.
    assert_eq!(
        value.pointer("/next/nextPage/query/queries/0/offset"),
        Some(&json!(2))
    );
}

/// UUIDs are masked only when asked, apart from emails: each switch
/// masks its own kind, wherever a leaf holds one.
#[test]
fn uuid_and_email_masking_are_opt_in_and_independent() {
    const ID: &str = "123e4567-e89b-12d3-a456-426614174000";
    let row = || json!({"id": ID, "author": "dev@example.com", "text": format!("run {ID} by dev@example.com")});
    let seal = |pii: crate::security::Pii| {
        ContentSecurity::new()
            .seal_judged(
                row(),
                &JudgedLeaves::default(),
                &Admitted::default(),
                pii,
                || Ok::<_, std::convert::Infallible>(()),
            )
            .unwrap_or_else(|never| match never {})
            .into_value()
    };
    assert_eq!(seal(crate::security::Pii::default()), row());
    let uuids = seal(crate::security::Pii {
        emails: false,
        uuids: true,
    });
    assert_eq!(uuids["id"], "[REDACTED-UUID]");
    assert_eq!(uuids["author"], "dev@example.com");
    assert_eq!(uuids["text"], "run [REDACTED-UUID] by dev@example.com");
    let both = seal(crate::security::Pii {
        emails: true,
        uuids: true,
    });
    assert_eq!(both["text"], "run [REDACTED-UUID] by [REDACTED-EMAIL]");
}

#[test]
fn email_redaction_is_opt_in_and_masks_commit_authors() {
    let commit_row = || {
        json_fixture(
            r#"{
                "commits": [
                    {
                        "sha": "abc123",
                        "author": {"name": "Dev One", "email": "dev.one+git@example.co.uk"},
                        "message": "fix: reported by user@example.com"
                    }
                ]
            }"#,
        )
    };
    // Default path (no opt-in): emails pass through unchanged.
    let mut untouched = commit_row();
    untouched = seal(untouched, false);
    assert_eq!(untouched, commit_row(), "default output must be unchanged");
    // Opt-in path: every email leaf is masked, structure preserved.
    let mut redacted = commit_row();
    redacted = seal(redacted, true);
    assert_eq!(
        redacted.pointer("/commits/0/author/email"),
        Some(&json!("[REDACTED-EMAIL]"))
    );
    assert_eq!(
        redacted.pointer("/commits/0/message"),
        Some(&json!("fix: reported by [REDACTED-EMAIL]"))
    );
    assert_eq!(
        redacted.pointer("/commits/0/author/name"),
        Some(&json!("Dev One"))
    );
}

/// File text a tool returns beside its source-code `path`
/// is not re-redacted as YAML by the output net, while every credential in
/// it, and `password:` in config files, stay redacted.
#[test]
fn sanitizer_redacts_real_secret_in_next_query_and_location() {
    // A real GitHub token embedded in a continuation query or a location
    // leaf is now redacted — better to break the continuation than to leak.
    let token = format!("ghp_{}", "a".repeat(37));
    let mut value = json!({
        "next": {
            "nextPage": {
                "tool": "localFetch",
                "query": {"queries":[{"path": format!("/repo/{token}.rs")}]}
            }
        },
        "location": {"path": format!("/tmp/{token}/repo")}
    });
    value = seal(value, false);
    // Tool preserved so the call is still routable.
    assert_eq!(
        value.pointer("/next/nextPage/tool"),
        Some(&json!("localFetch"))
    );
    let query_path = value
        .pointer("/next/nextPage/query/queries/0/path")
        .and_then(Value::as_str)
        .expect("query path");
    assert!(!query_path.contains("ghp_"), "token leaked in query path");
    let local_path = value
        .pointer("/location/path")
        .and_then(Value::as_str)
        .expect("path");
    assert!(!local_path.contains("ghp_"), "token leaked in location");
}

/// Issued opaque handles remain executable; a known credential hidden in
/// continuation-shaped data is redacted just as it is anywhere else.
#[test]
fn continuation_state_cannot_exempt_a_known_credential() {
    use crate::response::cursor::issued;
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let handle = issued::format(&issued::encode(&[7; 16]), &issued::encode(&[9; 16]));
    let walk = |input: Value| json!({"kind": "continue", "tool": "localFetch", "input": input});
    let response = json!({
        "results": [{"index": 0, "data": {
            "path": "vendor/lib.min.js",
            "content": format!("const t = \"{token}\";"),
            "next": {
                "nextPage": walk(json!({"queries": [{
                    "path": format!("/repo/{token}.min.js"),
                    "snapshot": token,
                    "readProgress": {"unit": "bytes", "offset": 3},
                }]})),
                "quiet": {"kind": "continue", "tool": "clasify", "input": {"queries": [{"operation": "sections", "assessment": token}]}},
            },
            "related": [{"kind": "related", "tool": "localSearch", "input": {"queries": [{"path": "src", "matchString": token}]}}],
        }}],
        "next": walk(json!({"cursor": handle})),
    });
    assert!(
        ContentSecurity::new().sanitize_leaf(&token).is_some(),
        "the detector hides the state value"
    );
    let sealed = seal(response.clone(), false);
    for pointer in [
        "/results/0/data/next/nextPage/input/queries/0/readProgress",
        "/next/input/cursor",
    ] {
        assert_eq!(
            sealed.pointer(pointer),
            response.pointer(pointer),
            "{pointer}: {sealed}"
        );
    }
    for judged in [
        "/results/0/data/next/nextPage/input/queries/0/snapshot",
        "/results/0/data/next/quiet/input/queries/0/assessment",
        "/results/0/data/content",
        "/results/0/data/next/nextPage/input/queries/0/path",
        "/results/0/data/related/0/input/queries/0/matchString",
    ] {
        let text = sealed
            .pointer(judged)
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert!(
            !text.contains(&token) && text.contains("[REDACTED"),
            "{judged}: {sealed}"
        );
    }
}

/// The tool's own messages are not text of the row's file: they stay
/// out of the structured pass and are judged by the pathless net alone,
/// so the tool's wording about secrets reads as written while a
/// credential a message quotes (a provider's error, quoted where it was
/// built, [`crate::security::quoted`], or not) is hidden, as is a value
/// the content's redaction hid. `redacted` is set exactly where
/// the row's content holds a placeholder: a placeholder in a message
/// alone says nothing about the content.
#[test]
fn a_tools_own_messages_are_never_judged_as_file_text() {
    let wordings = [
        "The parser could not parse lines 5-6 of this file, where secret-shaped text was redacted, so this outline may miss declarations there.",
        "compact view: 177 of 184 bytes the content view serves for the selected lines, all pages (96.19%).",
        "Pass the password the server expects through ~/.octocode/.env; the token is never written to a file.",
    ];
    let secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let row = |content: String, quoted: &str| {
        let mut warnings: Vec<Value> = wordings.iter().map(|wording| json!(wording)).collect();
        if !quoted.is_empty() {
            warnings.push(json!(quoted));
        }
        json!({"index": 0, "data": {
            "path": "config/app.properties",
            "content": content,
            "warnings": warnings,
            "hints": wordings,
            "notices": wordings,
            "timedNotices": [{"text": wordings[0], "seconds": 1.0}],
        }, "meta": {"diagnostics": {"hints": wordings}}})
    };
    let envelope = json!({
        "results": [
            row("name=demo\n".into(), ""),
            row(format!("aws_secret_access_key={secret}\n"), &format!("the line `aws_secret_access_key={secret}` was read")),
            row(
                "name=demo\n".into(),
                &format!(
                    "GitHub said: {}",
                    crate::security::quoted(&format!("bad credentials {token}"))
                ),
            ),
        ],
        "warnings": wordings,
        "hints": wordings,
    });
    let before = crate::response::rows::placeholders_per_row(&envelope);
    let mut sealed = seal(envelope.clone(), false);
    crate::response::rows::warn_redacted_rows(&mut sealed, &before);
    for (index, wording) in wordings.iter().enumerate() {
        for at in ["/warnings", "/hints"]
            .into_iter()
            .map(str::to_owned)
            .chain((0..3).flat_map(|row| {
                ["warnings", "hints", "notices"]
                    .map(|key| format!("/results/{row}/data/{key}"))
                    .into_iter()
                    .chain([format!("/results/{row}/meta/diagnostics/hints")])
            }))
        {
            let pointer = format!("{at}/{index}");
            assert_eq!(
                sealed.pointer(&pointer),
                Some(&json!(wording)),
                "{pointer}: {sealed}"
            );
        }
    }
    let redaction_stated = |row: usize| sealed["results"][row]["data"]["redacted"] == json!(true);
    for row in 0..3 {
        let content = sealed["results"][row]["data"]["content"]
            .as_str()
            .unwrap_or_default();
        assert_eq!(
            redaction_stated(row),
            content.contains("[REDACTED"),
            "row {row}: {sealed}"
        );
    }
    let text = sealed.to_string();
    assert!(!text.contains(secret) && !text.contains(&token), "{sealed}");
    // A message that quoted its outside text where it was built reads
    // the same after the gate: the backstop finds nothing more.
    let built = format!(
        "GitHub said: {}",
        crate::security::quoted(&format!("bad credentials {token}"))
    );
    let sealed = seal(json!({"hints": [built]}), false);
    assert_eq!(sealed["hints"][0], json!(built), "{sealed}");
}

const ARMOR: &str = "-----BEGIN RSA PRIVATE KEY-----";
/// A secret only its well-known key name makes one.
const AWS_SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

/// `value` sealed as the response to `rows`, which the input gate admits.
fn seal_for(rows: &[Value], value: Value, marks: &JudgedLeaves) -> Value {
    let rows: Vec<_> = rows
        .iter()
        .map(|row| crate::security::CheckedQuery::checked(row.clone()))
        .collect();
    ContentSecurity::new()
        .seal_judged(
            value,
            marks,
            &Admitted::of(&rows),
            crate::security::Pii::default(),
            || Ok::<_, std::convert::Infallible>(()),
        )
        .unwrap_or_else(|never| match never {})
        .into_value()
}

/// A request value the input gate admitted comes back as sent wherever
/// the response repeats it: a lead's input, an error that quotes it, a
/// hint. The same response to a call that did not send it hides it.
#[test]
fn an_admitted_request_value_is_echoed_as_sent() {
    for own in [
        ARMOR,
        "password: str",
        "token: Token",
        "api_key: str = None",
        "dispatchToken: string",
        "password:\\s*hunter2[",
    ] {
        let response = json!({
            "error": format!("invalidPattern: regex parse error in `{own}`: unclosed class"),
            "hints": [format!("No match for {own}; widen the path.")],
            "related": [{"tool": "localSearch", "input": {"path": "config/app.yaml", "matchString": own}}],
            "next": {"retry": {"tool": "localSearch", "query": {"queries": [{"matchString": own}]}}},
        });
        let row = json!({"path": "config/app.yaml", "matchString": own});
        assert_eq!(
            seal_for(
                std::slice::from_ref(&row),
                response.clone(),
                &JudgedLeaves::default()
            ),
            response,
            "{own}"
        );
    }
    // No request sent this: the gate judges it as any text. An armor
    // line holds no key, so no view hides it (D8), sent or not; a body
    // beside the armor is hidden either way.
    let response = json!({"related": [{"input": {"matchString": ARMOR}}]});
    let sealed = seal_for(
        &[json_fixture(r#"{"matchString": "other"}"#)],
        response.clone(),
        &JudgedLeaves::default(),
    );
    assert_eq!(sealed, response);
    assert_eq!(sealed, seal(response, false));
    let body = "MIIEowIBAAKCAQEAxyzMIIEowIBAAKCAQEAxyzMIIEowIBAAKCAQEAxyzMIIEowIB";
    let keyed = json!({"hit": format!("{ARMOR}\n{body}")});
    for sent in [ARMOR, "other"] {
        let sealed = seal_for(
            &[json!({"matchString": sent})],
            keyed.clone(),
            &JudgedLeaves::default(),
        );
        let hit = sealed["hit"].as_str().expect("hit");
        assert!(
            hit.starts_with(&format!("{ARMOR}\n")) && !hit.contains(body),
            "{sent}: {hit}"
        );
    }
}

/// Only the bytes the caller sent are left: text of a file in the same
/// leaf, a value the request value is only a part of, and every other
/// leaf are judged as before.
#[test]
fn text_around_an_admitted_request_value_is_still_judged() {
    let token = format!("ghp_{}", "a".repeat(36));
    let body = "MIIEowIBAAKCAQEAxyzMIIEowIBAAKCAQEAxyzMIIEowIBAAKCAQEAxyzMIIEowIB";
    let rows = [
        json!({"matchString": ARMOR, "path": "src"}),
        json_fixture(r#"{"matchString": "ghp_aaaa"}"#),
    ];
    let response = json!({
        "lead": format!("{ARMOR} was found beside {token}"),
        "window": format!("{ARMOR}\n{body}\n{body}"),
        "prefix": format!("ghp_aaaa is the start of {token}"),
        "files": [{"path": "config/app.yaml", "matches": [{"value": format!("aws_secret_access_key = {AWS_SECRET}")}]}],
    });
    let sealed = seal_for(&rows, response.clone(), &JudgedLeaves::default());
    let text = sealed.to_string();
    assert!(
        !text.contains(&token) && !text.contains(body) && !text.contains(AWS_SECRET),
        "{text}"
    );
    assert_eq!(
        sealed["lead"],
        json!(format!("{ARMOR} was found beside [REDACTED-GITHUBTOKENS]"))
    );
    // A key written on one line keeps nothing after its armor.
    let one_line = json!({"line": format!("{ARMOR} {body}")});
    let sealed_line = seal_for(&rows, one_line, &JudgedLeaves::default());
    assert!(!sealed_line.to_string().contains(body), "{sealed_line}");
    assert!(
        sealed["window"]
            .as_str()
            .expect("window")
            .starts_with(&format!("{ARMOR}\n")),
        "{sealed}"
    );
    assert!(
        sealed["prefix"]
            .as_str()
            .expect("prefix")
            .starts_with("ghp_aaaa is the start of [REDACTED"),
        "{sealed}"
    );
    // Every leaf that repeats no request value is what the gate alone makes it.
    let alone = seal(response, false);
    assert_eq!(sealed["files"], alone["files"]);
}

/// A value redacted in one leaf is redacted where a leaf about the same
/// source repeats it (a capture of that file), but not inside the request
/// value a lead repeats, not in a leaf of another source, which its own
/// rules judge, and not again in the leaf its own rules judged: one
/// placeholder per value, as a read of each source shows it.
#[test]
fn a_value_hidden_elsewhere_stays_in_the_echoed_request_value() {
    let asked = format!("{AWS_SECRET} login");
    let line = format!("aws_secret_access_key = {AWS_SECRET}\nname: {AWS_SECRET}");
    let rows = [json!({"matchString": asked})];
    let response = json!({
        "files": [
            {
                "path": "config/app.yaml",
                "matches": [{"value": line}],
                "capture": AWS_SECRET,
                "related": [{"input": {"matchString": asked}}],
            },
            {"path": "notes.txt", "matches": [{"value": AWS_SECRET}]},
        ],
    });
    let sealed = seal_for(&rows, response, &JudgedLeaves::default());
    let file = &sealed["files"][0];
    assert_eq!(file["related"][0]["input"]["matchString"], json!(asked));
    assert_eq!(
        file["capture"],
        json!("[REDACTED-AWSSECRETACCESSKEY]"),
        "{sealed}"
    );
    let read = ContentSecurity::new()
        .sanitize_leaf(&line)
        .expect("the read hides the key");
    assert_eq!(file["matches"][0]["value"], json!(read), "{sealed}");
    assert_eq!(
        sealed["files"][1]["matches"][0]["value"],
        json!(AWS_SECRET),
        "{sealed}"
    );
}

/// The gate refuses a credential, so no admitted text holds one: a
/// response can never be asked to echo it.
#[test]
fn a_refused_request_value_is_never_admitted_text() {
    let token = format!("ghp_{}", "a".repeat(36));
    for refused in [
        token.clone(),
        "postgres://admin:Tr0ub4dor3xK9zQ@db.internal:5432/app".to_owned(),
        format!("aws_secret_access_key = {AWS_SECRET}"),
    ] {
        let checked = ContentSecurity::new().check_input(
            json!({"matchString": refused}),
            crate::security::InputPolicy::Query,
        );
        assert!(checked.is_err(), "{refused}");
    }
    // Clasify evidence is redacted, not admitted: it is no request text.
    let evidence = format!("deploy with {token}");
    let row = ContentSecurity::new()
        .check_input(
            json!({"content": evidence, "background": "review"}),
            crate::security::InputPolicy::ClasifyEvidence {
                content_limit: 32_000,
            },
        )
        .expect("redacted in place");
    assert_eq!(
        Admitted::of([&row]),
        Admitted::of([&crate::security::CheckedQuery::checked(json_fixture(
            r#"{"background": "review"}"#
        ))])
    );
    // Credential-shaped path fields are admitted by the input gate so callers
    // can address files, but Admitted::of must never admit PATH_FIELDS or
    // credential-shaped strings so output redaction can never be undone.
    let path_row = ContentSecurity::new()
        .check_input(
            json!({"path": format!("deploy-{token}.txt")}),
            crate::security::InputPolicy::LocalQuery,
        )
        .expect("path field admitted");
    assert!(
        Admitted::of([&path_row]).is_empty(),
        "path fields must not enter Admitted"
    );
    let echoed = json!({"error": format!("failed to read deploy-{token}.txt")});
    let sealed = ContentSecurity::new()
        .seal_judged(
            echoed,
            &JudgedLeaves::default(),
            &Admitted::of([&path_row]),
            crate::security::Pii::default(),
            || Ok::<_, std::convert::Infallible>(()),
        )
        .unwrap_or_else(|never| match never {})
        .into_value();
    assert!(
        !sealed["error"].as_str().expect("error").contains(&token),
        "credential in path must stay redacted in output: {sealed}"
    );
}

/// A `name@version` spec is not an address: masking it would destroy the
/// manifest line or release tag a read was for.
#[test]
fn email_redaction_keeps_version_specs() {
    let security = ContentSecurity::new();
    let emails = crate::security::Pii {
        emails: true,
        uuids: false,
    };
    for spec in [
        "\"packageManager\": \"pnpm@12.23.0\"",
        "npm i lodash@4.17.20 yarn@4.9.1+sha512.ab12",
        "released create-vite@8.0.0-rc.1",
    ] {
        assert_eq!(security.redact_pii(spec, emails), None, "{spec}");
    }
    for address in [
        "a@b.io",
        "dev.one+git@sub.example.co.uk",
        "u@domain.xn--p1ai",
    ] {
        assert_eq!(
            security.redact_pii(&format!("by {address}."), emails),
            Some("by [REDACTED-EMAIL].".to_owned()),
            "{address}"
        );
    }
}

/// A response may contain content that happens to use continuation-shaped
/// keys. No string or object key can claim a redaction exemption by name.
#[test]
fn continuation_shaped_data_cannot_bypass_redaction() {
    let token = format!("ghp_{}", "A".repeat(36));
    for value in [
        json!({"next":{"tool":token,"query":{"path":"src"}}}),
        json!({"next":{token.clone():{"tool":"localFetch","query":{token.clone():token}}}}),
        json!({"nested":{"next":{"page":{"tool":token,"query":{"path":"src"}}}}}),
    ] {
        let shown = seal(value, false);
        assert!(!shown.to_string().contains(&token), "{shown}");
    }
}

/// `value` through the gate with `marks`, as the sealed envelope.
fn sealed_with(value: Value, marks: &JudgedLeaves, pii: crate::security::Pii) -> Sanitized {
    ContentSecurity::new()
        .seal_judged(value, marks, &Admitted::default(), pii, || {
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {})
}

/// A row served as written (structureSearch code shape, lspSearch) passes
/// the gate unchanged, a secret-shaped value included, and its envelope is
/// held in memory, never written to disk. A row beside it that carries no
/// mark is still judged, and an unmarked envelope is not held. The token
/// is fake.
#[test]
fn a_row_served_as_written_passes_unchanged_and_is_held() {
    let token = format!("ghp_{}", "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Jh1Gf0EdCbA1234");
    let row = json!({"files": [{"path": "src/config.ts", "matches": [{"line": 1, "value": format!("const TOKEN = \"{token}\";")}]}]});
    let response = json!({"results": [
        {"data": row.clone()},
        {"data": {"hints": [format!("unmarked {token}")]}},
    ]});
    let marks = JudgedLeaves::as_written().under("/results/0/data");
    let sealed = sealed_with(response, &marks, crate::security::Pii::default());
    assert!(sealed.held(), "a value served as written is never stored");
    let value = sealed.into_value();
    assert_eq!(value["results"][0]["data"], row, "{value}");
    let unmarked = value["results"][1]["data"]["hints"][0]
        .as_str()
        .expect("hint");
    assert!(
        !unmarked.contains(&token) && unmarked.contains("[REDACTED"),
        "{unmarked}"
    );
    let plain = sealed_with(
        json!({"results": [{"data": row.clone()}]}),
        &JudgedLeaves::default(),
        crate::security::Pii::default(),
    );
    assert!(!plain.held(), "{:?}", plain.into_value());
}

/// Personal data the caller asked masked is masked in a row served as
/// written too: the mark lifts the secret gate only.
#[test]
fn pii_masking_still_applies_to_a_row_served_as_written() {
    let row = json!({"value": "author: dev@example.com"});
    let pii = crate::security::Pii {
        emails: true,
        ..crate::security::Pii::default()
    };
    let value = sealed_with(
        json!({"results": [{"data": row}]}),
        &JudgedLeaves::as_written().under("/results/0/data"),
        pii,
    )
    .into_value();
    assert!(!value.to_string().contains("dev@example.com"), "{value}");
}

/// A row served as written that leaves the process for a provider (a
/// clasify source) drops its mark first ([`JudgedLeaves::for_egress`]): the
/// gate judges it as any text.
#[test]
fn a_row_served_as_written_is_judged_on_egress() {
    let token = format!("ghp_{}", "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Jh1Gf0EdCbA1234");
    let mut row = json!({"value": format!("const TOKEN = \"{token}\";")});
    let marks = JudgedLeaves::as_written()
        .for_egress(&mut row, &[])
        .under("/results/0/data");
    let sealed = sealed_with(
        json!({"results": [{"data": row}]}),
        &marks,
        crate::security::Pii::default(),
    );
    assert!(!sealed.held());
    let value = sealed.into_value();
    assert!(!value.to_string().contains(&token), "{value}");
}

/// A value secret only by its context (a credential's name beside it, the
/// lines of a key block) that a row served as written shows alone is
/// hidden on egress as the whole-source judgment of its file hides it, and
/// only there: the agent's own reply shows it, and the gate alone, judging
/// the fragment, would let it through.
#[test]
fn an_egress_hides_what_the_whole_source_judgment_of_its_file_hides() {
    use crate::security::JudgedText;
    let source = [
        "password = \"hunter2xyzQ\"",
        "PRIVATE_KEY = \"\"\"-----BEGIN RSA PRIVATE KEY-----",
        "MIIEowIBAAKCAQEAfakefakefakefakefakefakefakefakefakefakefakefake",
        "QmFzZTY0RmFrZUtleUxpbmVUd29Gb3JUZXN0aW5nT25seU5vdFJlYWxLZXlBQUFB",
        "-----END RSA PRIVATE KEY-----\"\"\"",
        "page_token = \"nextPage123\"",
        "",
    ]
    .join("\n");
    let security = ContentSecurity::new();
    let judged = JudgedText::judge(&source, std::path::Path::new("config.py"), &security);
    let hidden = [
        "hunter2xyzQ",
        "MIIEowIBAAKCAQEAfakefakefakefakefakefakefakefakefakefakefakefake",
        "QmFzZTY0RmFrZUtleUxpbmVUd29Gb3JUZXN0aW5nT25seU5vdFJlYWxLZXlBQUFB",
    ];
    for value in hidden {
        assert!(
            !judged.lines(1, 6).expect("read").contains(value),
            "a read hides {value}"
        );
    }
    // Rows as a code-shape match shows them: a capture alone, one line of
    // the key block, and a lookalike the read shows.
    let row = || {
        json!({"matches": [
            format!("1:\"{}\" (in 0)", hidden[0]),
            format!("3:{}", hidden[1]),
            format!("4:{}", hidden[2]),
            "6:\"nextPage123\" (in 2)",
        ]})
    };
    let seal = |row: Value, marks: JudgedLeaves| {
        sealed_with(
            json!({"results": [{"data": row}]}),
            &marks.under("/results/0/data"),
            crate::security::Pii::default(),
        )
        .into_value()
        .to_string()
    };
    let served = seal(row(), JudgedLeaves::as_written());
    let unjudged = seal(
        row(),
        JudgedLeaves::as_written().for_egress(&mut row(), &[]),
    );
    let mut egress_row = row();
    let marks =
        JudgedLeaves::as_written().for_egress(&mut egress_row, std::slice::from_ref(&judged));
    let egress = seal(egress_row, marks);
    for value in hidden {
        assert!(served.contains(value), "the agent's reply: {served}");
        assert!(!egress.contains(value), "egress: {egress}");
    }
    assert!(
        hidden.iter().any(|value| unjudged.contains(value)),
        "the gate alone misses a value only its context makes secret: {unjudged}"
    );
    assert!(egress.contains("nextPage123"), "{egress}");
}

/// An error row (`errorCode`) marked as served as written echoes the
/// caller's input, not a file's text: the gate judges it as any tool's
/// error row, and the envelope is not held. The token is fake.
#[test]
fn an_error_row_is_judged_though_marked_as_written() {
    let token = format!("ghp_{}", "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Jh1Gf0EdCbA1234");
    let row = json!({
        "errorCode": "notFound",
        "error": format!("Path does not exist: missing/{token}/a.ts"),
    });
    let sealed = sealed_with(
        json!({"results": [{"data": row}]}),
        &JudgedLeaves::as_written().under("/results/0/data"),
        crate::security::Pii::default(),
    );
    assert!(!sealed.held());
    let value = sealed.into_value();
    assert!(!value.to_string().contains(&token), "{value}");
    assert!(value.to_string().contains("[REDACTED"), "{value}");
}

/// A row served as written shows its source as written, and nothing else:
/// every path it names (its `path`, `root`, `workspaceRoot`, a file row's
/// `path`, a path entry, a folder group's key, a path inside a hit), every
/// call it continues or relates and every note it states is judged, as a
/// read's are, so a credential-shaped directory name in the caller's path
/// never passes as source. The token is fake.
#[test]
fn a_row_served_as_written_judges_every_path_call_and_note() {
    let token = format!("ghp_{}", "Fk9Zx9Lm2Vp4Kd8Rt7Yb6Nc3Fk9Zx9Lm2Vp4");
    let secret = format!(
        "const TOKEN = \"ghp_{}\";",
        "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Jh1Gf0EdCbA1234"
    );
    let dir = format!("{token}/src");
    let call =
        json!({"tool": "localFetch", "input": {"queries": [{"path": format!("{dir}/a.ts")}]}});
    let row = json!({
        "path": format!("{dir}/a.ts"),
        "root": format!("/tmp/{token}"),
        "workspaceRoot": dir,
        "files": [
            {"path": format!("{dir}/a.ts"), "declarations": ["1:constant TOKEN"], "matches": [
                format!("1:{secret} (in 0)"),
                {"line": 2, "value": secret, "path": format!("{dir}/b.ts"), "metavarRanges": {"A": [{"text": secret}]}},
            ]},
            format!("{dir}/c.ts"),
            {(format!("{dir}/")): ["d.ts (1)"]},
        ],
        "symbols": [format!("1:constant TOKEN = {secret}")],
        "nodes": [format!("0 program 1:1-2:1 {secret}")],
        "hover": {"path": format!("{dir}/b.ts"), "contents": {"kind": "markdown", "value": secret}},
        "diagnostics": [{"files": [format!("{dir}/e.ts")]}],
        "next": {"readDeclaration": call.clone()},
        "related": [call],
        "warnings": [format!("{dir}/a.ts was read twice")],
        "hints": [format!("narrow {dir}")],
    });
    let sealed = sealed_with(
        json!({"results": [{"data": row}]}),
        &JudgedLeaves::as_written().under("/results/0/data"),
        crate::security::Pii::default(),
    );
    assert!(
        sealed.held(),
        "a row with source as written is never stored"
    );
    let value = sealed.into_value();
    let data = &value["results"][0]["data"];
    assert!(
        !value.to_string().contains(&token),
        "a path's token reached the reply: {value}"
    );
    // The source the row shows stays as written, wherever the row shows it.
    for pointer in [
        "/files/0/matches/1/value",
        "/files/0/matches/1/metavarRanges/A/0/text",
        "/hover/contents/value",
    ] {
        assert_eq!(
            data.pointer(pointer),
            Some(&json!(secret)),
            "{pointer}: {data}"
        );
    }
    for (pointer, text) in [
        ("/files/0/matches/0", format!("1:{secret} (in 0)")),
        ("/symbols/0", format!("1:constant TOKEN = {secret}")),
        ("/nodes/0", format!("0 program 1:1-2:1 {secret}")),
    ] {
        assert_eq!(
            data.pointer(pointer),
            Some(&json!(text)),
            "{pointer}: {data}"
        );
    }
}
