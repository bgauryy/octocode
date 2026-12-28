//! Primary `serde::Serializer` and sequence/variant accumulators for
//! zero-allocation UTF-16 JSON measurement under lean projection.
use super::object::LeanObjectSizer;
use super::parse_assessment::ParseAssessmentMapSizer;
use super::primitives::{
    FieldKind, LeanSizeError, Measured, float_units, int_units, json_str_units, uint_units,
};
use super::recipient::RecipientMapSizer;

/// Zero-allocation `serde::Serializer` computing exact UTF-16 JSON size
/// under [`super::super::lean::project`] (`project: true`) or raw (`project: false`).
#[derive(Clone, Copy)]
pub(super) struct LeanUtf16Sizer {
    pub(super) project: bool,
}

impl serde::Serializer for LeanUtf16Sizer {
    type Ok = Measured;
    type Error = LeanSizeError;
    type SerializeSeq = LeanSeqSizer;
    type SerializeTuple = LeanSeqSizer;
    type SerializeTupleStruct = LeanSeqSizer;
    type SerializeTupleVariant = VariantSeqSizer;
    type SerializeMap = LeanObjectSizer;
    type SerializeStruct = LeanObjectSizer;
    type SerializeStructVariant = VariantObjectSizer;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(if v { 4 } else { 5 }))
    }

    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(int_units(i128::from(v))))
    }

    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(int_units(i128::from(v))))
    }

    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(int_units(i128::from(v))))
    }

    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(int_units(i128::from(v))))
    }

    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        i64::try_from(v)
            .map(|n| Measured::scalar(int_units(i128::from(n))))
            .map_err(|_| LeanSizeError::Fallback)
    }

    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(uint_units(u128::from(v))))
    }

    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(uint_units(u128::from(v))))
    }

    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(uint_units(u128::from(v))))
    }

    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(uint_units(u128::from(v))))
    }

    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        u64::try_from(v)
            .map(|n| Measured::scalar(uint_units(u128::from(n))))
            .map_err(|_| LeanSizeError::Fallback)
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        float_units(v).map(Measured::scalar)
    }

    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        let mut buf = [0_u8; 4];
        Ok(Measured::scalar(json_str_units(v.encode_utf8(&mut buf))))
    }

    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(json_str_units(v)))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        if v.is_empty() {
            return Ok(Measured::scalar(2));
        }
        let elems: usize = v.iter().map(|&b| uint_units(u128::from(b))).sum();
        Ok(Measured::scalar(2 + elems + (v.len() - 1)))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(4))
    }

    fn serialize_some<T: ?Sized + serde::Serialize>(
        self,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(4))
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(4))
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(json_str_units(variant)))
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
        let mut obj = LeanObjectSizer::new(self.project);
        obj.record_field(FieldKind::classify(variant), json_str_units(variant), value)?;
        Ok(Measured::object(obj.finish()))
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(LeanSeqSizer {
            project: self.project,
            units: 0,
            count: 0,
        })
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
        let variant_kind = FieldKind::classify(variant);
        let child_project = self.project
            && !matches!(
                variant_kind,
                FieldKind::SourceEvidence
                    | FieldKind::SourceOrigin
                    | FieldKind::SelectionOrigin
                    | FieldKind::BindingOrigin
                    | FieldKind::Recipient
            );
        Ok(VariantSeqSizer {
            outer_project: self.project,
            variant_kind,
            variant_key_units: json_str_units(variant),
            seq: LeanSeqSizer {
                project: child_project,
                units: 0,
                count: 0,
            },
        })
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(LeanObjectSizer::new(self.project))
    }

    fn serialize_struct(
        self,
        name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        if name.starts_with("$serde_json::private::") {
            return Err(LeanSizeError::Fallback);
        }
        Ok(LeanObjectSizer::new(self.project))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        let variant_kind = FieldKind::classify(variant);
        Ok(VariantObjectSizer {
            outer_project: self.project,
            variant_kind,
            variant_key_units: json_str_units(variant),
            inner: VariantInnerObject::for_kind(self.project, variant_kind),
        })
    }
}

pub(super) struct LeanSeqSizer {
    pub(super) project: bool,
    pub(super) units: usize,
    pub(super) count: usize,
}

impl serde::ser::SerializeSeq for LeanSeqSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        let m = value.serialize(LeanUtf16Sizer {
            project: self.project,
        })?;
        self.units += m.units;
        self.count += 1;
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::scalar(
            2 + self.units + self.count.saturating_sub(1),
        ))
    }
}

impl serde::ser::SerializeTuple for LeanSeqSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_element<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeSeq::end(self)
    }
}

impl serde::ser::SerializeTupleStruct for LeanSeqSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        serde::ser::SerializeSeq::end(self)
    }
}

pub(super) struct VariantSeqSizer {
    outer_project: bool,
    variant_kind: FieldKind,
    variant_key_units: usize,
    seq: LeanSeqSizer,
}

impl serde::ser::SerializeTupleVariant for VariantSeqSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        value: &T,
    ) -> Result<(), Self::Error> {
        serde::ser::SerializeSeq::serialize_element(&mut self.seq, value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let payload = serde::ser::SerializeSeq::end(self.seq)?;
        let mut outer = LeanObjectSizer::new(self.outer_project);
        outer.record_premeasured(
            self.variant_kind,
            self.variant_key_units,
            payload,
            false,
            true,
            false,
        );
        Ok(Measured::object(outer.finish()))
    }
}

enum VariantInnerObject {
    Standard(LeanObjectSizer),
    Recipient(RecipientMapSizer),
    ParseAssessment(ParseAssessmentMapSizer),
}

impl VariantInnerObject {
    fn for_kind(outer_project: bool, kind: FieldKind) -> Self {
        if !outer_project {
            return Self::Standard(LeanObjectSizer::new(false));
        }
        match kind {
            FieldKind::Recipient => Self::Recipient(RecipientMapSizer::new()),
            FieldKind::ParseAssessment => Self::ParseAssessment(ParseAssessmentMapSizer::new()),
            FieldKind::SourceEvidence
            | FieldKind::SourceOrigin
            | FieldKind::SelectionOrigin
            | FieldKind::BindingOrigin => Self::Standard(LeanObjectSizer::new(false)),
            _ => Self::Standard(LeanObjectSizer::new(true)),
        }
    }
}

pub(super) struct VariantObjectSizer {
    outer_project: bool,
    variant_kind: FieldKind,
    variant_key_units: usize,
    inner: VariantInnerObject,
}

impl serde::ser::SerializeStructVariant for VariantObjectSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        match &mut self.inner {
            VariantInnerObject::Standard(obj) => {
                serde::ser::SerializeStruct::serialize_field(obj, key, value)
            }
            VariantInnerObject::Recipient(rec) => {
                serde::ser::SerializeStruct::serialize_field(rec, key, value)
            }
            VariantInnerObject::ParseAssessment(pa) => {
                serde::ser::SerializeStruct::serialize_field(pa, key, value)
            }
        }
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        let mut outer = LeanObjectSizer::new(self.outer_project);
        match self.inner {
            VariantInnerObject::Standard(obj) => {
                outer.record_premeasured(
                    self.variant_kind,
                    self.variant_key_units,
                    Measured::object(obj.finish()),
                    false,
                    true,
                    false,
                );
            }
            VariantInnerObject::Recipient(rec) => {
                let (units, origin_plain) = rec.finish();
                outer.record_premeasured(
                    self.variant_kind,
                    self.variant_key_units,
                    Measured::object(units),
                    false,
                    origin_plain,
                    false,
                );
            }
            VariantInnerObject::ParseAssessment(pa) => {
                let (units, status_parsed) = pa.finish();
                outer.record_premeasured(
                    self.variant_kind,
                    self.variant_key_units,
                    Measured::object(units),
                    false,
                    true,
                    status_parsed,
                );
            }
        }
        Ok(Measured::object(outer.finish()))
    }
}
