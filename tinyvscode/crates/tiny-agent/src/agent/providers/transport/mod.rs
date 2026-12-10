use super::{MAX_CONTEXT_BYTES, Message, Request, State, Wire};
use crate::agent::context::thinking;
use crate::agent::providers::responses::input::Sent;
use anyhow::{Result, anyhow, ensure};
mod http;
mod media;
pub(in crate::agent) mod reasoning;
mod retry;
pub(in crate::agent::providers) use http::HttpStatus;
use retry::{MAX_ATTEMPTS, announce_retry, retry_reason, wait_for_retry};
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
        Wire::OpenAiResponses => {
            path.push("responses");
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
    payload: Sent<'a>,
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
    let payload = Sent {
        wire: request.wire,
        body: payload,
    };
    let data = if streaming && !matches!(request.wire, Wire::GeminiGenerateContent) {
        serde_json::to_string(&StreamBody {
            payload,
            stream: true,
            stream_options: matches!(request.wire, Wire::OpenAiChat).then_some(StreamOptions {
                include_usage: true,
            }),
        })?
    } else {
        serde_json::to_string(&payload)?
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

/// Sends `body`; when the API refuses a replayed thinking block, sends it once more without that
/// block and the thinking after it, and says so. A second refusal is the caller's error. For
/// requests whose body is not kept afterwards (a tool turn journals its cut in `tools::replay`).
pub(in crate::agent) fn send_dropping_refused_thinking(
    request: &Request,
    body: &mut serde_json::Value,
    shared: &Mutex<State>,
    allow_stream: bool,
) -> Result<serde_json::Value> {
    match inference(request, body, shared, allow_stream) {
        Err(err) if thinking::drop_refused(request.wire, body, &err) => {
            thinking::announce_dropped(shared);
            inference(request, body, shared, allow_stream)
        }
        other => other,
    }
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
            Wire::OpenAiChat | Wire::OpenAiResponses => "Authorization: Bearer ",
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
    let data = send_dropping_refused_thinking(request, &mut body, shared, true)?;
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
    let refused = shared.lock().expect("turn state mutex").reasoning_refused;
    reasoning::apply(request, body, streaming, refused);
    media::fit(request, body);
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
    // Two cache downgrades (one-hour TTL, then markers) and one reasoning strip at most.
    for _ in 0..3 {
        let refusal = response.as_ref().err().and_then(|e| e.downcast_ref());
        if !refusal.is_some_and(|status| strip_refused(status, body, shared)) {
            break;
        }
        response = attempt(body, streaming);
    }
    for next_attempt in 2..=MAX_ATTEMPTS {
        let retry_wait = response.as_ref().err().and_then(|err| {
            let st = err.downcast_ref::<HttpStatus>()?;
            retry::wait_ms(st, next_attempt).map(|wait| (wait, retry_reason(st.status)))
        });
        let Some((wait_ms, reason)) = retry_wait else {
            break;
        };
        if !announce_retry(shared, next_attempt, wait_ms, reason) {
            break;
        }
        if !wait_for_retry(shared, wait_ms) {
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
            let refused = shared.lock().expect("turn state mutex").reasoning_refused;
            reasoning::apply(request, body, false, refused);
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

/// Removes what the provider refused: cache extensions first, then reasoning fields, which
/// later requests of the turn leave out. `false` when nothing refused was left to remove.
fn strip_refused(status: &HttpStatus, body: &mut serde_json::Value, shared: &Mutex<State>) -> bool {
    if status.cache_param_unsupported && strip_cache_extension(body) {
        return true;
    }
    let stripped = status.reasoning_param_unsupported && reasoning::strip(body);
    if stripped {
        shared.lock().expect("turn state mutex").reasoning_refused = true;
    }
    stripped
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
mod tests;
#[cfg(test)]
mod thinking_retry_tests;
