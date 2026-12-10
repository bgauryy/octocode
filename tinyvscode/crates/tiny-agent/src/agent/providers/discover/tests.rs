use super::*;
use crate::agent::{Request, TurnOptions};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread::JoinHandle,
};

/// Serves each `(request line, status, body)` in order and checks the request line.
fn serve(socket: TcpListener, routes: Vec<(String, u16, &'static str)>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        for (route, status, body) in routes {
            let (mut stream, _) = socket.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line, format!("GET {route} HTTP/1.1\r\n"));
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
        }
    })
}

fn local() -> (TcpListener, String) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", socket.local_addr().unwrap());
    (socket, base)
}

fn request(wire: Wire, base: &str, model: &str) -> Request {
    Request {
        options: TurnOptions::default(),
        wire,
        base_url: base.to_owned(),
        model: model.to_owned(),
        secret: None,
        messages: Vec::new(),
    }
}

#[test]
fn catalog_uses_get_and_keeps_manual_models_independent() {
    let (socket, base) = local();
    let worker = serve(
        socket,
        vec![
            (
                "/v1/models".into(),
                200,
                r#"{"models":[{"name":"models/a","inputTokenLimit":131072,"supportedGenerationMethods":["generateContent"]},{"name":"models/embed","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"two"}"#,
            ),
            (
                "/v1/models?pageToken=two".into(),
                200,
                r#"{"models":[{"name":"models/b"}]}"#,
            ),
        ],
    );
    assert_eq!(
        discover_models(Wire::GeminiGenerateContent, &base, None).unwrap(),
        ["a", "b"]
    );
    worker.join().unwrap();
    // The listing's stated limit is the window; no second request is made for it.
    let state = Mutex::new(State::default());
    let gemini = request(Wire::GeminiGenerateContent, &base, "a");
    assert_eq!(input_token_limit(&gemini, &state), Some(131_072));
}

#[test]
fn a_gemini_model_no_listing_covered_reads_its_own_row_once() {
    let (socket, base) = local();
    let worker = serve(
        socket,
        vec![(
            "/v1/models/gemma-x".into(),
            200,
            r#"{"name":"models/gemma-x","inputTokenLimit":32768}"#,
        )],
    );
    let state = Mutex::new(State::default());
    let gemini = request(Wire::GeminiGenerateContent, &base, "gemma-x");
    assert_eq!(input_token_limit(&gemini, &state), Some(32_768));
    worker.join().unwrap();
    // Remembered: the server is gone and the answer stays.
    assert_eq!(input_token_limit(&gemini, &state), Some(32_768));
}

#[test]
fn an_unanswered_lookup_is_unknown_and_never_repeats() {
    let (socket, base) = local();
    let worker = serve(
        socket,
        vec![("/v1/models/gone".into(), 404, r#"{"error":{}}"#)],
    );
    let state = Mutex::new(State::default());
    let gemini = request(Wire::GeminiGenerateContent, &base, "gone");
    assert_eq!(input_token_limit(&gemini, &state), None);
    worker.join().unwrap();
    assert_eq!(input_token_limit(&gemini, &state), None);
    // Other wires never look a row up.
    let openai = request(Wire::OpenAiChat, &base, "other");
    assert_eq!(input_token_limit(&openai, &state), None);
}

#[test]
fn xai_lists_only_its_language_models_and_falls_back_to_models() {
    let (socket, base) = local();
    let url = transport::base_url(&base).unwrap();
    let worker = serve(
        socket,
        vec![
            (
                "/v1/language-models".into(),
                200,
                r#"{"models":[{"id":"grok-4","aliases":["grok-4-latest"],"input_modalities":["text","image"],"output_modalities":["text"]},{"id":"grok-code","input_modalities":["text"],"output_modalities":["text"]}]}"#,
            ),
            ("/v1/language-models".into(), 404, r#"{"error":"nope"}"#),
            (
                "/v1/models".into(),
                200,
                r#"{"data":[{"id":"grok-4"},{"id":"grok-imagine-image"}],"object":"list"}"#,
            ),
        ],
    );
    let xai = |url| discover_from(Wire::OpenAiChat, Catalog::XaiLanguage, url, None).unwrap();
    assert_eq!(xai(&url), ["grok-4", "grok-code"]);
    // A refused `/language-models` falls back to `/models`, which also names non-chat models.
    assert_eq!(xai(&url), ["grok-4", "grok-imagine-image"]);
    worker.join().unwrap();
}

#[test]
fn only_the_xai_host_takes_the_language_model_catalog() {
    let host = ApiPreset::XAI.host();
    for (base, xai) in [
        (ApiPreset::XAI.base_url.to_owned(), true),
        (format!("https://{host}.example.org/v1"), false),
        (format!("https://{host}:8443/v1"), false),
        (ApiPreset::OPENAI.base_url.to_owned(), false),
        ("not a url".to_owned(), false),
    ] {
        assert_eq!(is_xai(&base), xai, "{base}");
        if let Ok(url) = Url::parse(&base) {
            for wire in [Wire::OpenAiChat, Wire::OpenAiResponses] {
                assert_eq!(Catalog::of(wire, &url) == Catalog::XaiLanguage, xai);
            }
            assert_eq!(
                Catalog::of(Wire::GeminiGenerateContent, &url),
                Catalog::Gemini
            );
        }
    }
}
