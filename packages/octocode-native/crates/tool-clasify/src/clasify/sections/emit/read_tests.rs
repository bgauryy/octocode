//! A resource's yes-section reads stay within the reader's range limit.
use super::*;

/// A ready local resource whose sections at `lines` answered `noul`.
fn resource(sections: &[((u64, u64), f64)]) -> Value {
    let sections = sections
        .iter()
        .map(|&((start, end), noul)| {
            json!({"target": {"lines":{"startLine":start,"endLine":end}},
                "answers":{"q":{"status":"answered","answer":{"noul":noul}}}})
        })
        .collect::<Vec<_>>();
    json!({"status":"ready","source":{"tool":"localFetch","query":{"path":"a.rs"}},
        "sections":sections,"coverage":{"remainingSections":0}})
}

/// Every `(start, end)` range the reads open.
fn opened(reads: &[Value]) -> Vec<(u64, u64)> {
    reads
        .iter()
        .flat_map(|read| {
            read["input"]["queries"][0]["ranges"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .map(|range| {
            (
                range["startLine"].as_u64().expect("start"),
                range["endLine"].as_u64().expect("end"),
            )
        })
        .collect()
}

fn holds(ranges: &[(u64, u64)], line: u64) -> bool {
    ranges
        .iter()
        .any(|(start, end)| (*start..=*end).contains(&line))
}

/// More yes ranges than one reader call holds split into several reads,
/// each within the limit, together opening every one.
#[test]
fn yes_ranges_past_the_reader_limit_split_into_reads() {
    let limit = u64::try_from(octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS).expect("limit");
    let sections = (1..=limit + 1)
        .map(|at| ((at * 10, at * 10), 0.9))
        .collect::<Vec<_>>();
    let resources = json!({"a": resource(&sections)});
    let reads = hit_reads(resources.as_object().expect("resources"), |_| None);
    assert!(reads.len() > 1, "{reads:?}");
    for read in &reads {
        let ranges = read["input"]["queries"][0]["ranges"]
            .as_array()
            .expect("ranges");
        assert!(ranges.len() <= octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS);
    }
    let ranges = opened(&reads);
    for ((line, _), _) in sections {
        assert!(holds(&ranges, line), "{line}");
    }
}
