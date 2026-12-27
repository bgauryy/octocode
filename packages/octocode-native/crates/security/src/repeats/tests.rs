use super::repeats;

fn shown(clean: &str, values: &[&str]) -> String {
    let values: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(at, value)| ((*value).to_owned(), format!("[REDACTED-V{at}]")))
        .collect();
    let mut out = clean.to_owned();
    for (at, placeholder) in repeats(clean, &values).into_iter().rev() {
        out.replace_range(at, placeholder);
    }
    out
}

/// A longer value wins over one inside it, and values that straddle each
/// other leave no tail.
#[test]
fn overlapping_values_leave_nothing_of_either() {
    let (inner, outer) = ("Zk82Lmq9", "Zk82Lmq9Rt5Xw3Bn");
    assert_eq!(
        shown(&format!("a {outer} b {inner} c"), &[inner, outer]),
        "a [REDACTED-V1] b [REDACTED-V0] c"
    );
    assert_eq!(
        shown("x Zk82Lmq9Rt5Xw3 y", &["Zk82Lmq9R", "mq9Rt5Xw3"]),
        "x [REDACTED-V0] y"
    );
}

/// A placeholder's own letters, and a word no credential name hides, stay.
#[test]
fn placeholders_and_ordinary_words_stay() {
    let clean = "k=[REDACTED-TOKENASSIGNMENT] field: password";
    assert_eq!(shown(clean, &["TOKENASSIGNMENT", "password"]), clean);
}
