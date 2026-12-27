use super::{OutputMode, stdout_is_terminal};
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::error::tool_error_result;
use octocode_native::runtime::{ErrorClass, RuntimeError};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::exit::ExitClass;
use octocode_runtime_base::response::outcome::ToolOutcome;
use octocode_runtime_base::response::wire::wire_json;
use serde_json::{Value, json};
use std::io::{self, Write};

/// A finished tool call as printed: the warm server sends it whole, so a
/// call answers byte-for-byte alike in process and through the server.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Printed {
    /// The exit code of the call's [`ExitClass`].
    pub(super) exit: u8,
    /// What stdout gets: the serialized JSON (compact) or a view's lines,
    /// without a trailing newline.
    pub(super) body: String,
    /// Whether `body` is the serialized JSON (printed indented on a
    /// terminal) rather than a view's lines.
    pub(super) json: bool,
    /// A failed call's text when its body is the JSON envelope: the MCP
    /// stdio bridge's `stderr` beside it.
    pub(super) error_text: Option<String>,
    /// Text-mode notes for stderr (counts, pages, leads) beside line output.
    pub(super) notes: Option<String>,
    /// The saved request a `{"cursor":…}` call continued, beside a JSON
    /// body, which does not state it: `--all-pages` renders a walk that
    /// starts at a cursor from it, as a text body is ([`ToolOutcome::continued`]).
    pub(super) continued: Option<Value>,
}

impl Printed {
    /// The one projection of a finished call, always on stdout: its JSON,
    /// or its view when the result has one and JSON was not asked for; a
    /// rejected call's error envelope as JSON, or as the text of a failed
    /// row. `query` is the call's input: the line format reads whether it
    /// asked for context lines, from the request a cursor continued when
    /// the call was a continuation. `cwd` is the caller's directory (the
    /// client's, under the warm server): a root equal to it needs no note.
    pub(super) fn finish(
        tool: &str,
        result: Result<ToolOutcome, RuntimeError>,
        mode: impl Into<OutputMode>,
        query: &Value,
        cwd: Option<&std::path::Path>,
    ) -> Self {
        let mode = mode.into();
        let json_out = mode.json;
        match result {
            Ok(mut outcome) => {
                let exit = exit_code(outcome.exit_class());
                if mode.lean && outcome.failure.is_none() && !outcome.is_error() {
                    super::lean::project(
                        tool,
                        query,
                        outcome.continued.as_ref(),
                        &mut outcome.structured_content,
                    );
                }
                let query = outcome.continued.as_ref().unwrap_or(query);
                let structured = &outcome.structured_content;
                let mut printed = Self::reply(tool, structured, exit, json_out, query, cwd, || {
                    wire_json(structured)
                });
                if printed.json {
                    printed.continued.clone_from(&outcome.continued);
                }
                printed
            }
            // A rejected call states its outcome on stdout as a failed row
            // does: stdout alone tells it from an empty answer.
            Err(error) => {
                let projected = tool_error_result(tool, &error);
                let (body, error_text) = if json_out {
                    // The text beside the JSON is for a person's terminal:
                    // a value in it prints as data, never as a control code.
                    (
                        wire_json(&projected.envelope),
                        Some(super::lines::printable_text(&projected.text)),
                    )
                } else {
                    (super::lines::rejected(&projected.envelope), None)
                };
                Self {
                    exit: exit_code(error.exit_class()),
                    body,
                    json: json_out,
                    error_text,
                    notes: None,
                    continued: None,
                }
            }
        }
    }

    /// A tool's reply (`structured`, a result envelope) as printed: its view
    /// when it has one and JSON was not asked for, else `compact`, its JSON.
    /// Text prints each row's content, then the facts that decide "am I
    /// done" ([`super::lines::render`]). `query` is the call as it ran.
    pub(super) fn reply(
        tool: &str,
        structured: &Value,
        exit: u8,
        json_out: bool,
        query: &Value,
        cwd: Option<&std::path::Path>,
        compact: impl FnOnce() -> String,
    ) -> Self {
        let view = ToolId::from_name(tool)
            .filter(|_| !json_out)
            .and_then(|id| super::lines::render(id, structured, query, cwd));
        let (body, json, notes) = match view {
            Some(text) => (
                text.out,
                false,
                Some(text.notes).filter(|notes| !notes.is_empty()),
            ),
            None => (compact(), true, None),
        };
        Self {
            exit,
            body,
            json,
            error_text: None,
            notes,
            continued: None,
        }
    }

    /// The warm server's reply line: `{exit, body, json[, errorText,
    /// notes, continued]}`.
    #[cfg(unix)]
    pub(super) fn to_json(&self) -> Value {
        let mut reply = json!({"exit": self.exit, "body": self.body, "json": self.json});
        if let Some(text) = &self.error_text {
            reply["errorText"] = json!(text);
        }
        if let Some(notes) = &self.notes {
            reply["notes"] = json!(notes);
        }
        if let Some(continued) = &self.continued {
            reply["continued"] = continued.clone();
        }
        reply
    }

    /// Frame a plain JSON reply without double-escaping `body` as a JSON string.
    /// Returns `None` when the reply is text or carries optional metadata fields.
    #[cfg(unix)]
    pub(super) fn to_raw_line(&self, notices: &[String]) -> Option<Vec<u8>> {
        if !self.json
            || self.error_text.is_some()
            || self.notes.is_some()
            || self.continued.is_some()
            || !notices.is_empty()
            || self.body.is_empty()
            || self.body.contains(['\n', '\r'])
        {
            return None;
        }
        let prefix = format!(
            "{{\"exit\":{},\"json\":true,\"notices\":[],\"rawBody\":",
            self.exit
        );
        let mut raw = Vec::with_capacity(prefix.len() + self.body.len() + 2);
        raw.extend_from_slice(prefix.as_bytes());
        raw.extend_from_slice(self.body.as_bytes());
        raw.extend_from_slice(b"}\n");
        Some(raw)
    }

    /// A reply line read back; `None` when it is not one.
    #[cfg(unix)]
    pub(super) fn from_json(mut reply: Value) -> Option<Self> {
        Some(Self {
            exit: u8::try_from(reply["exit"].as_u64()?).ok()?,
            body: match reply["body"].take() {
                Value::String(body) => body,
                Value::Null => match reply["rawBody"].take() {
                    Value::Null => return None,
                    raw => serde_json::to_string(&raw).ok()?,
                },
                _ => return None,
            },
            json: reply["json"].as_bool()?,
            error_text: match reply["errorText"].take() {
                Value::String(text) => Some(text),
                Value::Null => None,
                _ => return None,
            },
            notes: match reply["notes"].take() {
                Value::String(text) => Some(text),
                Value::Null => None,
                _ => return None,
            },
            continued: match reply["continued"].take() {
                Value::Null => None,
                continued => Some(continued),
            },
        })
    }

    /// Print the body as the call asked (JSON or its view); a failed write
    /// (other than a closed pipe) is exit 5.
    pub(super) fn print(&self) -> u8 {
        let printed = if self.json {
            write_serialized_json(&self.body)
        } else {
            let printed = if self.body.is_empty() {
                0
            } else {
                write_text(&self.body)
            };
            if let Some(notes) = &self.notes {
                let _ = io::stdout().lock().flush();
                eprintln!("{notes}");
            }
            printed
        };
        if printed == 0 { self.exit } else { printed }
    }
}

pub(super) fn exit_code(class: ExitClass) -> u8 {
    match class {
        ExitClass::Success => 0,
        ExitClass::Empty => 1,
        ExitClass::Failed(ErrorClass::CorrectInput) => 2,
        ExitClass::Failed(ErrorClass::Refused) => 4,
        ExitClass::Failed(ErrorClass::Unservable) => 5,
        ExitClass::Failed(ErrorClass::Restart) => 6,
        ExitClass::Failed(ErrorClass::Transient) => 7,
    }
}

pub(in super::super) fn write_text(text: &str) -> u8 {
    let text = text.strip_suffix('\n').unwrap_or(text);
    match writeln!(io::stdout().lock(), "{text}") {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(_) => 5,
    }
}

pub(in super::super) fn write_err(text: &str) -> u8 {
    let text = text.strip_suffix('\n').unwrap_or(text);
    match writeln!(io::stderr().lock(), "{text}") {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(_) => 5,
    }
}

/// Print JSON on stdout: the one writer of every JSON answer, indented for a
/// terminal and one compact line on a pipe.
pub(in super::super) fn write_json(value: &Value) -> u8 {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let written = write_json_to(&mut out, value, stdout_is_terminal());
    let result = match written {
        Ok(()) => writeln!(out).and_then(|()| out.flush()),
        Err(error) if error.is_io() => {
            return if io::Error::from(error).kind() == io::ErrorKind::BrokenPipe {
                0
            } else {
                5
            };
        }
        Err(_) => return 5,
    };
    match result {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(_) => 5,
    }
}

fn write_json_to(writer: &mut impl Write, value: &Value, terminal: bool) -> serde_json::Result<()> {
    if terminal {
        serde_json::to_writer_pretty(writer, value)
    } else {
        serde_json::to_writer(writer, value)
    }
}

/// Where a CLI call's progress lines (a build's stages, a rate-limit wait, a
/// language server starting) go: to stderr as notes when it is a `terminal`,
/// for a person watching the call; nowhere otherwise, since a program reading
/// the streams gets them only when the call ends, beside the result that
/// already says what it needs. MCP relays progress by its own token.
pub(super) fn progress_printer(terminal: bool) -> Option<impl Fn(&str) + Send + Sync + 'static> {
    terminal.then_some(|line: &str| eprintln!("{}", octocode_io::notice::as_note(line)))
}

pub(super) fn stderr_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stderr().is_terminal()
}

/// A command's own failure (not a tool call's): the `{error, errorCode,
/// errorClass}` envelope tool errors use, on stdout in JSON mode, else the message on
/// stderr. Every code is a declared `errorCodes` entry.
pub(super) fn emit_error(code: ErrorCode, message: &str, mode: impl Into<OutputMode>) {
    let mode = mode.into();
    let envelope = error_envelope(code, message, &[]);
    if mode.json {
        write_json(&envelope);
    }
    if !mode.json {
        eprintln!("{}", envelope["error"].as_str().unwrap_or_default());
    }
}

/// The `{error, errorCode[, details]}` envelope of a command's own failure,
/// with secrets scrubbed from every line.
pub(super) fn error_envelope(code: ErrorCode, message: &str, details: &[&str]) -> Value {
    use octocode_runtime_base::security::scrub_error_text;
    let details = details.iter().map(|line| scrub_error_text(line)).collect();
    let mut envelope =
        octocode_runtime_base::contracts::tool_error(&scrub_error_text(message), details);
    envelope["errorCode"] = json!(code);
    envelope["errorClass"] = json!(octocode_runtime_base::id::error_codes::class(code));
    envelope
}

/// Print JSON already serialized compactly (a tool call's body, which the
/// warm server sends as text) as [`write_json`] does: unchanged on a pipe,
/// and pretty-formatted directly on a terminal without constructing an
/// intermediate [`serde_json::Value`] tree.
pub(super) fn write_serialized_json(compact: &str) -> u8 {
    if !stdout_is_terminal() {
        return write_text(compact);
    }
    match pretty_serialized_json(compact) {
        Ok(pretty) => write_text(&pretty),
        Err(_) => write_text(compact),
    }
}

/// Stream serialized JSON directly through [`serde_json::Deserializer`] into
/// [`serde_json::Serializer::pretty`] without building a [`serde_json::Value`]
/// DOM tree.
pub(super) fn pretty_serialized_json(compact: &str) -> serde_json::Result<String> {
    let mut de = serde_json::Deserializer::from_str(compact);
    let mut out = Vec::with_capacity(compact.len());
    {
        let mut ser = serde_json::Serializer::pretty(&mut out);
        transcode_json(&mut de, &mut ser)?;
    }
    de.end()?;
    String::from_utf8(out).map_err(serde::ser::Error::custom)
}

fn transcode_json<'de, D, S>(de: D, ser: S) -> Result<S::Ok, S::Error>
where
    D: serde::Deserializer<'de>,
    S: serde::Serializer,
{
    match de.deserialize_any(TranscodeVisitor(ser)) {
        Ok(result) => result,
        Err(err) => Err(serde::ser::Error::custom(err)),
    }
}

struct TranscodeValue<D>(std::cell::RefCell<Option<D>>);

impl<D> TranscodeValue<D> {
    fn new(de: D) -> Self {
        Self(std::cell::RefCell::new(Some(de)))
    }
}

impl<'de, D: serde::Deserializer<'de>> serde::Serialize for TranscodeValue<D> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Some(de) = self.0.borrow_mut().take() else {
            return Err(serde::ser::Error::custom(
                "transcode value serialized twice",
            ));
        };
        transcode_json(de, serializer)
    }
}

struct SeqElem<'a, S>(&'a mut S);

impl<'de, S: serde::ser::SerializeSeq> serde::de::DeserializeSeed<'de> for SeqElem<'_, S> {
    type Value = Result<(), S::Error>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        Ok(self.0.serialize_element(&TranscodeValue::new(deserializer)))
    }
}

struct MapKey<'a, S>(&'a mut S);

impl<'de, S: serde::ser::SerializeMap> serde::de::DeserializeSeed<'de> for MapKey<'_, S> {
    type Value = Result<(), S::Error>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        Ok(self.0.serialize_key(&TranscodeValue::new(deserializer)))
    }
}

struct MapVal<'a, S>(&'a mut S);

impl<'de, S: serde::ser::SerializeMap> serde::de::DeserializeSeed<'de> for MapVal<'_, S> {
    type Value = Result<(), S::Error>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        Ok(self.0.serialize_value(&TranscodeValue::new(deserializer)))
    }
}

struct TranscodeVisitor<S>(S);

impl<'de, S: serde::Serializer> serde::de::Visitor<'de> for TranscodeVisitor<S> {
    type Value = Result<S::Ok, S::Error>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("any valid JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(self.0.serialize_bool(v))
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(self.0.serialize_i64(v))
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(self.0.serialize_u64(v))
    }

    fn visit_i128<E: serde::de::Error>(self, v: i128) -> Result<Self::Value, E> {
        Ok(self.0.serialize_i128(v))
    }

    fn visit_u128<E: serde::de::Error>(self, v: u128) -> Result<Self::Value, E> {
        Ok(self.0.serialize_u128(v))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(self.0.serialize_f64(v))
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(self.0.serialize_str(v))
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(self.0.serialize_unit())
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(self.0.serialize_none())
    }

    fn visit_some<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        use serde::ser::SerializeSeq;
        let mut s = match self.0.serialize_seq(seq.size_hint()) {
            Ok(s) => s,
            Err(err) => return Ok(Err(err)),
        };
        while let Some(res) = seq.next_element_seed(SeqElem(&mut s))? {
            if let Err(err) = res {
                return Ok(Err(err));
            }
        }
        Ok(s.end())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        use serde::ser::SerializeMap;
        let mut m = match self.0.serialize_map(map.size_hint()) {
            Ok(m) => m,
            Err(err) => return Ok(Err(err)),
        };
        while let Some(res) = map.next_key_seed(MapKey(&mut m))? {
            if let Err(err) = res {
                return Ok(Err(err));
            }
            if let Err(err) = map.next_value_seed(MapVal(&mut m))? {
                return Ok(Err(err));
            }
        }
        Ok(m.end())
    }
}

/// `value` as printed on a `terminal` (indented) or a pipe (one line).
#[cfg(test)]
pub(super) fn json_text(value: &Value, terminal: bool) -> serde_json::Result<String> {
    let mut buf = Vec::new();
    write_json_to(&mut buf, value, terminal)?;
    String::from_utf8(buf).map_err(serde::ser::Error::custom)
}

#[cfg(test)]
mod tests;
