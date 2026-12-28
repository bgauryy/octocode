//! Paging around a token GitHub refuses (401), for every place a token comes
//! from and every order the refusal can come in: each `next` a reply issues
//! opens, `responseChars` is kept, and what one identity read is served to no
//! other, nor to anyone once GitHub refused that identity.
use super::rejected_token::{SAID, SHA, refusal, store_token};
use crate::support::{FIXTURE_LIMITS, Run as _, Workspace, next_input};
use octocode_native::runtime::ToolRuntime;
use octocode_providers::github::CredentialStore;
use octocode_runtime_base::config::RuntimeSurface;
use octocode_runtime_base::execution::RuntimeLimits;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use wiremock::matchers::{path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// What only the private repository's reader may see.
const SECRET: &str = "private-commit-title";
/// Records one call finds: several pages of them.
const RECORDS: usize = 10;
/// A login that cannot see the private repository.
const STRANGER: &str = "strangers-token";
/// The page size the paged calls ask for.
const CHARS: usize = 1_000;

/// Where the call's token comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Env,
    Gh,
    Saved,
    None,
}
const SOURCES: [Source; 4] = [Source::Env, Source::Gh, Source::Saved, Source::None];

/// GitHub: public commits for anyone, the private repository's for a token,
/// and a 401 for every token once `revoked`, or once it gave a token
/// `answers` answers.
struct GitHub {
    revoked: Arc<AtomicBool>,
    answers: Arc<AtomicUsize>,
}

impl Respond for GitHub {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let signed = request.headers.contains_key("authorization");
        let spent = || {
            self.answers
                .try_update(SeqCst, SeqCst, |left| left.checked_sub(1))
                .is_err()
        };
        if signed && (self.revoked.load(SeqCst) || spent()) {
            return refusal();
        }
        let path = request.url.path();
        if path.ends_with("/advisories") {
            return ResponseTemplate::new(200).set_body_json(json!([]));
        }
        let private = path.contains("/a/private");
        // The stranger's token is a valid one that may not read it.
        let signed = signed
            && !request.headers["authorization"]
                .as_bytes()
                .ends_with(STRANGER.as_bytes());
        if signed && path.ends_with("/repos/a/private") {
            return ResponseTemplate::new(200).set_body_json(json!({"name": "private",
                "full_name": "a/private", "private": true, "visibility": "private",
                "default_branch": SECRET, "html_url": "https://github.com/a/private"}));
        }
        if signed && path.ends_with(&format!("/a/private/commits/{SHA}")) {
            let reason = format!("{SECRET} ").repeat(CHARS / 10);
            return ResponseTemplate::new(200).set_body_json(json!({"sha": SHA,
                "commit": {"verification": {"verified": false, "reason": reason}}}));
        }
        if !path.ends_with("/commits") || (private && !signed) {
            return ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"}));
        }
        let asked = |name: &str| {
            let mut pairs = request.url.query_pairs();
            pairs.find_map(|(key, value)| (key == name).then(|| value.parse::<usize>().ok())?)
        };
        let (page, per) = (asked("page").unwrap_or(1), asked("per_page").unwrap_or(30));
        let title = if private { SECRET } else { "public-title" };
        let rows = (0..per.min(RECORDS))
            .map(|at| {
                let at = (page - 1) * per + at;
                json!({"sha": format!("{at:040x}"), "commit": {
                    "message": format!("{title}-{at}"),
                    "author": {"name": "Ada", "date": "2026-12-01T00:00:00Z"},
                    "committer": {"name": "Ada", "date": "2026-12-01T00:00:00Z"}}})
            })
            .collect::<Vec<_>>();
        let answer = ResponseTemplate::new(200).set_body_json(rows);
        if page >= 3 {
            return answer;
        }
        let mut next = request.url.clone();
        next.set_query(Some(&format!("per_page={per}&page={}", page + 1)));
        answer.insert_header("link", format!("<{next}>; rel=\"next\""))
    }
}

struct World {
    server: MockServer,
    revoked: Arc<AtomicBool>,
    answers: Arc<AtomicUsize>,
    workspace: Workspace,
    /// The `PATH` of a logged-in `gh`, made once.
    gh: std::cell::OnceCell<String>,
}

/// Who else runs on the reader's home: the saved login then, and the source
/// its runtime selects from. A changed login keeps the configuration, so its
/// runtime finds the reader's saved work, and only the identity keeps it out.
/// An env token is part of the configuration itself.
fn others(source: Source) -> Vec<(Option<&'static str>, Source)> {
    match source {
        Source::Gh => vec![(Some(STRANGER), Source::Gh)],
        Source::Saved => vec![(Some(STRANGER), Source::None), (None, Source::None)],
        Source::Env | Source::None => vec![(None, Source::None)],
    }
}

/// A refusal that found the saved work and names the changed identity.
fn refused_by_identity(opened: Result<Value, String>, label: &str) {
    let refused = opened.expect_err(label);
    assert!(refused.contains("GitHub identity"), "{label}: {refused}");
}

impl World {
    /// The login saved on the home, or none.
    fn login(&self, token: Option<&str>) {
        match token {
            Some(token) => store_token(&self.workspace, token),
            None => CredentialStore::new(&self.workspace.home)
                .delete("127.0.0.1")
                .expect("signed out"),
        }
    }

    /// GitHub, and an OSV whose records of one package fill many pages.
    async fn new() -> Self {
        let server = MockServer::builder().start().await;
        let revoked = Arc::new(AtomicBool::new(false));
        let answers = Arc::new(AtomicUsize::new(usize::MAX));
        Mock::given(path_regex("^/api/"))
            .respond_with(GitHub {
                revoked: revoked.clone(),
                answers: answers.clone(),
            })
            .mount(&server)
            .await;
        let ids = (0..RECORDS)
            .map(|at| json!({"id": format!("OSV-2026-{at}"), "modified": "2026-01-01T00:00:00Z"}))
            .collect::<Vec<_>>();
        Mock::given(path("/v1/querybatch"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"results": [{"vulns": ids}]})),
            )
            .mount(&server)
            .await;
        Mock::given(path_regex("^/v1/vulns/"))
            .respond_with(|request: &Request| {
                let id = request.url.path().rsplit('/').next().unwrap_or_default();
                ResponseTemplate::new(200).set_body_json(json!({
                    "id": id, "modified": "2026-01-01T00:00:00Z",
                    "published": "2026-01-01T00:00:00Z",
                    "summary": format!("Advisory {id} of the package"),
                    "affected": [{"package": {"ecosystem": "GitHub Actions", "name": "a/b"},
                        "ranges": [{"type": "ECOSYSTEM", "events": [{"introduced": "0"}]}]}]}))
            })
            .mount(&server)
            .await;
        Self {
            server,
            revoked,
            answers,
            workspace: Workspace::new(),
            gh: std::cell::OnceCell::new(),
        }
    }

    /// A `PATH` whose `gh` holds no login, so the machine's own is not asked.
    fn no_gh_login(&self) -> String {
        let gh = self
            .workspace
            .write("no-login/keep", "")
            .with_file_name("gh");
        if !gh.exists() {
            std::os::unix::fs::symlink("/usr/bin/false", &gh).expect("gh without a login");
        }
        format!("{}:/usr/bin:/bin", gh.parent().expect("dir").display())
    }

    fn runtime(&self, source: Source) -> ToolRuntime {
        let mut env = vec![
            ("GITHUB_API_URL", format!("{}/api/v3", self.server.uri())),
            ("OCTOCODE_ENABLE_SECURITY", "true".to_owned()),
            // Saved work is the home's, so every runtime of it finds it.
            ("OCTOCODE_STORAGE_MODE", "persistent".to_owned()),
            ("PATH", self.no_gh_login()),
        ];
        match source {
            Source::Env => env.push(("GITHUB_TOKEN", "env-token".to_owned())),
            Source::Gh => {
                let path = self.gh.get_or_init(|| self.workspace.fake_gh_path());
                env.push(("PATH", path.clone()));
            }
            Source::Saved => self.login(Some("stored-token")),
            Source::None => {}
        }
        let mut config = self.workspace.config(&env);
        if source != Source::Env {
            config.env.remove("GITHUB_TOKEN");
        }
        config.runtime_surface = RuntimeSurface::Mcp;
        ToolRuntime::with_limits(
            config,
            RuntimeLimits {
                osv_api: octocode_test_support::kept::<str>(format!("{}/v1", self.server.uri())),
                ..FIXTURE_LIMITS
            },
        )
        .expect("runtime")
    }

    async fn sent(&self) -> usize {
        self.server.received_requests().await.expect("sent").len()
    }
}

/// One call with its input as it stands: the reply, or the refusal's text.
async fn run(runtime: &ToolRuntime, tool: &str, input: &Value) -> Result<Value, String> {
    runtime
        .run("paging".into(), tool.into(), input.clone())
        .await
        .map(|outcome| outcome.structured_content.into_value())
        .map_err(|error| format!("{error:?}"))
}

/// Every cursor `reply` hands over, with the tool it opens.
fn cursors(tool: &str, reply: &Value) -> Vec<(String, Value)> {
    fn find(tool: &str, value: &Value, found: &mut Vec<(String, Value)>) {
        if value["input"]["cursor"].is_string() {
            let tool = value["tool"].as_str().unwrap_or(tool);
            found.push((tool.to_owned(), value["input"].clone()));
        }
        match value {
            Value::Array(items) => items.iter().for_each(|item| find(tool, item, found)),
            Value::Object(fields) => fields.values().for_each(|item| find(tool, item, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    find(tool, reply, &mut found);
    found
}

/// Runs `case` and every `next` from it to the end: each opens, and no reply
/// is much past the page the case sized.
async fn walk(runtime: &ToolRuntime, case: &Case, label: &str) -> Vec<Value> {
    let mut replies = Vec::new();
    let mut input = case.input.clone();
    loop {
        let reply = run(runtime, case.tool, &input)
            .await
            .unwrap_or_else(|error| panic!("{label}: reply {}: {error}", replies.len() + 1));
        let chars = reply.to_string().len();
        assert!(chars < 4 * CHARS, "{label}: {chars} characters: {reply}");
        let next = next_input(&reply);
        // The walk itself opens the reply's own next.
        for (tool, cursor) in cursors(case.tool, &reply) {
            if next.as_ref() != Some(&cursor)
                && let Err(error) = run(runtime, &tool, &cursor).await
            {
                panic!("{label}: an issued next does not open: {error}: {reply}");
            }
        }
        replies.push(reply);
        match next {
            Some(next) => input = next,
            None => return replies,
        }
        assert!(replies.len() < 100, "{label}: the walk does not end");
    }
}

struct Case {
    name: &'static str,
    tool: &'static str,
    input: Value,
    /// The reply is cut from what GitHub answered.
    of_github: bool,
}

/// A saved page and a tool's own next of what GitHub answered, and a saved
/// page of what it did not.
fn cases(repo: &str) -> Vec<Case> {
    let commits =
        |limit: usize| json!({"operation": "commit", "owner": "a", "repo": repo, "limit": limit});
    vec![
        Case {
            name: "page read",
            tool: "ghSearchHistory",
            input: json!({"queries": [commits(RECORDS)], "responseChars": CHARS}),
            of_github: true,
        },
        Case {
            name: "tool next",
            tool: "ghSearchHistory",
            input: json!({"queries": [commits(1)]}),
            of_github: true,
        },
        Case {
            name: "page without GitHub",
            tool: "securityCheck",
            input: json!({"queries": [{"operation": "package", "ecosystem": "GitHub Actions",
                "packageName": "a/b", "version": "1.2.3", "view": "details"}],
                "responseChars": CHARS}),
            of_github: false,
        },
    ]
}

/// The call that meets the refusal, or finds nothing refused.
async fn meet_refusal(runtime: &ToolRuntime) {
    let read = json!({"queries": [{"operation": "commit", "owner": "a", "repo": "b", "ref": SHA}]});
    run(runtime, "ghGetHistoryItem", &read).await.expect("row");
}

/// The token is refused by the call itself, then by an earlier call: every
/// `next` opens, the call after it starts the same walk again, and a login
/// that has no token of its own to fall back to still reads public data.
#[tokio::test]
async fn every_next_opens_after_a_refusal() {
    for source in SOURCES {
        for (order, earlier) in [("refused first", false), ("refused earlier", true)] {
            for case in cases("b") {
                let label = format!("{source:?}, {order}, {}", case.name);
                let world = World::new().await;
                world.revoked.store(true, SeqCst);
                let runtime = world.runtime(source);
                if earlier {
                    meet_refusal(&runtime).await;
                }
                let first = walk(&runtime, &case, &label).await;
                let again = walk(&runtime, &case, &format!("{label}, again")).await;
                let said = again[0].to_string();
                let token = match source {
                    Source::Env => None,
                    Source::Gh => Some(format!("GitHub refused the gh login ({SAID})")),
                    Source::Saved => Some(format!("GitHub refused the saved login ({SAID})")),
                    Source::None => Some("No GitHub token".to_owned()),
                };
                if let Some(token) = token {
                    assert_eq!(said.matches(&token).count(), 1, "{label}: {said}");
                    assert_eq!(
                        said.matches("60 requests/hour").count(),
                        1,
                        "{label}: {said}"
                    );
                }
                // An explicit env token never falls back to another reader.
                let answers = !case.of_github || source != Source::Env;
                assert_eq!(again.len() > 1, answers, "{label}: {again:?}");
                if earlier || source == Source::None || !case.of_github {
                    assert_eq!(first.len() > 1, answers, "{label}: {first:?}");
                }
                runtime.close().await;
            }
        }
    }
}

/// What an anonymous call read is public, so its `next` opens for whoever asks
/// on the home: a later process that has not met the refusal yet, and a login
/// that ran the same query as an anonymous caller after it.
#[tokio::test]
async fn an_anonymous_next_opens_for_every_login_on_the_home() {
    for source in [Source::Gh, Source::Saved] {
        for case in cases("b").into_iter().filter(|case| case.of_github) {
            let label = format!("{source:?}, {}", case.name);
            let world = World::new().await;
            world.revoked.store(true, SeqCst);
            let runtime = world.runtime(source);
            meet_refusal(&runtime).await;
            let first = run(&runtime, case.tool, &case.input).await.expect("page 1");
            let next = next_input(&first).unwrap_or_else(|| panic!("{label}: {first}"));
            runtime.close().await;
            let restarted = world.runtime(source);
            if let Err(error) = run(&restarted, case.tool, &next).await {
                panic!("{label}: the next does not open after a restart: {error}");
            }
            restarted.close().await;

            world.revoked.store(false, SeqCst);
            let signed = world.runtime(source);
            let page = run(&signed, case.tool, &case.input).await.expect("page 1");
            let next = next_input(&page).unwrap_or_else(|| panic!("{label}: {page}"));
            if source == Source::Saved {
                world.login(None);
            }
            let anonymous = world.runtime(Source::None);
            run(&anonymous, case.tool, &case.input)
                .await
                .expect("page 1");
            anonymous.close().await;
            if source == Source::Saved {
                world.login(Some("stored-token"));
            }
            if let Err(error) = run(&signed, case.tool, &next).await {
                panic!("{label}: an anonymous caller closed the login's next: {error}");
            }
            signed.close().await;
        }
    }
}

/// The token is refused after page one: what it read is not served again, and
/// the same call started over walks to its end as whoever reads now.
#[tokio::test]
async fn a_refusal_between_two_pages_stops_only_what_the_token_read() {
    for source in SOURCES {
        for case in cases("b") {
            let label = format!("{source:?}, refused between, {}", case.name);
            let world = World::new().await;
            let runtime = world.runtime(source);
            let first = run(&runtime, case.tool, &case.input).await.expect("page 1");
            let next = next_input(&first).unwrap_or_else(|| panic!("{label}: {first}"));
            world.revoked.store(true, SeqCst);
            meet_refusal(&runtime).await;
            let second = run(&runtime, case.tool, &next).await;
            if case.of_github && source != Source::None {
                let refused = second.expect_err(&label);
                assert!(!refused.contains("public-title"), "{label}: {refused}");
            }
            walk(&runtime, &case, &format!("{label}, again")).await;
            runtime.close().await;
        }
    }
}

/// A private repository's pages open for the identity that read them alone:
/// not for another login or none on the same home, nor for the same token
/// once GitHub refused it.
#[tokio::test]
async fn no_page_or_cursor_shows_a_private_repository_to_another_identity() {
    for case in cases("private").into_iter().filter(|case| case.of_github) {
        for source in [Source::Env, Source::Gh, Source::Saved] {
            let label = format!("{source:?}, {}", case.name);
            let world = World::new().await;
            let reader = world.runtime(source);
            let first = run(&reader, case.tool, &case.input).await.expect("page 1");
            assert!(first.to_string().contains(SECRET), "{label}: {first}");
            let next = next_input(&first).unwrap_or_else(|| panic!("{label}: {first}"));
            // Another runtime as the same reader: the saved work is shared, so
            // only the identity keeps the others out.
            let twin = world.runtime(source);
            let opened = run(&twin, case.tool, &next).await.expect("its own next");
            twin.close().await;
            assert!(opened.to_string().contains(SECRET), "{label}: {opened}");
            for (login, other) in others(source) {
                world.login(login);
                let runtime = world.runtime(other);
                let sent = world.sent().await;
                let shown = run(&runtime, case.tool, &next).await;
                assert_eq!(world.sent().await, sent, "{label}: refused before GitHub");
                if source == Source::Env {
                    shown.expect_err(&label);
                } else {
                    refused_by_identity(shown, &label);
                }
                runtime.close().await;
            }
            world.login((source == Source::Saved).then_some("stored-token"));
            world.revoked.store(true, SeqCst);
            meet_refusal(&reader).await;
            for input in [&next, &case.input] {
                let shown = format!("{:?}", run(&reader, case.tool, input).await);
                assert!(!shown.contains(SECRET), "{label}: served after the refusal");
            }
            reader.close().await;
        }
    }
}

/// GitHub refuses the token after some of one call's reads. What it read is
/// the caller's alone: whatever the reply hands over opens for the caller and
/// shows nothing of it to the next login on the same home.
#[tokio::test]
async fn a_token_refused_part_way_leaves_nothing_for_another_identity() {
    let (mut shown, mut paged) = (0, 0);
    for source in [Source::Gh, Source::Saved] {
        for answers in [0, 1, 2, 3, 4, 6, usize::MAX] {
            let label = format!("{source:?}, {answers} answers");
            let world = World::new().await;
            world.answers.store(answers, SeqCst);
            let reader = world.runtime(source);
            let check = json!({"queries": [
                {"operation": "commit", "ref": SHA, "owner": "a", "repo": "private", "view": "details"}],
                "responseChars": CHARS});
            let reply = run(&reader, "securityCheck", &check).await.expect("reply");
            let private = reply.to_string().contains(SECRET);
            shown += usize::from(private);
            paged += usize::from(private && next_input(&reply).is_some());
            for (tool, cursor) in cursors("securityCheck", &reply) {
                if let Err(error) = run(&reader, &tool, &cursor).await {
                    panic!("{label}: an issued next does not open: {error}: {reply}");
                }
            }
            for (login, other) in others(source) {
                world.login(login);
                let other = world.runtime(other);
                for (tool, cursor) in cursors("securityCheck", &reply) {
                    let opened = format!("{:?}", run(&other, &tool, &cursor).await);
                    assert!(!opened.contains(SECRET), "{label}: {opened}");
                }
                // Its later pages are the reader's too, whatever they show.
                if let Some(next) = next_input(&reply).filter(|_| private) {
                    refused_by_identity(run(&other, "securityCheck", &next).await, &label);
                }
                other.close().await;
            }
            reader.close().await;
        }
    }
    assert!(shown > 2 && paged > 0, "{shown} shown, {paged} paged");
}
