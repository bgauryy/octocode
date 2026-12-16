//! A structureSearch code-shape or lspSearch source serves its rows as
//! written to the agent (docs/SECURITY.md "Source as written"), but what a
//! clasify row captures of it for the provider hides every value its file's
//! whole-source judgment hides, as a read of the file does: a value secret
//! only by its context (a credential's name beside it, the lines of a key
//! block) included, and lookalikes the read shows reach the provider.

use super::{clasify, noul, provider, sent};
use crate::support::Run as _;
use serde_json::{Value, json};

/// Fake values only: none is a live credential.
fn corpus() -> [(&'static str, String); 2] {
    [
        (
            "secrets.ts",
            [
                "export const password = \"hunter2xyzQ\";",
                "export const config = { api_key: \"k3yV4lue9QwErTy\", host: \"example.com\" };",
                "export const PRIVATE_KEY = `-----BEGIN RSA PRIVATE KEY-----",
                "MIIEowIBAAKCAQEAfakefakefakefakefakefakefakefakefakefakefakefake",
                "QmFzZTY0RmFrZUtleUxpbmVUd29Gb3JUZXN0aW5nT25seU5vdFJlYWxLZXlBQUFB",
                "-----END RSA PRIVATE KEY-----`;",
                "export const dbUrl = \"postgres://admin:S3cretPw0rdX@db.internal:5432/app\";",
                "export const secretKey = \"q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D\";",
                "export const clientSecret = \"Zx8Qw2Er5Ty7Ui9Op1As3Df6\";",
                "export const version = \"^9.0.2\";",
                "export const pageToken = \"nextPage123\";",
                "export const passwordHint = \"must be at least 8 characters\";",
                "",
            ]
            .join("\n"),
        ),
        (
            "config.py",
            [
                "password = \"hunter2xyzQ\"",
                "API_KEY = \"k3yV4lue9QwErTy\"",
                "DATABASE_URL = \"mysql://root:S3cretPw0rdX@localhost/db\"",
                "aws_secret_access_key = \"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\"",
                "page_token = \"nextPage123\"",
                "",
            ]
            .join("\n"),
        ),
    ]
}

/// Every planted value and every lookalike of [`corpus`].
const PLANTED: [&str; 12] = [
    "hunter2xyzQ",
    "k3yV4lue9QwErTy",
    "MIIEowIBAAKCAQEAfakefakefakefakefakefakefakefakefakefakefakefake",
    "QmFzZTY0RmFrZUtleUxpbmVUd29Gb3JUZXN0aW5nT25seU5vdFJlYWxLZXlBQUFB",
    "S3cretPw0rdX",
    "q8Zr2Lm5Xv9Tn4Bw7Kp1Hs3D",
    "Zx8Qw2Er5Ty7Ui9Op1As3Df6",
    "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "^9.0.2",
    "nextPage123",
    "must be at least 8 characters",
    "example.com",
];

#[tokio::test]
async fn a_source_served_as_written_reaches_the_provider_as_its_file_is_judged() {
    let workspace = crate::support::Workspace::new();
    let server = provider(1..).await;
    let runtime = crate::support::clasify_runtime(&workspace, &server, &[]);
    for (name, source) in corpus() {
        let path = workspace.write(name, &source);
        let read: Value = runtime
            .run(
                "read".into(),
                "localFetch".into(),
                json!({"queries":[{"path": path, "view": "content"}]}),
            )
            .await
            .expect("read")
            .structured_content
            .into_value();
        let view = read["results"][0]["data"]["content"]
            .as_str()
            .unwrap_or_else(|| panic!("no content: {read}"))
            .to_owned();
        let (hidden, shown): (Vec<&str>, Vec<&str>) = PLANTED
            .into_iter()
            .filter(|value| source.contains(value))
            .partition(|value| !view.contains(value));
        assert!(!hidden.is_empty(), "{name}: the read hides values: {view}");
        let assignment = if name.ends_with(".py") {
            "$N = $V"
        } else {
            "export const $N = $V"
        };
        for query in [
            json!({"operation":"match","path":path,"rule":{"kind":"string"},"includeCaptures":true}),
            json!({"operation":"match","path":path,"rule":{"pattern":assignment},"includeCaptures":true}),
            json!({"operation":"symbols","path":path}),
        ] {
            // The agent's own reply shows the source as written.
            let direct: Value = runtime
                .run(
                    "direct".into(),
                    "structureSearch".into(),
                    json!({"queries":[query.clone()]}),
                )
                .await
                .expect("direct")
                .structured_content
                .into_value();
            let before = sent(&server).await.len();
            let result = clasify(
                &runtime,
                vec![json!({
                    "operation":"evaluate",
                    "source":{"tool":"structureSearch","query":query},
                    "questions":{"a":noul("Does this part assign a value?")}
                })],
            )
            .await;
            let bodies = sent(&server).await;
            assert!(bodies.len() > before, "{name} {query}: {result}");
            let egress = bodies[before..]
                .iter()
                .map(Value::to_string)
                .collect::<String>();
            for value in &hidden {
                assert!(
                    !egress.contains(value),
                    "{name} {query}: the provider received {value:?}, which a read hides (the agent saw: {direct})"
                );
            }
            for value in shown
                .iter()
                .filter(|value| direct.to_string().contains(*value))
            {
                assert!(
                    egress.contains(value),
                    "{name} {query}: the provider lost {value:?}, which a read shows"
                );
            }
        }
    }
    runtime.close().await;
}

/// Rows over an allowed root outside the workspace (another allowed root, a
/// clone) name their files from the `root` they state: what clasify
/// captures of them for the provider still hides every value a read of the
/// file hides, as it does inside the workspace.
#[tokio::test]
async fn a_source_outside_the_workspace_reaches_the_provider_as_its_file_is_judged() {
    let workspace = crate::support::Workspace::new();
    let other = workspace
        .workspace
        .parent()
        .expect("fixture root")
        .join("other");
    let server = provider(1..).await;
    let runtime = crate::support::clasify_runtime(
        &workspace,
        &server,
        &[(
            "ALLOWED_PATHS",
            format!("{},{}", workspace.workspace.display(), other.display()),
        )],
    );
    for (name, source) in corpus() {
        // Each file alone in its own folder, and no file of that name in
        // the workspace: only the row's `root` locates it.
        let folder = other.join(name.replace('.', "_"));
        std::fs::create_dir_all(&folder).expect("folder");
        let path = folder.join(name);
        std::fs::write(&path, &source).expect("source");
        let read: Value = runtime
            .run(
                "read".into(),
                "localFetch".into(),
                json!({"queries":[{"path": path, "view": "content"}]}),
            )
            .await
            .expect("read")
            .structured_content
            .into_value();
        let view = read["results"][0]["data"]["content"]
            .as_str()
            .unwrap_or_else(|| panic!("no content: {read}"))
            .to_owned();
        let hidden: Vec<&str> = PLANTED
            .into_iter()
            .filter(|value| source.contains(value) && !view.contains(value))
            .collect();
        assert!(!hidden.is_empty(), "{name}: the read hides values: {view}");
        let assignment = if name.ends_with(".py") {
            "$N = $V"
        } else {
            "export const $N = $V"
        };
        for query in [
            json!({"operation":"match","path":folder,"rule":{"kind":"string"}}),
            json!({"operation":"match","path":folder,"rule":{"pattern":assignment},"includeCaptures":true}),
        ] {
            let direct: Value = runtime
                .run(
                    "direct".into(),
                    "structureSearch".into(),
                    json!({"queries":[query.clone()]}),
                )
                .await
                .expect("direct")
                .structured_content
                .into_value();
            assert!(
                direct["results"][0]["data"]["root"].is_string(),
                "{name} {query}: the row names its files from its root: {direct}"
            );
            let before = sent(&server).await.len();
            let result = clasify(
                &runtime,
                vec![json!({
                    "operation":"evaluate",
                    "source":{"tool":"structureSearch","query":query},
                    "questions":{"a":noul("Does this part assign a value?")}
                })],
            )
            .await;
            let bodies = sent(&server).await;
            assert!(bodies.len() > before, "{name} {query}: {result}");
            let egress = bodies[before..]
                .iter()
                .map(Value::to_string)
                .collect::<String>();
            for value in &hidden {
                assert!(
                    !egress.contains(value),
                    "{name} {query}: the provider received {value:?}, which a read hides (the agent saw: {direct})"
                );
            }
        }
    }
    runtime.close().await;
}
