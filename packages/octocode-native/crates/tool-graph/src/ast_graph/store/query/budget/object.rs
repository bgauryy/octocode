//! Stack-only JSON object accumulator applying lean provenance projection rules.
use super::inspectors::OriginInspector;
use super::parse_assessment::ParseAssessmentInspector;
use super::primitives::{FieldKind, KeyClassifier, LeanSizeError, Measured, json_str_units};
use super::recipient::RecipientInspector;
use super::sizer::LeanUtf16Sizer;

/// Stack-only accumulator for one JSON object under [`super::super::lean::project`].
pub(super) struct LeanObjectSizer {
    project: bool,
    pending_key: Option<(FieldKind, usize)>,
    pub(super) kept_units: usize,
    pub(super) kept_count: usize,
    has_id: bool,
    source_range: Option<(usize, bool)>,
    selection_byte_range: Option<usize>,
    binding_source_range: Option<usize>,
    source_origin: Option<(usize, bool)>,
    selection_origin: Option<(usize, bool)>,
    binding_origin: Option<(usize, bool)>,
    recipient: Option<(usize, bool)>,
    source_digest: Option<usize>,
    occurrence_id: Option<usize>,
    parse_assessment: Option<(usize, bool)>,
}

impl LeanObjectSizer {
    pub(super) const fn new(project: bool) -> Self {
        Self {
            project,
            pending_key: None,
            kept_units: 0,
            kept_count: 0,
            has_id: false,
            source_range: None,
            selection_byte_range: None,
            binding_source_range: None,
            source_origin: None,
            selection_origin: None,
            binding_origin: None,
            recipient: None,
            source_digest: None,
            occurrence_id: None,
            parse_assessment: None,
        }
    }

    pub(super) fn record_field<T: ?Sized + serde::Serialize>(
        &mut self,
        kind: FieldKind,
        key_units: usize,
        value: &T,
    ) -> Result<(), LeanSizeError> {
        if !self.project {
            let val = value.serialize(LeanUtf16Sizer { project: false })?;
            self.kept_units += key_units + 1 + val.units;
            self.kept_count += 1;
            return Ok(());
        }
        match kind {
            FieldKind::Id => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.has_id = true;
                self.kept_units += key_units + 1 + val.units;
                self.kept_count += 1;
            }
            FieldKind::SourceRange => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.source_range = Some((key_units + 1 + val.units, val.is_object));
            }
            FieldKind::SelectionByteRange => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.selection_byte_range = Some(key_units + 1 + val.units);
            }
            FieldKind::BindingSourceRange => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.binding_source_range = Some(key_units + 1 + val.units);
            }
            FieldKind::SourceOrigin => {
                let (units, is_plain) = value.serialize(OriginInspector)?;
                self.source_origin = Some((key_units + 1 + units, is_plain));
            }
            FieldKind::SelectionOrigin => {
                let (units, is_plain) = value.serialize(OriginInspector)?;
                self.selection_origin = Some((key_units + 1 + units, is_plain));
            }
            FieldKind::BindingOrigin => {
                let (units, is_plain) = value.serialize(OriginInspector)?;
                self.binding_origin = Some((key_units + 1 + units, is_plain));
            }
            FieldKind::Recipient => {
                let (units, origin_plain) = value.serialize(RecipientInspector)?;
                self.recipient = Some((key_units + 1 + units, origin_plain));
            }
            FieldKind::SourceDigest => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.source_digest = Some(key_units + 1 + val.units);
            }
            FieldKind::OccurrenceId => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.occurrence_id = Some(key_units + 1 + val.units);
            }
            FieldKind::ParseAssessment => {
                let (units, status_parsed) = value.serialize(ParseAssessmentInspector)?;
                self.parse_assessment = Some((key_units + 1 + units, status_parsed));
            }
            FieldKind::SourceEvidence => {
                let val = value.serialize(LeanUtf16Sizer { project: false })?;
                self.kept_units += key_units + 1 + val.units;
                self.kept_count += 1;
            }
            FieldKind::Status | FieldKind::Other => {
                let val = value.serialize(LeanUtf16Sizer { project: true })?;
                self.kept_units += key_units + 1 + val.units;
                self.kept_count += 1;
            }
        }
        Ok(())
    }

    pub(super) fn record_premeasured(
        &mut self,
        kind: FieldKind,
        key_units: usize,
        val: Measured,
        origin_plain: bool,
        recipient_origin_plain: bool,
        status_parsed: bool,
    ) {
        let entry_units = key_units + 1 + val.units;
        if !self.project {
            self.kept_units += entry_units;
            self.kept_count += 1;
            return;
        }
        match kind {
            FieldKind::Id => {
                self.has_id = true;
                self.kept_units += entry_units;
                self.kept_count += 1;
            }
            FieldKind::SourceRange => {
                self.source_range = Some((entry_units, val.is_object));
            }
            FieldKind::SelectionByteRange => {
                self.selection_byte_range = Some(entry_units);
            }
            FieldKind::BindingSourceRange => {
                self.binding_source_range = Some(entry_units);
            }
            FieldKind::SourceOrigin => {
                self.source_origin = Some((entry_units, origin_plain));
            }
            FieldKind::SelectionOrigin => {
                self.selection_origin = Some((entry_units, origin_plain));
            }
            FieldKind::BindingOrigin => {
                self.binding_origin = Some((entry_units, origin_plain));
            }
            FieldKind::Recipient => {
                self.recipient = Some((entry_units, recipient_origin_plain));
            }
            FieldKind::SourceDigest => {
                self.source_digest = Some(entry_units);
            }
            FieldKind::OccurrenceId => {
                self.occurrence_id = Some(entry_units);
            }
            FieldKind::ParseAssessment => {
                self.parse_assessment = Some((entry_units, status_parsed));
            }
            FieldKind::SourceEvidence | FieldKind::Status | FieldKind::Other => {
                self.kept_units += entry_units;
                self.kept_count += 1;
            }
        }
    }

    pub(super) fn finish(mut self) -> usize {
        if self.project {
            let origins_plain = self.source_origin.is_none_or(|(_, plain)| plain)
                && self.selection_origin.is_none_or(|(_, plain)| plain)
                && self.binding_origin.is_none_or(|(_, plain)| plain)
                && self.recipient.is_none_or(|(_, plain)| plain);

            if origins_plain {
                let site =
                    !self.has_id && self.source_range.is_some_and(|(_, is_object)| is_object);
                if site && let Some((units, _)) = self.source_range {
                    self.kept_units += units;
                    self.kept_count += 1;
                }
                if let Some((units, status_parsed)) = self.parse_assessment
                    && !status_parsed
                {
                    self.kept_units += units;
                    self.kept_count += 1;
                }
            } else {
                for slot in [
                    self.source_range.map(|(u, _)| u),
                    self.selection_byte_range,
                    self.binding_source_range,
                    self.source_origin.map(|(u, _)| u),
                    self.selection_origin.map(|(u, _)| u),
                    self.binding_origin.map(|(u, _)| u),
                    self.recipient.map(|(u, _)| u),
                    self.source_digest,
                    self.occurrence_id,
                    self.parse_assessment.map(|(u, _)| u),
                ]
                .into_iter()
                .flatten()
                {
                    self.kept_units += slot;
                    self.kept_count += 1;
                }
            }
        }
        2 + self.kept_units + self.kept_count.saturating_sub(1)
    }
}

impl serde::ser::SerializeMap for LeanObjectSizer {
    type Ok = Measured;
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
        Ok(Measured::object(self.finish()))
    }
}

impl serde::ser::SerializeStruct for LeanObjectSizer {
    type Ok = Measured;
    type Error = LeanSizeError;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.record_field(FieldKind::classify(key), json_str_units(key), value)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(Measured::object(self.finish()))
    }
}
