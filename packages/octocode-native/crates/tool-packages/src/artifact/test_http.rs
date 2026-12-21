//! Registry and GitHub-tag doubles shared by the artifact tests.
#![cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "fixtures for tests, compiled only for them (`test`): they build processes, files and timings on purpose"
    )
)]
use super::http::{
    ArtifactHttp, ArtifactHttpFuture, ArtifactHttpRequest, ArtifactHttpResponse, BodySink,
    StatusFuture,
};
use octocode_contract_types::ErrorCode;
use octocode_io::budget::RequestBudget;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod recorded;
mod tags;
pub use tags::KnownTags;

/// One request as a double received it.
#[derive(Clone, Debug)]
pub struct Seen {
    pub url: url::Url,
    pub accept: &'static str,
    pub authorized: bool,
}

impl Seen {
    /// The request's path, with its query when it has one.
    pub(crate) fn target(&self) -> String {
        match self.url.query() {
            Some(query) => format!("{}?{query}", self.url.path()),
            None => self.url.path().to_owned(),
        }
    }
}

struct Route {
    /// A request's `path?query`, else its path, equals this.
    target: String,
    /// Answered only for this `Accept`, when set.
    accept: Option<&'static str>,
    status: u16,
    body: Vec<u8>,
}

/// A POST's JSON answer, read from its JSON body.
type PostAnswer = Box<dyn Fn(&serde_json::Value) -> serde_json::Value + Send + Sync>;

/// Answers by route: a request whose `path?query`, else whose path, names a
/// route gets that route's status (200 unless it names one) and body (a later
/// route for the same target overrides an earlier one); any other request
/// gets the `otherwise` body, else a 404. Records every request.
#[derive(Default)]
pub struct RouteHttp {
    routes: Vec<Route>,
    otherwise: Option<Vec<u8>>,
    seen: Mutex<Vec<Seen>>,
    /// The n-th POST's status and body; the last answers every POST after it.
    posts: Vec<(u16, Vec<u8>)>,
    /// Answers every POST by what it asks, before `posts`.
    post_answer: Option<PostAnswer>,
    /// From this POST on, the transport fails with this code.
    post_failure: Option<(usize, ErrorCode)>,
    post_bodies: Mutex<Vec<serde_json::Value>>,
    /// GETs of these targets fail in the transport with this code.
    get_failures: Vec<(String, ErrorCode)>,
    /// Response headers answered with each target's route.
    headers: Vec<(String, (String, String))>,
}

impl RouteHttp {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers each `(target, JSON body)` route.
    pub fn routes(routes: Vec<(&str, serde_json::Value)>) -> Self {
        routes
            .into_iter()
            .fold(Self::new(), |http, (target, body)| http.json(target, body))
    }

    /// Answers every request with the JSON `body`.
    pub fn always(body: serde_json::Value) -> Self {
        Self::new().otherwise(serde_json::to_vec(&body).expect("test body"))
    }

    /// Answers `target` with the JSON `body`.
    pub fn json(self, target: &str, body: serde_json::Value) -> Self {
        self.bytes(target, serde_json::to_vec(&body).expect("test body"))
    }

    /// Answers `target` requested as `accept` with the JSON `body`.
    pub fn json_for(mut self, target: &str, accept: &'static str, body: serde_json::Value) -> Self {
        self.routes.push(Route {
            target: target.to_owned(),
            accept: Some(accept),
            status: 200,
            body: serde_json::to_vec(&body).expect("test body"),
        });
        self
    }

    /// Answers `target` with the raw `body`.
    pub fn bytes(mut self, target: &str, body: impl Into<Vec<u8>>) -> Self {
        self.routes.push(Route {
            target: target.to_owned(),
            accept: None,
            status: 200,
            body: body.into(),
        });
        self
    }

    /// Answers `target` with HTTP `status` and the JSON `body`.
    pub fn status(mut self, target: &str, status: u16, body: serde_json::Value) -> Self {
        self.routes.push(Route {
            target: target.to_owned(),
            accept: None,
            status,
            body: serde_json::to_vec(&body).expect("test body"),
        });
        self
    }

    /// Answers `target` with the response header `name: value` besides.
    pub fn header(mut self, target: &str, name: &str, value: &str) -> Self {
        self.headers
            .push((target.to_owned(), (name.to_owned(), value.to_owned())));
        self
    }

    /// Fails every GET of `target` in the transport with `code`.
    pub fn fails(mut self, target: &str, code: ErrorCode) -> Self {
        self.get_failures.push((target.to_owned(), code));
        self
    }

    /// Answers every unrouted request with `body` instead of a 404.
    pub fn otherwise(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.otherwise = Some(body.into());
        self
    }

    /// Answers the n-th POST with the n-th `(status, JSON body)`.
    pub fn post_sequence(mut self, answers: Vec<(u16, serde_json::Value)>) -> Self {
        self.posts = answers
            .into_iter()
            .map(|(status, body)| (status, serde_json::to_vec(&body).expect("test body")))
            .collect();
        self
    }

    /// Answers every POST with what `answer` says of its JSON body.
    pub(crate) fn post_answers(
        mut self,
        answer: impl Fn(&serde_json::Value) -> serde_json::Value + Send + Sync + 'static,
    ) -> Self {
        self.post_answer = Some(Box::new(answer));
        self
    }

    /// Answers every POST with the raw `body`.
    pub fn post_raw(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.posts = vec![(200, body.into())];
        self
    }

    /// Fails the POST numbered `from` and every one after it, as the transport
    /// fails: no HTTP answer.
    pub fn post_fails_from(mut self, from: usize, code: ErrorCode) -> Self {
        self.post_failure = Some((from, code));
        self
    }

    /// The JSON body of every POST received, in order.
    pub fn post_bodies(&self) -> Vec<serde_json::Value> {
        self.post_bodies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Every request received, in arrival order.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The `path?query` of every request received, in arrival order.
    pub fn targets(&self) -> Vec<String> {
        self.seen().iter().map(Seen::target).collect()
    }
}

impl ArtifactHttp for RouteHttp {
    fn get<'a>(
        &'a self,
        req: ArtifactHttpRequest,
        _budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a> {
        let seen = Seen {
            url: req.url.clone(),
            accept: req.accept,
            authorized: req.authorization.is_some(),
        };
        let (target, path) = (seen.target(), req.url.path().to_owned());
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(seen);
        let matches = |route: &&Route, wanted: &str| {
            route.target == wanted && route.accept.is_none_or(|accept| accept == req.accept)
        };
        let answer = self
            .routes
            .iter()
            .rev()
            .find(|route| matches(route, &target))
            .or_else(|| self.routes.iter().rev().find(|route| matches(route, &path)))
            .map(|route| (route.status, route.body.clone()))
            .or_else(|| self.otherwise.clone().map(|body| (200, body)));
        let failure = self
            .get_failures
            .iter()
            .find(|(wanted, _)| *wanted == target || *wanted == path)
            .map(|(_, code)| *code);
        let headers = self
            .headers
            .iter()
            .filter(|(wanted, _)| *wanted == target || *wanted == path)
            .map(|(_, header)| header.clone())
            .collect::<Vec<_>>();
        Box::pin(async move {
            if let Some(code) = failure {
                return Err(super::ArtifactError::new(
                    code,
                    "Artifact registry request failed. Retry later.",
                ));
            }
            Ok(match answer {
                Some((status, body)) => ArtifactHttpResponse {
                    status,
                    body,
                    headers,
                },
                None => ArtifactHttpResponse {
                    status: 404,
                    body: b"{}".to_vec(),
                    headers: Vec::new(),
                },
            })
        })
    }

    fn post<'a>(
        &'a self,
        req: ArtifactHttpRequest,
        body: Vec<u8>,
        _budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Seen {
                accept: req.accept,
                authorized: req.authorization.is_some(),
                url: req.url,
            });
        let asked = serde_json::from_slice(&body).expect("a JSON POST body");
        let by_body = self.post_answer.as_ref().map(|answer| {
            let body = serde_json::to_vec(&answer(&asked)).expect("test body");
            (200, body)
        });
        let number = {
            let mut bodies = self
                .post_bodies
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            bodies.push(asked);
            bodies.len() - 1
        };
        let failure = self
            .post_failure
            .filter(|(from, _)| number >= *from)
            .map(|(_, code)| code);
        let answer = by_body
            .or_else(|| self.posts.get(number).or(self.posts.last()).cloned())
            .unwrap_or((404, b"{}".to_vec()));
        Box::pin(async move {
            if let Some(code) = failure {
                return Err(super::ArtifactError::new(
                    code,
                    "Artifact registry request failed. Retry later.",
                ));
            }
            Ok(ArtifactHttpResponse {
                status: answer.0,
                body: answer.1,
                headers: Vec::new(),
            })
        })
    }
}

/// Answers the n-th request with the n-th body (status 200); the last body
/// answers every request after it. Counts the requests.
pub struct SequenceHttp {
    bodies: Vec<Vec<u8>>,
    calls: AtomicUsize,
}

impl SequenceHttp {
    pub fn new(bodies: Vec<Vec<u8>>) -> Self {
        assert!(!bodies.is_empty(), "a sequence answers with some body");
        Self {
            bodies,
            calls: AtomicUsize::new(0),
        }
    }

    /// Requests received.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl ArtifactHttp for SequenceHttp {
    fn get<'a>(
        &'a self,
        _req: ArtifactHttpRequest,
        _budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a> {
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        let body = self.bodies[call.min(self.bodies.len() - 1)].clone();
        Box::pin(async move {
            Ok(ArtifactHttpResponse {
                status: 200,
                body,
                headers: Vec::new(),
            })
        })
    }
}

/// Answers every request with `body` (status 200); a streamed read gets it
/// in `chunk`-byte pieces. Counts the pieces streamed reads took.
pub struct ChunkedHttp {
    body: Vec<u8>,
    chunk: usize,
    fed: AtomicUsize,
}

impl ChunkedHttp {
    pub fn new(body: Vec<u8>, chunk: usize) -> Self {
        Self {
            body,
            chunk,
            fed: AtomicUsize::new(0),
        }
    }

    /// Pieces streamed reads took.
    pub fn fed(&self) -> usize {
        self.fed.load(Ordering::Relaxed)
    }

    /// Pieces the whole body is.
    pub fn pieces(&self) -> usize {
        self.body.len().div_ceil(self.chunk)
    }
}

impl ArtifactHttp for ChunkedHttp {
    fn get<'a>(
        &'a self,
        _req: ArtifactHttpRequest,
        _budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a> {
        let body = self.body.clone();
        Box::pin(async move {
            Ok(ArtifactHttpResponse {
                status: 200,
                body,
                headers: Vec::new(),
            })
        })
    }

    fn stream<'a>(
        &'a self,
        _req: ArtifactHttpRequest,
        _budget: &'a RequestBudget,
        sink: BodySink<'a>,
    ) -> StatusFuture<'a> {
        Box::pin(async move {
            for piece in self.body.chunks(self.chunk) {
                self.fed.fetch_add(1, Ordering::Relaxed);
                if sink(piece).is_break() {
                    break;
                }
            }
            Ok(200)
        })
    }
}

/// A request budget no artifact test exhausts.
pub fn test_budget() -> octocode_io::budget::RequestBudget {
    octocode_io::budget::RequestBudget::with_timeout(std::time::Duration::from_secs(10), 10_000_000)
}

/// The page the public entry returns for `query` (the provider's rows, then
/// their source links settled) with GitHub answering as `tags`; `None`: no
/// GitHub access.
pub async fn execute(
    http: &RouteHttp,
    query: &octocode_contract_types::ArtifactSearchQuery,
    tags: Option<&KnownTags>,
) -> Result<super::ArtifactProviderPage, super::ArtifactError> {
    let budget = test_budget();
    let reused = octocode_providers::saved_answers::ReusedSince::default();
    let context = super::ArtifactProviderContext {
        http,
        budget: &budget,
        npm_registry: None,
        allow_private_registry: false,
        answers: None,
        reused: &reused,
        tags: tags.map(|tags| tags as &dyn super::ReleaseTags),
        share: None,
    };
    super::execute_artifact(query, &context).await
}

/// Settles `rows`' source links against `tags`, as the public entry does.
pub async fn settle_links(rows: &mut [super::ArtifactItem], tags: &KnownTags) {
    let (http, budget) = (RouteHttp::new(), test_budget());
    let client = super::http::RegistryClient {
        tags: Some(tags),
        ..super::http::RegistryClient::new(&http, &budget)
    };
    super::link_directory::settle(rows, &client)
        .await
        .expect("links settle");
}
