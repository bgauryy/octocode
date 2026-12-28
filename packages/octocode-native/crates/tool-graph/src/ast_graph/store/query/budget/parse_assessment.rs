//! Projected `"parseAssessment"` sizer tracking whether `"status" == "parsed"`.
use super::inspectors::{
    NonPlainWrapSeq, NonPlainWrapVariantObject, NonPlainWrapVariantSeq, StatusInspector,
};
use super::object::LeanObjectSizer;
use super::primitives::{
    FieldKind, KeyClassifier, LeanSizeError, float_units, int_units, json_str_units, uint_units,
};
use super::sizer::LeanUtf16Sizer;

/// Measures `"parseAssessment"` under `project: true`, checking whether `"status" == "parsed"`.
pub(super) struct ParseAssessmentInspector;

pub(super) struct ParseAssessmentMapSizer {
    inner: LeanObjectSizer,
    pending_key: Option<(FieldKind, usize)>,
    status_parsed: bool,
}

impl ParseAssessmentMapSizer {
    pub(super) const fn new() -> Self {
        Self {
            inner: LeanObjectSizer::new(true),
            pending_key: None,
            status_parsed: false,
        }
    }

    fn record_field<T: ?Sized + serde::Serialize>(
        &mut self,
        kind: FieldKind,
        key_units: usize,
        value: &T,
    ) -> Result<(), LeanSizeError> {
        if kind == FieldKind::Status {
            let (val_units, is_parsed) = value.serialize(StatusInspector)?;
            self.status_parsed = is_parsed;
            self.inner.kept_units += key_units + 1 + val_units;
            self.inner.kept_count += 1;
            Ok(())
        } else {
            self.inner.record_field(kind, key_units, value)
        }
    }

    pub(super) fn finish(self) -> (usize, bool) {
        (self.inner.finish(), self.status_parsed)
    }
}

impl serde::ser::SerializeMap for ParseAssessmentMapSizer {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_key<T: ?Sized + serde::Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        self.pending_key = Some(key.serialize(KeyClassifier)?);
        Ok(())
    }

    fn serialize_value<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        let (kind, key_units) = self.pending_key.take().ok_or(LeanSizeError::Fallback)?;
        self.record_field(kind, key_units, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(self.finish())
    }
}

impl serde::ser::SerializeStruct for ParseAssessmentMapSizer {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.record_field(FieldKind::classify(key), json_str_units(key), value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(self.finish())
    }
}

impl serde::Serializer for ParseAssessmentInspector {
    type Ok = (usize, bool);
    type Error = LeanSizeError;
    type SerializeSeq = NonPlainWrapSeq;
    type SerializeTuple = NonPlainWrapSeq;
    type SerializeTupleStruct = NonPlainWrapSeq;
    type SerializeTupleVariant = NonPlainWrapVariantSeq;
    type SerializeMap = ParseAssessmentMapSizer;
    type SerializeStruct = ParseAssessmentMapSizer;
    type SerializeStructVariant = NonPlainWrapVariantObject;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok((if v { 4 } else { 5 }, false))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), false))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), false))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), false))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), false))
    }

    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_i128(v)
            .map(|m| (m.units, false))
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), false))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), false))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), false))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), false))
    }

    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_u128(v)
            .map(|m| (m.units, false))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        float_units(v).map(|u| (u, false))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0_u8; 4];
        Ok((json_str_units(v.encode_utf8(&mut buf)), false))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(v), false))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_bytes(v)
            .map(|m| (m.units, false))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok((4, false))
    }

    fn serialize_some<T: ?Sized + serde::Serialize>(
        self,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok((4, false))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok((4, false))
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(variant), false))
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
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        let mut map = ParseAssessmentMapSizer::new();
        map.record_field(FieldKind::classify(variant), json_str_units(variant), value)?;
        Ok(map.finish())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_seq(len)
            .map(NonPlainWrapSeq)
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_tuple_variant(name, variant_index, variant, len)
            .map(NonPlainWrapVariantSeq)
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(ParseAssessmentMapSizer::new())
    }

    fn serialize_struct(
        self,
        name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        if name.starts_with("$serde_json::private::") {
            return Err(LeanSizeError::Fallback);
        }
        Ok(ParseAssessmentMapSizer::new())
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_struct_variant(name, variant_index, variant, len)
            .map(NonPlainWrapVariantObject)
    }
}
