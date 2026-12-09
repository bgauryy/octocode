use super::{MAX_CONTEXT_BYTES, Message, Request, State, Wire};
use anyhow::{Result, anyhow, ensure};
mod http;
use http::HttpStatus;
use std::sync::Mutex;
use url::{Host, Url};

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain("localhost")) => true,
        _ => false,
    }
}

pub(in crate::agent) fn base_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| anyhow!("Invalid provider URL"))?;
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && is_loopback(&url)),
        "Provider requires HTTPS or loopback HTTP"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Invalid provider URL components"
    );
    Ok(url)
}

fn endpoint(request: &Request, streaming: bool) -> Result<Url> {
    let mut url = base_url(&request.base_url)?;
    ensure!(!request.model.is_empty(), "Provider model is required");
    let mut path = url
        .path_segments_mut()
        .map_err(|()| anyhow!("Invalid provider URL path"))?;
    path.pop_if_empty();
    match request.wire {
        Wire::OpenAiChat => {
            path.extend(["chat", "completions"]);
        }
        Wire::AnthropicMessages { .. } => {
            path.push("messages");
        }
        Wire::GeminiGenerateContent => {
            let method = if streaming {
                "streamGenerateContent"
            } else {
                "generateContent"
            };
            path.extend(["models", &format!("{}:{method}", request.model)]);
        }
    }
    drop(path);
    if streaming && matches!(request.wire, Wire::GeminiGenerateContent) {
        url.query_pairs_mut().append_pair("alt", "sse");
    }
    Ok(url)
}

fn option(config: &mut String, name: &str, value: &str) {
    config.push_str(name);
    config.push_str(" = \"");
    for c in value.chars() {
        if matches!(c, '"' | '\\') {
            config.push('\\');
        }
        config.push(c);
    }
    config.push_str("\"\n");
}

#[derive(serde::Serialize)]
struct StreamBody<'a> {
    #[serde(flatten)]
    payload: &'a serde_json::Value,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

#[derive(serde::Serialize)]
struct StreamOptions {
    include_usage: bool,
}

fn body_config(request: &Request, payload: &serde_json::Value, streaming: bool) -> Result<String> {
    let mut config = headers(
        request.wire,
        &endpoint(request, streaming)?,
        request.secret.as_deref(),
    )?;
    let data = if streaming && !matches!(request.wire, Wire::GeminiGenerateContent) {
        serde_json::to_string(&StreamBody {
            payload,
            stream: true,
            stream_options: matches!(request.wire, Wire::OpenAiChat).then_some(StreamOptions {
                include_usage: true,
            }),
        })?
    } else {
        payload.to_string()
    };
    ensure!(
        data.len() <= MAX_CONTEXT_BYTES,
        "Encoded conversation exceeds context byte limit"
    );
    option(&mut config, "data-raw", &data);
    Ok(config)
}

pub(in crate::agent) fn send_tool_step(
    request: &Request,
    body: &mut serde_json::Value,
    shared: &Mutex<State>,
) -> Result<serde_json::Value> {
    inference(request, body, shared, true)
}

pub(in crate::agent) fn send_prewarm_step(
    request: &Request,
    body: &mut serde_json::Value,
    shared: &Mutex<State>,
) -> Result<serde_json::Value> {
    inference(request, body, shared, false)
}

pub(in crate::agent) fn headers(wire: Wire, url: &Url, secret: Option<&str>) -> Result<String> {
    let mut config = String::new();
    option(&mut config, "url", url.as_str());
    if is_loopback(url) {
        option(&mut config, "noproxy", "*");
    }
    option(&mut config, "header", "Content-Type: application/json");
    if matches!(wire, Wire::AnthropicMessages { .. }) {
        option(&mut config, "header", "anthropic-version: 2023-06-01");
    }
    if let Some(key) = secret {
        ensure!(
            !key.is_empty() && key.bytes().all(|c| c.is_ascii_graphic()),
            "Invalid credential"
        );
        let prefix = match wire {
            Wire::OpenAiChat => "Authorization: Bearer ",
            Wire::AnthropicMessages { .. } => "x-api-key: ",
            Wire::GeminiGenerateContent => "x-goog-api-key: ",
        };
        option(&mut config, "header", &format!("{prefix}{key}"));
    }
    Ok(config)
}

pub(in crate::agent) fn send(request: &Request, shared: &Mutex<State>) -> Result<String> {
    let instructions = if request.options.role == super::TurnRole::Advisory {
        super::instructions::ADVISOR
    } else {
        super::instructions::AGENT
    };
    ensure!(
        request
            .messages
            .iter()
            .map(Message::context_bytes)
            .sum::<usize>()
            <= MAX_CONTEXT_BYTES,
        "Conversation exceeds context byte limit"
    );
    let mut body =
        request
            .wire
            .body_with_instructions(&request.model, &request.messages, instructions);
    let data = inference(request, &mut body, shared, true)?;
    ensure!(
        request.wire.batch(&data, 0)?.is_none(),
        "A text-only request returned an unexpected tool call"
    );
    let text = request.wire.decode(&data)?;
    Ok(request
        .secret
        .as_ref()
        .map_or_else(|| text.clone(), |key| text.replace(key, "[redacted]")))
}

fn emit_stream_part(
    sink: Option<&crate::agent::PublicDelta>,
    shared: &Mutex<State>,
    part: String,
) -> Result<()> {
    if let Some(cb) = sink {
        ensure!(
            !shared.lock().expect("turn state mutex").cancelled,
            "Turn cancelled"
        );
        cb(part)?;
    }
    Ok(())
}

fn inference(
    request: &Request,
    body: &mut serde_json::Value,
    shared: &Mutex<State>,
    allow_stream: bool,
) -> Result<serde_json::Value> {
    super::instructions::conversation_cache(request, body);
    let (sink, thought_sink) = if allow_stream {
        let st = shared.lock().expect("turn state mutex");
        (st.public_delta.clone(), st.thought_delta.clone())
    } else {
        (None, None)
    };
    let streaming = sink.is_some() || thought_sink.is_some();
    let attempt = |payload: &serde_json::Value,
                   streaming|
     -> Result<(serde_json::Value, u64, crate::usage::ProviderRateLimit)> {
        http::exchange(
            &body_config(request, payload, streaming)?,
            shared,
            |input, event_stream| {
                if event_stream {
                    super::stream::decode_with_thoughts(
                        input,
                        request.wire,
                        request.secret.as_deref(),
                        &mut |t| emit_stream_part(sink.as_ref(), shared, t),
                        &mut |th| emit_stream_part(thought_sink.as_ref(), shared, th),
                    )
                } else {
                    http::json(input)
                }
            },
        )
    };
    let mut response = attempt(body, streaming);
    for _ in 0..2 {
        if let Err(err) = &response
            && err
                .downcast_ref::<HttpStatus>()
                .is_some_and(|s| s.cache_param_unsupported)
            && strip_cache_extension(body)
        {
            response = attempt(body, streaming);
        } else {
            break;
        }
    }
    for delay_ms in [300_u64, 900] {
        let retry_wait = response.as_ref().err().and_then(|err| {
            let st = err.downcast_ref::<HttpStatus>()?;
            matches!(st.status, 0 | 429 | 502 | 503 | 504 | 529).then(|| {
                st.retry_after_ms
                    .map_or(delay_ms, |ms| ms.clamp(delay_ms, 5_000))
            })
        });
        let Some(wait_ms) = retry_wait else {
            break;
        };
        if shared.lock().expect("turn state mutex").cancelled {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        if shared.lock().expect("turn state mutex").cancelled {
            break;
        }
        response = attempt(body, streaming);
    }
    let (response, latency_ms, rate_limit) = match response {
        Err(err)
            if streaming
                && err.downcast_ref::<HttpStatus>().is_some_and(|s| {
                    s.stream_unsupported
                        || (matches!(request.wire, Wire::GeminiGenerateContent)
                            && matches!(s.status, 404 | 405))
                }) =>
        {
            attempt(body, false)
        }
        other => other,
    }
    .map_err(|mut err| {
        if let (Some(status), Some(key)) = (err.downcast_mut::<HttpStatus>(), &request.secret)
            && let Some(detail) = status.detail.as_mut()
        {
            *detail = detail.replace(key.as_str(), "[redacted]");
        }
        err
    })?;
    {
        let mut st = shared.lock().expect("turn state mutex");
        st.cache.observe(request.wire, &response);
        st.cache.observe_transport(latency_ms, rate_limit);
    }
    Ok(response)
}

/// Whether a failed request was refused because the conversation exceeds the model's context.
pub(in crate::agent) fn is_context_overflow(err: &anyhow::Error) -> bool {
    err.downcast_ref::<HttpStatus>()
        .is_some_and(|s| s.context_overflow)
}

pub(in crate::agent) fn exchange(config: &str, shared: &Mutex<State>) -> Result<serde_json::Value> {
    http::exchange(config, shared, |input, _| http::json(input)).map(|(v, _, _)| v)
}

fn strip_cache_extension(body: &mut serde_json::Value) -> bool {
    let Some(map) = body.as_object_mut() else {
        return false;
    };
    if map.remove("prompt_cache_retention").is_some() || map.remove("prompt_cache_key").is_some() {
        return true;
    }
    if visit_anthropic_cache_targets(map, |obj| {
        obj.get_mut("cache_control")
            .and_then(serde_json::Value::as_object_mut)
            .is_some_and(|cc| cc.remove("ttl").is_some())
    }) {
        return true;
    }
    visit_anthropic_cache_targets(map, |obj| obj.remove("cache_control").is_some())
}

fn visit_anthropic_cache_targets(
    map: &mut serde_json::Map<String, serde_json::Value>,
    mut f: impl FnMut(&mut serde_json::Map<String, serde_json::Value>) -> bool,
) -> bool {
    let mut changed = f(map);
    for key in ["system", "tools"] {
        if let Some(items) = map.get_mut(key).and_then(serde_json::Value::as_array_mut) {
            for item in items {
                if let Some(obj) = item.as_object_mut() {
                    changed |= f(obj);
                }
            }
        }
    }
    if let Some(msgs) = map
        .get_mut("messages")
        .and_then(serde_json::Value::as_array_mut)
    {
        for msg in msgs {
            if let Some(parts) = msg
                .get_mut("content")
                .and_then(serde_json::Value::as_array_mut)
            {
                for part in parts {
                    if let Some(obj) = part.as_object_mut() {
                        changed |= f(obj);
                    }
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strip_cache_extension_downgrades_1h_ttl_then_clears_all_four_anthropic_tiers() {
        let mut body = json!({
            "cache_control": {"type": "ephemeral", "ttl": "1h"},
            "system": [{"type": "text", "text": "sys", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
            "tools": [{"name": "search", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "note", "cache_control": {"type": "ephemeral", "ttl": "1h"}}]},
                {"role": "user", "content": "prompt"}
            ]
        });
        assert!(strip_cache_extension(&mut body));
        for ptr in [
            "/cache_control",
            "/system/0/cache_control",
            "/tools/0/cache_control",
            "/messages/0/content/0/cache_control",
        ] {
            assert_eq!(body.pointer(ptr), Some(&json!({"type": "ephemeral"})));
        }
        assert!(strip_cache_extension(&mut body));
        assert!(!body.to_string().contains("cache_control"));
        assert!(!strip_cache_extension(&mut body));
    }

    #[test]
    fn transient_eof_before_headers_retries_and_recovers() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let req = crate::direct::tests::request(
            format!("http://{}/v1", listener.local_addr().unwrap()),
            Wire::OpenAiChat,
        );
        let srv = std::thread::spawn(move || {
            drop(listener.accept().unwrap()); // Simulate transient connection reset before HTTP status
            let ok =
                json!({"choices":[{"finish_reason":"stop","message":{"content":"recovered"}}]});
            crate::direct::tests::model_turn(&listener, &ok);
        });
        assert_eq!(
            send(&req, &Mutex::new(State::default())).unwrap(),
            "recovered"
        );
        srv.join().unwrap();
    }
}
