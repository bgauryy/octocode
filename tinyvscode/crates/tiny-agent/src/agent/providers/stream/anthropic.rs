use super::{Context, Result, Value, bail, ensure, field, index, merge_usage};
use serde_json::json;

#[derive(Default)]
pub(super) struct Blocks {
    content: Vec<Value>,
    current: Option<Block>,
    usage: Value,
    stop: Option<String>,
    started: bool,
    done: bool,
}
struct Block {
    native: Value,
    text: String,
    signature: String,
    args: String,
}
impl Blocks {
    pub(super) fn push(&mut self, v: &Value) -> Result<(String, String)> {
        let mut visible = String::new();
        let mut thought = String::new();
        match field(v, "type")? {
            "message_start" => {
                ensure!(!self.started, "Repeated message start");
                self.started = true;
                merge_usage(&mut self.usage, &v["message"]["usage"]);
            }
            "content_block_start" => {
                ensure!(
                    self.started
                        && !self.done
                        && self.current.is_none()
                        && index(v)? == self.content.len(),
                    "Invalid streamed content block"
                );
                let native = v["content_block"].clone();
                let kind = field(&native, "type")?;
                let text = native[if kind == "thinking" {
                    "thinking"
                } else {
                    "text"
                }]
                .as_str()
                .unwrap_or_default()
                .to_owned();
                if kind == "text" {
                    visible.clone_from(&text);
                } else if kind == "thinking" {
                    thought.clone_from(&text);
                }
                let signature = native["signature"].as_str().unwrap_or_default().to_owned();
                self.current = Some(Block {
                    native,
                    text,
                    signature,
                    args: String::new(),
                });
            }
            "content_block_delta" => {
                ensure!(
                    index(v)? == self.content.len(),
                    "Invalid streamed block order"
                );
                let b = self
                    .current
                    .as_mut()
                    .context("Missing streamed content block")?;
                (visible, thought) = b.apply(&v["delta"])?;
            }
            "content_block_stop" => {
                ensure!(
                    index(v)? == self.content.len(),
                    "Invalid streamed block stop"
                );
                let mut b = self.current.take().context("Missing streamed block")?;
                match field(&b.native, "type")? {
                    "text" => b.native["text"] = Value::String(b.text),
                    "thinking" => {
                        b.native["thinking"] = Value::String(b.text);
                        b.native["signature"] = Value::String(b.signature);
                    }
                    "tool_use" if !b.args.is_empty() => {
                        b.native["input"] = serde_json::from_str(&b.args)
                            .map_err(|_| anyhow::anyhow!("Invalid streamed tool arguments"))?;
                    }
                    _ => {}
                }
                self.content.push(b.native);
            }
            "message_delta" => {
                ensure!(
                    self.started && self.current.is_none() && !self.done,
                    "Invalid message delta"
                );
                if let Some(reason) = v["delta"]["stop_reason"].as_str() {
                    self.stop = Some(reason.into());
                }
                merge_usage(&mut self.usage, &v["usage"]);
            }
            "message_stop" => {
                ensure!(
                    self.started && self.current.is_none() && !self.done,
                    "Invalid message stop"
                );
                self.done = true;
            }
            "error" => bail!("Provider stream failed"),
            _ => {}
        }
        Ok((visible, thought))
    }
    pub(super) fn finish(self) -> Result<Value> {
        ensure!(self.done, "Incomplete provider stream");
        Ok(
            json!({"content":self.content,"stop_reason":self.stop.context("Incomplete provider stream")?,"usage":self.usage}),
        )
    }
}

impl Block {
    fn apply(&mut self, d: &Value) -> Result<(String, String)> {
        let mut visible = String::new();
        let mut thought = String::new();
        match (field(&self.native, "type")?, field(d, "type")?) {
            ("text", "text_delta") => {
                visible.push_str(field(d, "text")?);
                self.text.push_str(&visible);
            }
            ("thinking", "thinking_delta") => {
                thought.push_str(field(d, "thinking")?);
                self.text.push_str(&thought);
            }
            ("thinking", "signature_delta") => self.signature.push_str(field(d, "signature")?),
            ("tool_use", "input_json_delta") => self.args.push_str(field(d, "partial_json")?),
            ("text", "citations_delta") => {
                if self.native.get("citations").is_none() {
                    self.native["citations"] = json!([]);
                }
                self.native["citations"]
                    .as_array_mut()
                    .context("Invalid streamed citations")?
                    .push(d["citation"].clone());
            }
            // The API adds delta types over time; one this client does not know carries
            // nothing it shows or replays.
            _ => {}
        }
        Ok((visible, thought))
    }
}
