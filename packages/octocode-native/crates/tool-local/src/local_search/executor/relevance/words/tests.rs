use super::*;

/// Identifiers split where their case turns and at `_` and `-`; a capital
/// run ends before the capital a lowercase letter follows; digits stay with
/// the letters before them; every word is lowercase.
#[test]
fn identifiers_split_into_the_words_a_reader_sees() {
    assert_eq!(
        words("parseHTTPResponse max_retries kebab-case utf8Decode ÉtéCafé x"),
        [
            "parse", "http", "response", "max", "retries", "kebab", "case", "utf8", "decode",
            "été", "café", "x"
        ]
    );
    // Each span is the word's own bytes in the text.
    let text = "getUser(id)";
    let spelled = spans(text)
        .into_iter()
        .map(|span| &text[span])
        .collect::<Vec<_>>();
    assert_eq!(spelled, ["get", "User", "id"]);
}

/// A question keeps its content words, each once, in order; function words
/// and one-character words go unless nothing else is left.
#[test]
fn a_question_keeps_its_content_words() {
    assert_eq!(
        query_words(["How does the cache evict expiredEntries?", "cache_hits"]),
        ["cache", "evict", "expired", "entries", "hits"]
    );
    assert_eq!(query_words(["what is it"]), ["what", "is", "it"]);
}

/// A word's share grows with how often a file holds it and how rare it is,
/// and falls with the file's length; a word the file lacks adds nothing.
#[test]
fn a_share_rewards_frequency_and_rarity_and_discounts_length() {
    let share = |count, length, held_by| contribution((count, length, 100.0), (held_by, 50));
    assert!(share(2, 100, 5) > share(1, 100, 5));
    assert!(share(1, 100, 2) > share(1, 100, 20));
    assert!(share(1, 50, 5) > share(1, 400, 5));
    assert!(
        share(1, 100, 50) > 0.0,
        "a word every file holds still counts"
    );
    assert_eq!(share(0, 100, 5), 0.0);
}

/// A word and its plural fold to one word; short words and `-ss`, `-us`,
/// `-is` endings stay; a candidate search spells what both forms hold.
#[test]
fn plurals_fold_to_their_word() {
    for (word, folded) in [
        ("cursors", "cursor"),
        ("cursor", "cursor"),
        ("entries", "entry"),
        ("entry", "entry"),
        ("matches", "match"),
        ("match", "match"),
        ("boxes", "box"),
        ("caches", "cach"),
        ("cache", "cach"),
        ("files", "fil"),
        ("file", "fil"),
        ("classes", "class"),
        ("class", "class"),
        ("status", "status"),
        ("analysis", "analysis"),
        ("gas", "gas"),
        ("étés", "étés"),
    ] {
        assert_eq!(fold(word), folded, "{word}");
    }
    assert_eq!(spelled("entry"), "entr");
    assert_eq!(spelled("key"), "key");
    assert_eq!(spelled("cach"), "cach");
}

#[test]
fn words_lower_alike_on_the_ascii_and_the_unicode_path() {
    // Each word as the general path folds it: every char lowered.
    let general = |text: &str| -> Vec<String> {
        spans(text)
            .into_iter()
            .filter_map(|span| text.get(span))
            .map(|word| {
                fold(
                    &word
                        .chars()
                        .flat_map(char::to_lowercase)
                        .collect::<String>(),
                )
                .into_owned()
            })
            .collect()
    };
    for text in [
        "Parse HTTPRequest_Body and IDs",
        "fn ÉCOLE_Größe(x: Ὀδυσσεύς) -> Ok",
        "mixed ÀB ascii CDs İstanbul",
    ] {
        let mut seen = Vec::new();
        super::super::for_each_word(text, &[], |_, word| seen.push(word.to_owned()));
        assert_eq!(seen, general(text), "{text}");
    }
}
