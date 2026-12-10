//! A catalog request only reads model metadata. It never submits an inference.
use anyhow::{Result, anyhow, ensure};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;
use tiny_config::ApiPreset;
use url::Url;

use super::{State, Wire, transport};

mod window;
pub(in crate::agent) use window::{input_token_limit, record};

#[cfg(test)]
mod tests;

/// Whether `base` is xAI's first-party API, whose rules differ from other `OpenAI`-compatible hosts.
pub(in crate::agent) fn is_xai(base: &str) -> bool {
    Url::parse(base).is_ok_and(|url| xai_url(&url))
}

/// Same host and port rule as [`ApiPreset::of`].
fn xai_url(url: &Url) -> bool {
    url.host_str() == Some(ApiPreset::XAI.host()) && url.port_or_known_default() == Some(443)
}

/// The catalog a provider answers on, and the shape of its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Catalog {
    /// `GET {base}/models` → `models[].name`, paged by `nextPageToken`.
    Gemini,
    /// `GET {base}/language-models` → `models[].id`: only chat and image-understanding models,
    /// unpaged (<https://docs.x.ai/developers/rest-api-reference/inference/models>).
    XaiLanguage,
    /// `GET {base}/models` → `data[].id`; Anthropic pages by `after_id`.
    Data,
}

impl Catalog {
    fn of(wire: Wire, url: &Url) -> Self {
        match wire {
            Wire::GeminiGenerateContent => Self::Gemini,
            wire if wire.is_openai() && xai_url(url) => Self::XaiLanguage,
            _ => Self::Data,
        }
    }

    const fn path(self) -> &'static str {
        if matches!(self, Self::XaiLanguage) {
            "language-models"
        } else {
            "models"
        }
    }
}

pub fn discover_models(wire: Wire, base: &str, secret: Option<&str>) -> Result<Vec<String>> {
    let url = transport::base_url(base)?;
    discover_from(wire, Catalog::of(wire, &url), &url, secret)
}

fn discover_from(
    wire: Wire,
    catalog: Catalog,
    url: &Url,
    secret: Option<&str>,
) -> Result<Vec<String>> {
    let listed = list(wire, catalog, url, secret);
    if catalog == Catalog::XaiLanguage && listed.is_err() {
        // `/models` also lists image and video models, but it still names every chat model.
        return list(wire, Catalog::Data, url, secret);
    }
    listed
}

fn list(wire: Wire, catalog: Catalog, base: &Url, secret: Option<&str>) -> Result<Vec<String>> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| anyhow!("Invalid model catalog URL"))?
        .pop_if_empty()
        .push(catalog.path());
    let mut models = BTreeSet::new();
    let mut seen = BTreeSet::new();
    loop {
        let data = transport::exchange(
            &transport::headers(wire, &url, secret)?,
            &Mutex::new(State::default()),
        )?;
        let (rows, field) = match catalog {
            Catalog::Gemini => (&data["models"], "name"),
            Catalog::XaiLanguage => (&data["models"], "id"),
            Catalog::Data => (&data["data"], "id"),
        };
        let rows = rows
            .as_array()
            .ok_or_else(|| anyhow!("Model catalog response is missing the list"))?;
        for entry in rows {
            if let Some(id) = catalog_id(catalog, entry, field, secret)? {
                if catalog == Catalog::Gemini
                    && let Some(limit) = entry["inputTokenLimit"].as_u64()
                {
                    record(base, id, limit);
                }
                models.insert(id.to_owned());
            }
        }
        let next = match catalog {
            Catalog::Gemini => data["nextPageToken"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| ("pageToken", s)),
            Catalog::Data
                if matches!(wire, Wire::AnthropicMessages { .. })
                    && data["has_more"] == Value::Bool(true) =>
            {
                Some((
                    "after_id",
                    data["last_id"]
                        .as_str()
                        .ok_or_else(|| anyhow!("Incomplete model catalog cursor"))?,
                ))
            }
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

/// The model ID of one catalog row, or `None` for a row that cannot answer a chat request.
fn catalog_id<'a>(
    catalog: Catalog,
    entry: &'a Value,
    field: &str,
    secret: Option<&str>,
) -> Result<Option<&'a str>> {
    if catalog == Catalog::Gemini
        && let Some(methods) = entry.get("supportedGenerationMethods")
    {
        let methods = methods
            .as_array()
            .ok_or_else(|| anyhow!("Invalid generation methods in model catalog"))?;
        if !methods.iter().any(|method| method == "generateContent") {
            return Ok(None);
        }
    }
    if catalog == Catalog::XaiLanguage
        && let Some(outputs) = entry["output_modalities"].as_array()
        && !outputs.iter().any(|output| output == "text")
    {
        return Ok(None);
    }
    let name = entry[field]
        .as_str()
        .ok_or_else(|| anyhow!("Model catalog entry is missing its ID"))?;
    let id = if catalog == Catalog::Gemini {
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
    Ok(Some(id))
}
