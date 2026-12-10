//! The one paging rule of a list answer: a page ends at `limit` rows or at
//! the response budget, whichever comes first, on every surface. The budget
//! is the row's share of the response page: the answer is measured as the
//! response delivers it (inside its result row, each continuation as the
//! issued cursor call), so a page holds every whole row that fits, the cut
//! rows stay reachable through `next`, and `pagination.total` still counts
//! the whole set. The shared response pager delivers declared sibling
//! evidence arrays that keep the first row above its response budget.
use super::*;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::id::ToolId;

fn chars(value: &Value) -> usize {
    octocode_engine::json_size::utf16_units_or(value, usize::MAX)
}

/// Response chars around one row's `data`: the envelope and the row's own
/// wrapper (`{"index":…,"data":…}`), measured with empty data.
fn frame_chars() -> usize {
    let frame = octocode_runtime_base::response::rows::envelope(
        ToolId::GraphQuery,
        vec![octocode_runtime_base::response::rows::result_row(
            0,
            json!({}),
            None,
        )],
    );
    // The empty `data` is `{}`, which the answer replaces.
    chars(&frame).saturating_sub(2)
}

/// An answer's size as the response delivers it: inside its result row, with
/// each continuation it states as the call publication puts in its place
/// (`next.<channel>`, an issued cursor of the published width).
fn size(output: &GraphOutput) -> usize {
    let size = chars(&output.value).saturating_add(frame_chars());
    size.saturating_add(next_chars(output))
}

fn next_chars(output: &GraphOutput) -> usize {
    if output.next.is_empty() {
        return 0;
    }
    let next = output
        .next
        .iter()
        .map(|(channel, _)| {
            let call = octocode_runtime_base::response::result::Continuation::cursor(
                ToolId::GraphQuery.as_str(),
                octocode_runtime_base::response::cursor::issued::placeholder(),
            );
            (channel.name(), call)
        })
        .collect::<Map<_, _>>();
    // `,"next":{…}` after the answer's last field.
    chars(&json!({ "next": next })).saturating_sub(2) + 1
}

impl Graph {
    /// Cuts a list answer's rows to the response budget: the largest prefix
    /// (at least one row, so a walk always moves) whose whole answer, its
    /// `sourceEvidence` closure and `next` included, fits.
    pub(super) fn fit_page(
        &self,
        output: &mut GraphOutput,
        options: &QueryOptions,
        cancel: &dyn CancellationCheck,
    ) -> Result<(), GraphOutput> {
        let Some(budget) = self.page_budget else {
            return Ok(());
        };
        let Some(total) = output.value["pagination"]["total"].as_u64() else {
            return Ok(());
        };
        let mut delivered = size(output);
        if delivered <= budget {
            return Ok(());
        }
        let mut rows = match output.value.get_mut("rows") {
            Some(Value::Array(rows)) if rows.len() > 1 => std::mem::take(rows),
            _ => return Ok(()),
        };
        let total = octocode_engine::num::saturating_usize(total);
        // The window already fits its row budget. Without a source closure or
        // cycle previews only the suffix, pagination and next calls can change.
        if output.value.get("sourceEvidence").is_none()
            && !output
                .next
                .iter()
                .any(|(channel, _)| matches!(channel, Channel::Cycle(_)))
        {
            let header = |out: &GraphOutput| chars(&out.value["pagination"]) + next_chars(out);
            let mut previous_header = header(output);
            while rows.len() > 1
                && delivered > budget
                && let Some(removed) = rows.pop()
            {
                cancel
                    .check()
                    .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
                settle_count(output, options, total, rows.len(), Vec::new());
                let current_header = header(output);
                delivered = delivered - previous_header - chars(&removed) - 1 + current_header;
                previous_header = current_header;
            }
            output.value["rows"] = Value::Array(rows);
            return Ok(());
        }
        let mut page = |keep: usize| -> Result<usize, GraphOutput> {
            output.value["rows"] = Value::Array(rows[..keep].to_vec());
            settle(output, options, total);
            if let Some(object) = output.value.as_object_mut() {
                object.remove("sourceEvidence");
            }
            self.close_sources(output, cancel)?;
            Ok(size(output))
        };
        // The answer grows with every kept row: bisect for the last fit.
        let (mut fits, mut over) = (1, rows.len());
        while fits + 1 < over {
            let middle = fits + (over - fits) / 2;
            if page(middle)? <= budget {
                fits = middle;
            } else {
                over = middle;
            }
        }
        page(fits)?;
        Ok(())
    }
}

/// A window's budget: the characters its rows may take, each row counted as
/// the answer delivers it. The lean view ([`super::lean::project`]) drops
/// plain provenance after the window, so a lean answer counts its rows lean;
/// counting them whole would stop the window at a fraction of the page.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowBudget {
    pub(super) chars: usize,
    lean: bool,
    /// The page states once a value every row shares ([`super::shape`]):
    /// a row is counted without the values it may share.
    shared: bool,
}

impl RowBudget {
    /// The budget of a page whose rows state shared values once.
    pub(super) const fn sharing(self) -> Self {
        Self {
            shared: true,
            ..self
        }
    }

    /// Characters `row` takes once the answer states its file and name by
    /// its `id`, places a site by column ([`Graph::place_sites`]) and, on a
    /// sharing page, states shared values once: what [`Self::delivered`]
    /// counts, less what those leave out. A shared value and a site column
    /// are counted at their least (every value shared, a one-digit column):
    /// a page that cannot share them, or a wider column, is cut to its
    /// budget by [`Graph::fit_page`].
    pub(super) fn delivered_value(self, row: &Value) -> usize {
        let whole = self.delivered(row);
        let Some(fields) = row.as_object() else {
            return whole;
        };
        let pair = |key: &str| {
            fields.get(key).map_or(0, |value| {
                // `"key":value` and the comma beside it.
                key.encode_utf16().count() + 4 + chars(value)
            })
        };
        let (path, name) = super::shape::named_by_its_id(fields);
        let mut saved = usize::from(path) * pair("path") + usize::from(name) * pair("symbolName");
        if self.shared {
            saved += super::shape::SHARED
                .iter()
                .map(|key| pair(key))
                .sum::<usize>();
        }
        let placed = self.lean
            && !fields.contains_key("id")
            && fields.get("sourceRange").is_some_and(Value::is_object)
            && fields.get("sourceDigest").is_some_and(Value::is_string)
            && fields
                .get("sourceOrigin")
                .is_none_or(|origin| origin.is_null() || origin == "identity");
        if placed {
            // `"column":1,"endColumn":1` and its comma in place of the span.
            saved += pair("sourceRange").saturating_sub(25);
        }
        whole.saturating_sub(saved)
    }

    /// Characters `row` takes in the delivered answer.
    pub(super) fn delivered(self, row: &impl serde::Serialize) -> usize {
        if !self.lean {
            return octocode_engine::json_size::utf16_units_or(row, usize::MAX);
        }
        if let Some(units) = lean_utf16_units(row) {
            return units;
        }
        let Ok(mut row) = serde_json::to_value(row) else {
            return usize::MAX;
        };
        super::lean::project(&mut row);
        chars(&row)
    }
}

impl Graph {
    /// The budget a list answer's window counts its rows against.
    pub(super) fn row_budget(&self) -> Option<RowBudget> {
        self.page_budget.map(|chars| RowBudget {
            chars,
            lean: self.compact_provenance,
            shared: false,
        })
    }
}

/// Computes the exact UTF-16 JSON serialized unit count of `row` after
/// [`super::lean::project`] without allocating an intermediate `serde_json::Value`.
pub(super) fn lean_utf16_units(row: &impl serde::Serialize) -> Option<usize> {
    row.serialize(LeanUtf16Sizer { project: true })
        .ok()
        .map(|measured| measured.units)
}

#[derive(Clone, Copy, Debug)]
struct Measured {
    units: usize,
    is_object: bool,
}

impl Measured {
    const fn scalar(units: usize) -> Self {
        Self {
            units,
            is_object: false,
        }
    }

    const fn object(units: usize) -> Self {
        Self {
            units,
            is_object: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum LeanSizeError {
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

fn json_str_units(text: &str) -> usize {
    octocode_engine::json_size::string_body_units(text) + 2
}

const fn uint_units(value: u128) -> usize {
    match value.checked_ilog10() {
        Some(log) => log as usize + 1,
        None => 1,
    }
}

const fn int_units(value: i128) -> usize {
    if value < 0 {
        1 + uint_units(value.unsigned_abs())
    } else {
        uint_units(value.unsigned_abs())
    }
}

fn float_units(value: f64) -> Result<usize, LeanSizeError> {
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
enum FieldKind {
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
    fn classify(key: &str) -> Self {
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
struct KeyClassifier;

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

/// Zero-allocation `serde::Serializer` computing exact UTF-16 JSON size
/// under [`super::lean::project`] (`project: true`) or raw (`project: false`).
#[derive(Clone, Copy)]
struct LeanUtf16Sizer {
    project: bool,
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

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.serialize_seq(Some(_len))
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

struct LeanSeqSizer {
    project: bool,
    units: usize,
    count: usize,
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

struct VariantSeqSizer {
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

struct VariantObjectSizer {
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

/// Stack-only accumulator for one JSON object under [`super::lean::project`].
struct LeanObjectSizer {
    project: bool,
    pending_key: Option<(FieldKind, usize)>,
    kept_units: usize,
    kept_count: usize,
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
    const fn new(project: bool) -> Self {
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

    fn record_field<T: ?Sized + serde::Serialize>(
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

    fn record_premeasured(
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

    fn finish(mut self) -> usize {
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

/// Measures an origin field raw (`OWN_EVIDENCE`) while checking `null | "identity"`.
struct OriginInspector;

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
struct StatusInspector;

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

struct NonPlainWrapSeq(LeanSeqSizer);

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

struct NonPlainWrapVariantSeq(VariantSeqSizer);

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

struct NonPlainWrapObject(LeanObjectSizer);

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

struct NonPlainWrapVariantObject(VariantObjectSizer);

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

/// Measures `"recipient"` raw (`OWN_EVIDENCE`), checking whether its `"sourceOrigin"` is plain.
struct RecipientInspector;

struct RecipientMapSizer {
    pending_key: Option<(FieldKind, usize)>,
    units: usize,
    count: usize,
    origin_plain: bool,
}

impl RecipientMapSizer {
    const fn new() -> Self {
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

    const fn finish(self) -> (usize, bool) {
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

struct PlainWrapSeq(LeanSeqSizer);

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

struct RecipientVariantSeq {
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

struct RecipientVariantObject {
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

/// Measures `"parseAssessment"` under `project: true`, checking whether `"status" == "parsed"`.
struct ParseAssessmentInspector;

struct ParseAssessmentMapSizer {
    inner: LeanObjectSizer,
    pending_key: Option<(FieldKind, usize)>,
    status_parsed: bool,
}

impl ParseAssessmentMapSizer {
    const fn new() -> Self {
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

    fn finish(self) -> (usize, bool) {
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

#[cfg(test)]
mod tests;
