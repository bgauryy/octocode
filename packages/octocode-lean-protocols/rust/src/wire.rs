use serde::Serialize;
use serde_json::{Serializer, Value, ser::Formatter};
use std::io::{self, Write};

struct JsNumbers;

impl Formatter for JsNumbers {
    fn write_f64<W: Write + ?Sized>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(ryu_js::Buffer::new().format_finite(value).as_bytes())
    }
}

/// Serialize an exported schema with the same decimal and exponent spelling as
/// JSON.stringify. Preserve native integer precision and the input's key order.
pub fn stringify_schema(value: &Value) -> String {
    let mut serializer = Serializer::with_formatter(Vec::new(), JsNumbers);
    if value.serialize(&mut serializer).is_err() {
        return value.to_string();
    }
    String::from_utf8(serializer.into_inner()).unwrap_or_else(|_| value.to_string())
}
