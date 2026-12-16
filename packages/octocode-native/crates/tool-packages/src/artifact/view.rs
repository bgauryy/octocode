//! Views of registry JSON documents: only the fields a row reads, decoded
//! without building the rest into values. A project or version listing can
//! run to megabytes of fields no row states (every file of every PyPI
//! release, every field of every Composer release, every column of every
//! gem version); a view walks past them.
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

/// What a view keeps of a JSON value. A value of another shape than the one
/// named reads as `null`, which every reader treats as it treats a value of
/// the wrong shape (`get` and `as_*` answer `None`); an absent key stays
/// absent.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    /// The value whole.
    Whole,
    /// An object with only these keys, each value kept as its shape.
    Fields(&'static [(&'static str, Self)]),
    /// An object with every key, each value kept as the shape.
    Values(&'static Self),
    /// An array, each element kept as the shape.
    Each(&'static Self),
}

/// `body` decoded as `shape` keeps it; `None` when it is not JSON.
pub(crate) fn decode(shape: Shape, body: &[u8]) -> Option<Value> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let value = shape.deserialize(&mut deserializer).ok()?;
    deserializer.end().ok()?;
    Some(value)
}

impl<'de> DeserializeSeed<'de> for Shape {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        match self {
            Self::Whole => serde::Deserialize::deserialize(deserializer),
            shape => deserializer.deserialize_any(shape),
        }
    }
}

impl<'de> Visitor<'de> for Shape {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        match self {
            Self::Fields(fields) => {
                while let Some(key) = map.next_key::<String>()? {
                    match fields.iter().find(|(name, _)| *name == key) {
                        Some((_, shape)) => {
                            let value = map.next_value_seed(*shape)?;
                            out.insert(key, value);
                        }
                        None => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
            }
            Self::Values(shape) => {
                while let Some(key) = map.next_key::<String>()? {
                    let value = map.next_value_seed(*shape)?;
                    out.insert(key, value);
                }
            }
            Self::Whole | Self::Each(_) => {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                return Ok(Value::Null);
            }
        }
        Ok(Value::Object(out))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let Self::Each(shape) = self else {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            return Ok(Value::Null);
        };
        let mut out = Vec::with_capacity(seq.size_hint().unwrap_or_default());
        while let Some(value) = seq.next_element_seed(*shape)? {
            out.push(value);
        }
        Ok(Value::Array(out))
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
