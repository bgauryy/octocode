//! Scalar UTF-16 unit measurements, error sentinel, and field-key classification
//! for zero-allocation lean row sizing.

#[derive(Clone, Copy, Debug)]
pub(super) struct Measured {
    pub(super) units: usize,
    pub(super) is_object: bool,
}

impl Measured {
    pub(super) const fn scalar(units: usize) -> Self {
        Self {
            units,
            is_object: false,
        }
    }

    pub(super) const fn object(units: usize) -> Self {
        Self {
            units,
            is_object: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum LeanSizeError {
    Fallback,
}

impl std::fmt::Display for LeanSizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("lean utf16 sizer fallback")
    }
}

impl std::error::Error for LeanSizeError {}

impl serde::ser::Error for LeanSizeError {
    fn custom<T: std::fmt::Display>(_msg: T) -> Self {
        Self::Fallback
    }
}

pub(super) fn json_str_units(text: &str) -> usize {
    octocode_engine::json_size::string_body_units(text) + 2
}

pub(super) const fn uint_units(value: u128) -> usize {
    match value.checked_ilog10() {
        Some(log) => log as usize + 1,
        None => 1,
    }
}

pub(super) const fn int_units(value: i128) -> usize {
    if value < 0 {
        1 + uint_units(value.unsigned_abs())
    } else {
        uint_units(value.unsigned_abs())
    }
}

pub(super) fn float_units(value: f64) -> Result<usize, LeanSizeError> {
    if !value.is_finite() {
        return Ok(4);
    }
    struct AsciiCounter(usize);
    impl std::io::Write for AsciiCounter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = AsciiCounter(0);
    serde_json::to_writer(&mut counter, &value).map_err(|_| LeanSizeError::Fallback)?;
    Ok(counter.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldKind {
    Id,
    SourceRange,
    SelectionByteRange,
    BindingSourceRange,
    SourceOrigin,
    SelectionOrigin,
    BindingOrigin,
    Recipient,
    SourceDigest,
    OccurrenceId,
    ParseAssessment,
    SourceEvidence,
    Status,
    Other,
}

impl FieldKind {
    pub(super) fn classify(key: &str) -> Self {
        match key {
            "id" => Self::Id,
            "sourceRange" => Self::SourceRange,
            "selectionByteRange" => Self::SelectionByteRange,
            "bindingSourceRange" => Self::BindingSourceRange,
            "sourceOrigin" => Self::SourceOrigin,
            "selectionOrigin" => Self::SelectionOrigin,
            "bindingOrigin" => Self::BindingOrigin,
            "recipient" => Self::Recipient,
            "sourceDigest" => Self::SourceDigest,
            "occurrenceId" => Self::OccurrenceId,
            "parseAssessment" => Self::ParseAssessment,
            "sourceEvidence" => Self::SourceEvidence,
            "status" => Self::Status,
            _ => Self::Other,
        }
    }
}

/// Classifies a map key and computes its quoted JSON UTF-16 length without allocating.
pub(super) struct KeyClassifier;

impl serde::Serializer for KeyClassifier {
    type Ok = (FieldKind, usize);
    type Error = LeanSizeError;
    type SerializeSeq = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeTuple = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeTupleStruct = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeTupleVariant = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeMap = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeStruct = serde::ser::Impossible<Self::Ok, Self::Error>;
    type SerializeStructVariant = serde::ser::Impossible<Self::Ok, Self::Error>;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, if v { 6 } else { 7 }))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, int_units(i128::from(v)) + 2))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, int_units(i128::from(v)) + 2))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, int_units(i128::from(v)) + 2))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, int_units(i128::from(v)) + 2))
    }

    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        i64::try_from(v)
            .map(|n| (FieldKind::Other, int_units(i128::from(n)) + 2))
            .map_err(|_| LeanSizeError::Fallback)
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, uint_units(u128::from(v)) + 2))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, uint_units(u128::from(v)) + 2))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, uint_units(u128::from(v)) + 2))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::Other, uint_units(u128::from(v)) + 2))
    }

    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        u64::try_from(v)
            .map(|n| (FieldKind::Other, uint_units(u128::from(n)) + 2))
            .map_err(|_| LeanSizeError::Fallback)
    }

    fn serialize_f32(self, _v: f32) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_f64(self, _v: f64) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0_u8; 4];
        let s = v.encode_utf8(&mut buf);
        Ok((FieldKind::classify(s), json_str_units(s)))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok((FieldKind::classify(v), json_str_units(v)))
    }

    fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_some<T: ?Sized + serde::Serialize>(
        self,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Err(LeanSizeError::Fallback)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(LeanSizeError::Fallback)
    }
}
