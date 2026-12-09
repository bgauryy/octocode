//! A catalog request only reads model metadata. It never submits an inference.
use anyhow::{Result, anyhow, ensure};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;

use super::{State, Wire, transport};

pub fn discover_models(wire: Wire, base: &str, secret: Option<&str>) -> Result<Vec<String>> {
    let mut url = transport::base_url(base)?;
    url.path_segments_mut()
        .map_err(|()| anyhow!("Invalid model catalog URL"))?
        .pop_if_empty()
        .push("models");
    let mut models = BTreeSet::new();
    let mut seen = BTreeSet::new();
    loop {
        let data = transport::exchange(
            &transport::headers(wire, &url, secret)?,
            &Mutex::new(State::default()),
        )?;
        let (rows, field) = if matches!(wire, Wire::GeminiGenerateContent) {
            (&data["models"], "name")
        } else {
            (&data["data"], "id")
        };
        let rows = rows
            .as_array()
            .ok_or_else(|| anyhow!("Model catalog response is missing the list"))?;
        for entry in rows {
            if matches!(wire, Wire::GeminiGenerateContent)
                && let Some(methods) = entry.get("supportedGenerationMethods")
            {
                let methods = methods
                    .as_array()
                    .ok_or_else(|| anyhow!("Invalid generation methods in model catalog"))?;
                if !methods.iter().any(|method| method == "generateContent") {
                    continue;
                }
            }
            let name = entry[field]
                .as_str()
                .ok_or_else(|| anyhow!("Model catalog entry is missing its ID"))?;
            let id = if matches!(wire, Wire::GeminiGenerateContent) {
                name.strip_prefix("models/").unwrap_or(name)
            } else {
                name
            };
            ensure!(
                !id.is_empty()
                    && !id.chars().any(char::is_control)
                    && !secret.is_some_and(|s| id.contains(s)),
                "Invalid model ID in catalog"
            );
            models.insert(id.to_owned());
        }
        let next = match wire {
            Wire::GeminiGenerateContent => data["nextPageToken"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| ("pageToken", s)),
            Wire::AnthropicMessages { .. } if data["has_more"] == Value::Bool(true) => Some((
                "after_id",
                data["last_id"]
                    .as_str()
                    .ok_or_else(|| anyhow!("Incomplete model catalog cursor"))?,
            )),
            _ => None,
        };
        let Some((key, token)) = next else { break };
        ensure!(
            seen.insert(token.to_owned()),
            "Provider returned a repeated model catalog cursor"
        );
        url.query_pairs_mut().clear().append_pair(key, token);
    }
    Ok(models.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    #[test]
    fn catalog_uses_get_and_keeps_manual_models_independent() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1beta", socket.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for (route, body) in [
                (
                    "/v1beta/models",
                    r#"{"models":[{"name":"models/a","supportedGenerationMethods":["generateContent"]},{"name":"models/embed","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"two"}"#,
                ),
                (
                    "/v1beta/models?pageToken=two",
                    r#"{"models":[{"name":"models/b"}]}"#,
                ),
            ] {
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
                write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        assert_eq!(
            discover_models(Wire::GeminiGenerateContent, &base, None).unwrap(),
            ["a", "b"]
        );
        worker.join().unwrap();
    }
}
