//! Semantic token negotiation and defensive decoding. Full requests avoid delta cache drift.
use super::{RequestId, Server, uri};
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticOptions {
    pub types: Vec<std::sync::Arc<str>>,
    pub full: bool,
    pub range: bool,
}

impl SemanticOptions {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let types = value
            .get("legend")?
            .get("tokenTypes")?
            .as_array()?
            .iter()
            .map(|v| v.as_str().map(std::sync::Arc::from))
            .collect::<Option<Vec<_>>>()?;
        let full = value
            .get("full")
            .is_some_and(|v| v == true || v.is_object());
        let range = value
            .get("range")
            .is_some_and(|v| v == true || v.is_object());
        (full || range).then_some(Self { types, full, range })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticToken {
    pub line: u32,
    pub start: u32,
    pub length: u32,
    pub kind: std::sync::Arc<str>,
}

fn decode(value: &Value, options: &SemanticOptions) -> Result<Vec<SemanticToken>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Missing semantic token data"))?;
    ensure!(data.len() % 5 == 0, "Incomplete semantic token");
    let (mut line, mut column) = (0u32, 0u32);
    let mut tokens: Vec<SemanticToken> = Vec::with_capacity(data.len() / 5);
    for chunk in data.chunks_exact(5) {
        let n = |i: usize| {
            chunk[i]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| anyhow!("Invalid semantic token integer"))
        };
        let delta = n(0)?;
        line = line
            .checked_add(delta)
            .ok_or_else(|| anyhow!("Semantic line overflow"))?;
        column = (if delta == 0 { column } else { 0 })
            .checked_add(n(1)?)
            .ok_or_else(|| anyhow!("Semantic column overflow"))?;
        let length = n(2)?;
        let kind = options
            .types
            .get(usize::try_from(n(3)?)?)
            .ok_or_else(|| anyhow!("Unknown semantic token type"))?;
        let _modifiers = n(4)?;
        ensure!(
            length > 0 && column.checked_add(length).is_some(),
            "Invalid semantic token length"
        );
        ensure!(
            tokens
                .last()
                .is_none_or(|last| last.line != line || last.start + last.length <= column),
            "Overlapping semantic tokens"
        );
        tokens.push(SemanticToken {
            line,
            start: column,
            length,
            kind: kind.clone(),
        });
    }
    Ok(tokens)
}

impl Server {
    pub fn semantic_tokens(
        &mut self,
        path: &Path,
        lines: (u32, u32),
        on: impl FnOnce(Result<Vec<SemanticToken>>) + Send + 'static,
    ) -> Result<RequestId> {
        let options = self
            .capabilities
            .semantic
            .clone()
            .ok_or_else(|| anyhow!("Semantic tokens unsupported"))?;
        // Prefer viewport range when available; no whole-document delta state is retained.
        let method = if options.range {
            "textDocument/semanticTokens/range"
        } else {
            "textDocument/semanticTokens/full"
        };
        let mut params = json!({"textDocument":{"uri":uri(path)}});
        if options.range {
            params["range"] = json!({"start":{"line":lines.0,"character":0},"end":{"line":lines.1,"character":0}});
        }
        self.call(method, params, move |answer| {
            on(answer
                .map_err(|e| anyhow!(e))
                .and_then(|v| decode(&v, &options)));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options() -> SemanticOptions {
        SemanticOptions {
            types: vec!["function".into()],
            full: true,
            range: false,
        }
    }
    #[test]
    fn decodes_relative_positions_and_rejects_malformed_or_overlapping_data() {
        let tokens = decode(
            &json!({"data":[2,4,3,0,0, 0,4,2,0,0, 1,0,1,0,0]}),
            &options(),
        )
        .unwrap();
        assert_eq!(
            tokens.iter().map(|t| (t.line, t.start)).collect::<Vec<_>>(),
            [(2, 4), (2, 8), (3, 0)]
        );
        for data in [
            json!([0]),
            json!([0, 0, 1, 9, 0]),
            json!([0, 0, 3, 0, 0, 0, 1, 1, 0, 0]),
            json!([0, 0, 0, 0, 0]),
            json!([0, -1, 2, 0, 0]),
        ] {
            assert!(decode(&json!({"data":data}), &options()).is_err());
        }
        assert!(decode(&Value::Null, &options()).unwrap().is_empty());
    }
}
