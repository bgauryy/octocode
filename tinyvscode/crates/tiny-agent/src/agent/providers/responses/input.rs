//! A request body as it goes out: on the Responses wire, each assistant row's output items listed
//! in its place, flat, the way `input` takes them. The body itself keeps one row per reply.
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::Value;

use super::output_items;
use crate::agent::Wire;

pub(in crate::agent) struct Sent<'a> {
    pub wire: Wire,
    pub body: &'a Value,
}

impl Serialize for Sent<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (Wire::OpenAiResponses, Value::Object(fields)) = (self.wire, self.body) else {
            return self.body.serialize(serializer);
        };
        let mut map = serializer.serialize_map(Some(fields.len()))?;
        for (key, value) in fields {
            if key == "input" {
                map.serialize_entry(key, &Input(value))?;
            } else {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

struct Input<'a>(&'a Value);

impl Serialize for Input<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Value::Array(rows) = self.0 else {
            return self.0.serialize(serializer);
        };
        let mut items = serializer.serialize_seq(None)?;
        for row in rows {
            match output_items(row) {
                Some(output) => {
                    for item in output {
                        items.serialize_element(item)?;
                    }
                }
                None => items.serialize_element(row)?,
            }
        }
        items.end()
    }
}
