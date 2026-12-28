use super::*;

fn minified(calls: usize) -> Vec<u8> {
    format!(
        "function f(x){{return x}}var a=[{}eval(zzz)];\n",
        "f(1),".repeat(calls)
    )
    .into_bytes()
}

#[test]
fn a_dense_minified_file_costs_more_than_a_long_plain_file_of_its_size() {
    let dense = minified(20_000);
    let plain = "let value = compute_something(argument);\n"
        .repeat(dense.len() / 40)
        .into_bytes();
    assert!(parse_cost(&dense) > 2 * parse_cost(&plain));
}

#[test]
fn a_pathological_single_line_is_over_a_small_budget_and_a_normal_file_is_not() {
    let budget = 64 * 1024 * 1024;
    // 9.4 MB of minified calls, as measured at about 2 GB.
    assert!(parse_cost(&minified(1_886_000)) > budget * 8);
    let normal = "fn main() { run(); }\n".repeat(2_000).into_bytes();
    assert!(parse_cost(&normal) < budget);
}

/// [`tokens`] as it was first written: one running word flag, a branch per
/// byte. The vectorized count must agree with it on every input.
fn tokens_scalar(bytes: &[u8]) -> usize {
    let (mut tokens, mut in_word) = (0usize, false);
    for &byte in bytes {
        let word = byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
        if word {
            tokens += usize::from(!in_word);
            in_word = true;
        } else {
            in_word = false;
            tokens += usize::from(!byte.is_ascii_whitespace());
        }
    }
    tokens
}

#[test]
fn the_token_count_agrees_with_the_running_count_on_every_byte_pair_and_chunk_edge() {
    for first in 0..=u8::MAX {
        for second in 0..=u8::MAX {
            let pair = [first, second];
            assert_eq!(tokens(&pair), tokens_scalar(&pair), "{pair:?}");
            assert_eq!(tokens(&pair[..1]), tokens_scalar(&pair[..1]), "{first}");
        }
    }
    assert_eq!(tokens(&[]), 0);
    // Runs that cross every chunk edge, starting on and off a word.
    let text = "ab_9 (x)\t\u{e9}t\u{e9}; Z\n".repeat(200).into_bytes();
    for start in 0..8 {
        for len in (0..text.len() - start).step_by(37) {
            let bytes = &text[start..start + len];
            assert_eq!(tokens(bytes), tokens_scalar(bytes), "{start}+{len}");
        }
    }
}
