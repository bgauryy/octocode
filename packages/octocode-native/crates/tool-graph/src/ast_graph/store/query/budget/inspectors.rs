//! Scalar/compound field inspectors (`OriginInspector`, `StatusInspector`) and
//! `(usize, false)` compound wrappers.
use super::object::LeanObjectSizer;
use super::primitives::{LeanSizeError, float_units, int_units, json_str_units, uint_units};
use super::sizer::{LeanSeqSizer, LeanUtf16Sizer, VariantObjectSizer, VariantSeqSizer};

/// Measures an origin field raw (`OWN_EVIDENCE`) while checking `null | "identity"`.
pub(super) struct OriginInspector;

impl serde::Serializer for OriginInspector {
    type Ok = (usize, bool);
    type Error = LeanSizeError;
    type SerializeSeq = NonPlainWrapSeq;
    type SerializeTuple = NonPlainWrapSeq;
    type SerializeTupleStruct = NonPlainWrapSeq;
    type SerializeTupleVariant = NonPlainWrapVariantSeq;
    type SerializeMap = NonPlainWrapObject;
    type SerializeStruct = NonPlainWrapObject;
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
        LeanUtf16Sizer { project: false }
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
        LeanUtf16Sizer { project: false }
            .serialize_u128(v)
            .map(|m| (m.units, false))
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Ok((4, true));
        }
        float_units(v).map(|u| (u, false))
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0_u8; 4];
        let s = v.encode_utf8(&mut buf);
        Ok((json_str_units(s), s == "identity"))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(v), v == "identity"))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_bytes(v)
            .map(|m| (m.units, false))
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
        Ok((json_str_units(variant), variant == "identity"))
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
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_newtype_variant(name, variant_index, variant, value)
            .map(|m| (m.units, false))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        LeanUtf16Sizer { project: false }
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
        LeanUtf16Sizer { project: false }
            .serialize_tuple_variant(name, variant_index, variant, len)
            .map(NonPlainWrapVariantSeq)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_map(len)
            .map(NonPlainWrapObject)
    }

    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_struct(name, len)
            .map(NonPlainWrapObject)
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        LeanUtf16Sizer { project: false }
            .serialize_struct_variant(name, variant_index, variant, len)
            .map(NonPlainWrapVariantObject)
    }
}

/// Measures a `"status"` field under `project: true` while checking `== "parsed"`.
pub(super) struct StatusInspector;

impl serde::Serializer for StatusInspector {
    type Ok = (usize, bool);
    type Error = LeanSizeError;
    type SerializeSeq = NonPlainWrapSeq;
    type SerializeTuple = NonPlainWrapSeq;
    type SerializeTupleStruct = NonPlainWrapSeq;
    type SerializeTupleVariant = NonPlainWrapVariantSeq;
    type SerializeMap = NonPlainWrapObject;
    type SerializeStruct = NonPlainWrapObject;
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
        let s = v.encode_utf8(&mut buf);
        Ok((json_str_units(s), s == "parsed"))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok((json_str_units(v), v == "parsed"))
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
        Ok((json_str_units(variant), variant == "parsed"))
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
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_newtype_variant(name, variant_index, variant, value)
            .map(|m| (m.units, false))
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

    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_map(len)
            .map(NonPlainWrapObject)
    }

    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        LeanUtf16Sizer { project: true }
            .serialize_struct(name, len)
            .map(NonPlainWrapObject)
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

pub(super) struct NonPlainWrapSeq(pub(super) LeanSeqSizer);

impl serde::ser::SerializeSeq for NonPlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeSeq::end(self.0).map(|m| (m.units, false))
    }
}

impl serde::ser::SerializeTuple for NonPlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeTuple::serialize_element(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeTuple::end(self.0).map(|m| (m.units, false))
    }
}

impl serde::ser::SerializeTupleStruct for NonPlainWrapSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeTupleStruct::serialize_field(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeTupleStruct::end(self.0).map(|m| (m.units, false))
    }
}

pub(super) struct NonPlainWrapVariantSeq(pub(super) VariantSeqSizer);

impl serde::ser::SerializeTupleVariant for NonPlainWrapVariantSeq {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeTupleVariant::serialize_field(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeTupleVariant::end(self.0).map(|m| (m.units, false))
    }
}

pub(super) struct NonPlainWrapObject(LeanObjectSizer);

impl serde::ser::SerializeMap for NonPlainWrapObject {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_key<T: ?Sized + serde::Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        serde::ser::SerializeMap::serialize_key(&mut self.0, key)
    }

    fn serialize_value<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeMap::serialize_value(&mut self.0, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeMap::end(self.0).map(|m| (m.units, false))
    }
}

impl serde::ser::SerializeStruct for NonPlainWrapObject {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeStruct::serialize_field(&mut self.0, key, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeStruct::end(self.0).map(|m| (m.units, false))
    }
}

pub(super) struct NonPlainWrapVariantObject(pub(super) VariantObjectSizer);

impl serde::ser::SerializeStructVariant for NonPlainWrapVariantObject {
    type Ok = (usize, bool);
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeStructVariant::serialize_field(&mut self.0, key, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeStructVariant::end(self.0).map(|m| (m.units, false))
    }
}
