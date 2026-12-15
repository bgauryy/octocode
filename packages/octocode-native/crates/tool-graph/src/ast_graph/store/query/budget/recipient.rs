//! Raw (`OWN_EVIDENCE`) `"recipient"` sizer tracking whether nested
//! `"sourceOrigin"` stays plain (`null | "identity"`).
use super::inspectors::OriginInspector;
use super::object::LeanObjectSizer;
use super::primitives::{
    FieldKind, KeyClassifier, LeanSizeError, float_units, int_units, json_str_units, uint_units,
};
use super::sizer::{LeanSeqSizer, LeanUtf16Sizer};

/// Measures `"recipient"` raw (`OWN_EVIDENCE`), checking whether its `"sourceOrigin"` is plain.
pub(super) struct RecipientInspector;

pub(super) struct RecipientMapSizer {
    pending_key: Option<(FieldKind, usize)>,
    units: usize,
    count: usize,
    origin_plain: bool,
}

impl RecipientMapSizer {
    pub(super) const fn new() -> Self {
        Self {
            pending_key: None,
            units: 0,
            count: 0,
            origin_plain: true,
        }
    }

    fn record_field<T: ?Sized + serde::Serialize>(
        &mut self,
        kind: FieldKind,
        key_units: usize,
        value: &T,
    ) -> Result<(), LeanSizeError> {
        if kind == FieldKind::SourceOrigin {
            let (val_units, is_plain) = value.serialize(OriginInspector)?;
            self.origin_plain = is_plain;
            self.units += key_units + 1 + val_units;
            self.count += 1;
        } else {
            let val = value.serialize(LeanUtf16Sizer { project: false })?;
            self.units += key_units + 1 + val.units;
            self.count += 1;
        }
        Ok(())
    }

    pub(super) const fn finish(self) -> (usize, bool) {
        (
            2 + self.units + self.count.saturating_sub(1),
            self.origin_plain,
        )
    }
}

impl serde::ser::SerializeMap for RecipientMapSizer {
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

impl serde::ser::SerializeStruct for RecipientMapSizer {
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

pub(super) struct PlainWrapSeq(LeanSeqSizer);

impl serde::ser::SerializeSeq for PlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeSeq::end(self.0).map(|m| (m.units, true))
    }
}

impl serde::ser::SerializeTuple for PlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeTuple::serialize_element(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeTuple::end(self.0).map(|m| (m.units, true))
    }
}

impl serde::ser::SerializeTupleStruct for PlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeTupleStruct::serialize_field(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeTupleStruct::end(self.0).map(|m| (m.units, true))
    }
}

pub(super) struct RecipientVariantSeq {
    variant_kind: FieldKind,
    variant_key_units: usize,
    seq: LeanSeqSizer,
}

impl serde::ser::SerializeTupleVariant for RecipientVariantSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(&mut self.seq, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let payload = serde::ser::SerializeSeq::end(self.seq)?;
        let origin_plain = self.variant_kind != FieldKind::SourceOrigin;
        Ok((2 + self.variant_key_units + 1 + payload.units, origin_plain))
    }
}

pub(super) struct RecipientVariantObject {
    variant_kind: FieldKind,
    variant_key_units: usize,
    inner: LeanObjectSizer,
}

impl serde::ser::SerializeStructVariant for RecipientVariantObject {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeStruct::serialize_field(&mut self.inner, key, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let inner_units = self.inner.finish();
        let origin_plain = self.variant_kind != FieldKind::SourceOrigin;
        Ok((2 + self.variant_key_units + 1 + inner_units, origin_plain))
    }
}

impl serde::Serializer for RecipientInspector {
    type Ok = (usize, bool);
    type Error = LeanSizeError;
    type SerializeSeq = PlainWrapSeq;
    type SerializeTuple = PlainWrapSeq;
    type SerializeTupleStruct = PlainWrapSeq;
    type SerializeTupleVariant = RecipientVariantSeq;
    type SerializeMap = RecipientMapSizer;
    type SerializeStruct = RecipientMapSizer;
    type SerializeStructVariant = RecipientVariantObject;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok((if v { 4 } else { 5 }, true))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), true))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), true))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), true))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok((int_units(i128::from(v)), true))
    }

    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_i128(v)
            .map(|m| (m.units, true))
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), true))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), true))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), true))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok((uint_units(u128::from(v)), true))
    }

    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_u128(v)
            .map(|m| (m.units, true))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        float_units(v).map(|u| (u, true))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0_u8; 4];
        Ok((json_str_units(v.encode_utf8(&mut buf)), true))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(v), true))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_bytes(v)
            .map(|m| (m.units, true))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok((4, true))
    }

    fn serialize_some<T: ?Sized + serde::Serialize>(
        self,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok((4, true))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok((4, true))
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(variant), true))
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
        let mut map = RecipientMapSizer::new();
        map.record_field(FieldKind::classify(variant), json_str_units(variant), value)?;
        Ok(map.finish())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_seq(len)
            .map(PlainWrapSeq)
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
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(RecipientVariantSeq {
            variant_kind: FieldKind::classify(variant),
            variant_key_units: json_str_units(variant),
            seq: LeanSeqSizer {
                project: false,
                units: 0,
                count: 0,
            },
        })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(RecipientMapSizer::new())
    }

    fn serialize_struct(
        self,
        name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        if name.starts_with("$serde_json::private::") {
            return Err(LeanSizeError::Fallback);
        }
        Ok(RecipientMapSizer::new())
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Ok(RecipientVariantObject {
            variant_kind: FieldKind::classify(variant),
            variant_key_units: json_str_units(variant),
            inner: LeanObjectSizer::new(false),
        })
    }
}
