use super::*;

#[test]
fn expand_and_shrink_walk_word_path_string_brackets_and_whole_buffer() {
    let src = "fn demo() {\n    let msg = format!(\"hello {}\", user.profile_name);\n}\n";
    let caret = src.find("profile").unwrap() + 2;
    let mut stack = SelectionStack::default();

    // 1. Word `profile_name`
    let s1 = stack.expand(src, 1, (caret, caret)).unwrap();
    assert_eq!(&src[s1.0..s1.1], "profile_name");

    // 2. Dotted chain `user.profile_name`
    let s2 = stack.expand(src, 1, s1).unwrap();
    assert_eq!(&src[s2.0..s2.1], "user.profile_name");

    // 3. Inner call arguments `"hello {}", user.profile_name`
    let s3 = stack.expand(src, 1, s2).unwrap();
    assert_eq!(&src[s3.0..s3.1], "\"hello {}\", user.profile_name");

    // 4. Parenthesized args `("hello {}", user.profile_name)`
    let s4 = stack.expand(src, 1, s3).unwrap();
    assert_eq!(&src[s4.0..s4.1], "(\"hello {}\", user.profile_name)");

    // Shrink steps back cleanly through each scope down to the original caret.
    assert_eq!(stack.shrink(1, s4), Some(s3));
    assert_eq!(stack.shrink(1, s3), Some(s2));
    assert_eq!(stack.shrink(1, s2), Some(s1));
    assert_eq!(stack.shrink(1, s1), Some((caret, caret)));
    assert_eq!(stack.shrink(1, (caret, caret)), None);
}

#[test]
fn expand_handles_quoted_strings_and_rust_lifetimes() {
    let src = "fn ref_str<'a>(s: &'a str) -> &'static str {\n    \"inner text\"\n}\n";
    let str_caret = src.find("inner").unwrap() + 2;
    let word = next_structural_range(src, str_caret, str_caret).unwrap();
    assert_eq!(&src[word.0..word.1], "inner");
    let inner = next_structural_range(src, word.0, word.1).unwrap();
    assert_eq!(&src[inner.0..inner.1], "inner text");
    let quoted = next_structural_range(src, inner.0, inner.1).unwrap();
    assert_eq!(&src[quoted.0..quoted.1], "\"inner text\"");
    // Rust `'a` lifetimes never swallow subsequent `{ ... }` brackets as unclosed quotes:
    // stepping past the full line reaches the inner `{ ... }` body and then `{ ... }` itself.
    let line = next_structural_range(src, quoted.0, quoted.1).unwrap();
    assert_eq!(&src[line.0..line.1], "    \"inner text\"");
    let inner_braces = next_structural_range(src, line.0, line.1).unwrap();
    assert_eq!(
        &src[inner_braces.0..inner_braces.1],
        "\n    \"inner text\"\n"
    );
    let braces = next_structural_range(src, inner_braces.0, inner_braces.1).unwrap();
    assert_eq!(&src[braces.0..braces.1], "{\n    \"inner text\"\n}");
}

#[test]
fn matching_bracket_jumps_between_delimiters_and_from_interior() {
    let src = "fn f(a: (u32, u32)) { a.0 }";
    let open = src.find("(u32").unwrap();
    let close = src.find("))").unwrap();
    assert_eq!(matching_bracket_target(src, open, (1, 0)), Some(close));
    assert_eq!(matching_bracket_target(src, close, (1, 0)), Some(open));
    assert_eq!(matching_bracket_target(src, open + 3, (1, 0)), Some(open));
}
