use super::push_span;

/// One gutter for every outline: each `N<space>text`, `N\ttext` or `N}` line
/// becomes the outline row `N:text`, and a span gutter `N-M` before a space
/// or tab stays whole (`N-M:text`), both written by [`push_span`]. Lines
/// without a leading number stay as they are.
#[must_use]
pub fn outline_gutter(outline: &str) -> String {
    let mut output = String::with_capacity(outline.len());
    for record in outline.split_inclusive('\n') {
        let digits = record.bytes().take_while(u8::is_ascii_digit).count();
        let Some(start) = record
            .get(..digits)
            .filter(|_| digits > 0 && !record.starts_with('0') && digits < record.trim_end().len())
            .and_then(|number| number.parse::<u64>().ok())
        else {
            output.push_str(record);
            continue;
        };
        let mut rest = record.get(digits..).unwrap_or_default();
        let mut end = start;
        if let Some(after) = rest.strip_prefix('-') {
            let more = after.bytes().take_while(u8::is_ascii_digit).count();
            if let Some(stated) = after
                .get(..more)
                .filter(|_| more > 0)
                .and_then(|number| number.parse::<u64>().ok())
                .filter(|stated| *stated >= start)
                && after
                    .get(more..)
                    .is_some_and(|text| text.starts_with([' ', '\t']))
            {
                end = stated;
                rest = after.get(more..).unwrap_or_default();
            }
        }
        push_span(
            &mut output,
            start,
            end,
            rest.strip_prefix([' ', '\t']).unwrap_or(rest),
        );
    }
    output
}
