use std::path::Path;
use std::sync::Arc;

use tiny_plugin::{LanguageDecl, NoHost, Plugin, load_dir};

use super::*;

fn rust() -> &'static Language {
    language(Path::new("src/main.RS")).unwrap()
}

/// The stretches of a line as (text, kind), for readable assertions.
fn kinds<'a>(language: &Language, line: &'a str, state: State) -> (Vec<(&'a str, Kind)>, State) {
    let (spans, end) = language.line(line, state);
    // The stretches cover the line exactly, in order.
    let mut covered = 0;
    for (range, _) in &spans {
        assert_eq!(range.start, covered, "{line:?}");
        covered = range.end;
    }
    assert_eq!(covered, line.len(), "{line:?}");
    (
        spans
            .into_iter()
            .map(|(range, kind)| (&line[range], kind))
            .collect(),
        end,
    )
}

fn of(language: &Language, line: &str, wanted: Kind) -> Vec<String> {
    kinds(language, line, State::Code)
        .0
        .into_iter()
        .filter(|(_, kind)| *kind == wanted)
        .map(|(text, _)| text.to_owned())
        .collect()
}

#[test]
fn keywords_strings_numbers_and_comments() {
    let line = r#"let n = 42; let s = "a \" b"; // done"#;
    assert_eq!(of(rust(), line, Kind::Keyword), ["let", "let"]);
    assert_eq!(of(rust(), line, Kind::Number), ["42"]);
    assert_eq!(of(rust(), line, Kind::Text), [r#""a \" b""#]);
    assert_eq!(of(rust(), line, Kind::Comment), ["// done"]);
    // A keyword inside a longer word, a string or a comment is not a keyword.
    assert!(of(rust(), "letter = \"let\" // let", Kind::Keyword).is_empty());
    assert_eq!(
        of(rust(), "0x1F + 1_000.5", Kind::Number),
        ["0x1F", "1_000.5"]
    );
}

#[test]
fn a_single_quote_is_a_character_only_when_it_closes_nearby() {
    assert_eq!(
        of(rust(), r"let c = 'x'; let n = '\n';", Kind::Text),
        ["'x'", r"'\n'"]
    );
    // Lifetimes are not strings, even with another quote later on the line.
    assert!(of(rust(), "fn f<'a>(x: &'a str) -> &'a str", Kind::Text).is_empty());
    assert_eq!(
        of(
            rust(),
            "impl<'a> T<'a> { fn c() -> char { 'c' } }",
            Kind::Text
        ),
        ["'c'"]
    );
    // In a language without that rule a single-quoted string is a string.
    let python = language(Path::new("a.py")).unwrap();
    assert_eq!(
        of(python, "x = 'it is a long string'", Kind::Text),
        ["'it is a long string'"]
    );
}

#[test]
fn block_comments_and_long_strings_carry_over_lines() {
    let (first, state) = kinds(rust(), "code /* starts", State::Code);
    assert_eq!(first.last(), Some(&("/* starts", Kind::Comment)));
    assert_eq!(state, State::BlockComment);
    let (middle, state) = kinds(rust(), "still inside", state);
    assert_eq!(middle, [("still inside", Kind::Comment)]);
    let (last, state) = kinds(rust(), "ends */ let x", state);
    assert_eq!(last[0], ("ends */", Kind::Comment));
    assert_eq!(state, State::Code);
    assert_eq!(kinds(rust(), "/* one line */", State::Code).1, State::Code);

    let python = language(Path::new("a.py")).unwrap();
    let (_, state) = kinds(python, "doc = \"\"\"first", State::Code);
    assert_eq!(state, State::LongString(0));
    let (inside, state) = kinds(python, "def not_code(): # no", state);
    assert_eq!(inside, [("def not_code(): # no", Kind::Text)]);
    let (end, state) = kinds(python, "last\"\"\" + 1", state);
    assert_eq!(end[0], ("last\"\"\"", Kind::Text));
    assert_eq!(state, State::Code);
}

#[test]
fn languages_go_by_extension_and_odd_text_is_safe() {
    assert!(language(Path::new("notes.txt")).is_none());
    assert!(language(Path::new("Makefile")).is_none());
    for extension in [
        "rs", "ts", "go", "py", "sh", "toml", "json", "sql", "lua", "css", "kt",
    ] {
        let found = language(Path::new(&format!("x.{extension}")));
        assert!(found.is_some(), "{extension}");
    }
    // Text outside ASCII, unterminated strings and lone delimiters all tokenize.
    for line in [
        "let s = \"déjà vu — ünï\";",
        "\"never closed",
        "'",
        "*/",
        "日本語 // コメント",
        "",
    ] {
        kinds(rust(), line, State::Code);
        kinds(rust(), line, State::BlockComment);
    }
    assert_eq!(of(rust(), "\"never closed", Kind::Text), ["\"never closed"]);
}

fn declared(extensions: &[&str], keywords: &[&str]) -> LanguageDecl {
    LanguageDecl {
        brackets: vec![('(', ')'), ('[', ']'), ('{', '}')],
        extensions: extensions.iter().map(ToString::to_string).collect(),
        line_comments: vec!["//".into()],
        block_comment: None,
        quotes: vec!['"'],
        short_single_quote: false,
        long_strings: Vec::new(),
        keywords: keywords.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn plugin_languages_come_before_built_in_ones() {
    let zig = declared(&["zig"], &["fn"]);
    let rust_override = declared(&["rs"], &["custom"]);
    let later = declared(&["zig"], &["later"]);
    let docker = declared(&["dockerfile"], &["FROM"]);
    let registry = Registry::new([&zig, &rust_override, &later, &docker]);

    let found = registry.lookup(Path::new("src/main.ZIG")).unwrap();
    assert_eq!(of(found, "fn later() // x", Kind::Keyword), ["fn"]);
    // A plugin's extension replaces the built-in language for it.
    let found = registry.lookup(Path::new("a.rs")).unwrap();
    assert_eq!(of(found, "let custom", Kind::Keyword), ["custom"]);
    // A whole file name matches as well as an extension.
    for path in ["Dockerfile", "app.dockerfile"] {
        let found = registry.lookup(Path::new(path)).unwrap();
        assert_eq!(of(found, "FROM alpine", Kind::Keyword), ["FROM"], "{path}");
    }
    // Everything else falls back to the built-in table.
    assert!(std::ptr::eq(
        registry.lookup(Path::new("a.py")).unwrap(),
        language(Path::new("a.py")).unwrap()
    ));
    assert!(registry.lookup(Path::new("notes.txt")).is_none());
    // An empty registry is the built-in table, which `language` reads before plugins load.
    let empty = Registry::default();
    for path in ["a.rs", "a.go", "Makefile", "notes.txt"] {
        let path = Path::new(path);
        assert_eq!(
            empty.lookup(path).map(std::ptr::from_ref),
            language(path).map(std::ptr::from_ref)
        );
    }
}

#[test]
fn a_registry_owns_its_languages_and_frees_them_when_dropped() {
    let declaration = declared(&["owned"], &["only"]);
    let registry = Registry::new([&declaration]);
    let kept = registry.shared(Path::new("a.owned")).unwrap();
    assert_eq!(*kept, Language::from(&declaration));
    // The registry and the clone hold it; the clone alone once the registry is dropped.
    assert_eq!(Arc::strong_count(&kept), 2);
    drop(registry);
    assert_eq!(Arc::strong_count(&kept), 1);
    // A built-in language is shared, not copied.
    let registry = Registry::default();
    assert!(Arc::ptr_eq(
        &registry.shared(Path::new("a.rs")).unwrap(),
        &registry.shared(Path::new("b.rs")).unwrap()
    ));
}

#[test]
fn grammars_cover_languages_the_built_in_table_lacks() {
    let names: Vec<_> = grammars().iter().map(|g| g.name.as_str()).collect();
    for wanted in [
        "elixir",
        "zig",
        "haskell",
        "php",
        "dart",
        "ocaml",
        "nim",
        "erlang",
        "clojure",
        "perl",
        "r",
        "julia",
        "terraform",
        "dockerfile",
        "makefile",
        "cmake",
        "vue",
        "svelte",
        "proto",
        "graphql",
        "nix",
    ] {
        assert!(names.contains(&wanted), "{wanted}");
    }
    let mut seen = std::collections::HashSet::new();
    for grammar in grammars() {
        assert!(!grammar.title.is_empty(), "{}", grammar.name);
        for key in &grammar.language.extensions {
            assert!(seen.insert(key), "`{key}` is in two grammars");
            // An offer is for a file no language covers.
            assert!(builtin(Path::new(&format!("x.{key}"))).is_none(), "{key}");
        }
        // Every keyword is a word the tokenizer can find.
        for keyword in &grammar.language.keywords {
            let mut chars = keyword.chars();
            let first = chars.next().unwrap();
            assert!(
                (first.is_alphabetic() || first == '_')
                    && chars.all(|c| c.is_alphanumeric() || c == '_'),
                "{}: `{keyword}`",
                grammar.name
            );
        }
    }
    for (path, name) in [
        ("lib/app.EX", "elixir"),
        ("Dockerfile", "dockerfile"),
        ("CMakeLists.txt", "cmake"),
        ("Makefile", "makefile"),
        ("main.tf", "terraform"),
    ] {
        assert_eq!(grammar_for(Path::new(path)).unwrap().0.name, name, "{path}");
    }
    assert!(grammar_for(Path::new("a.rs")).is_none());
    assert!(grammar_for(Path::new("notes.txt")).is_none());

    let err =
        parse_grammars("[[language]]\nname = \"Bad Name\"\ntitle = \"x\"\nextensions = [\"x\"]\n")
            .unwrap_err();
    assert!(err.to_string().contains("Bad Name"), "{err}");
    let err = parse_grammars("[[language]]\nname = \"x\"\ntitle = \"x\"\nextensions = [\"X\"]\n")
        .unwrap_err();
    assert!(err.to_string().contains("`X`"), "{err}");
}

#[test]
fn a_grammar_plugin_loads_back_as_the_same_language() {
    let plugins = tempfile::TempDir::new().unwrap();
    for grammar in grammars() {
        let dir = grammar.write_plugin(plugins.path()).unwrap();
        assert!(dir.ends_with(grammar.plugin_name()));
        let plugin = Plugin::from_folder(&dir, Box::new(NoHost)).unwrap();
        assert_eq!(plugin.name(), grammar.plugin_name());
        assert!(!plugin.has_module());
        assert_eq!(
            plugin.languages(),
            std::slice::from_ref(&grammar.language),
            "{}",
            grammar.name
        );
    }
    // Text TOML must escape reads back unchanged.
    let odd = Grammar {
        name: "odd".into(),
        title: "Odd".into(),
        language: LanguageDecl {
            brackets: vec![('(', ')'), ('[', ']'), ('{', '}')],
            extensions: vec!["odd".into()],
            line_comments: vec!["\\\\".into(), "\"#".into()],
            block_comment: Some(("<\t".into(), "é\r>".into())),
            quotes: vec!['"', '\\', '\u{2019}'],
            short_single_quote: true,
            long_strings: vec![("\"\"\"".into(), "\n\u{7}".into())],
            keywords: Vec::new(),
        },
    };
    let dir = odd.write_plugin(plugins.path()).unwrap();
    let plugin = Plugin::from_folder(&dir, Box::new(NoHost)).unwrap();
    assert_eq!(plugin.languages(), std::slice::from_ref(&odd.language));
    std::fs::remove_dir_all(dir).unwrap();

    // A folder that is there already is never overwritten.
    let (elixir, key) = grammar_for(Path::new("a.ex")).unwrap();
    assert_eq!(key, "ex");
    let manifest = plugins.path().join("lang-elixir/plugin.toml");
    std::fs::write(&manifest, "# the user's own\n").unwrap();
    let err = elixir.write_plugin(plugins.path()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(
        std::fs::read_to_string(&manifest).unwrap(),
        "# the user's own\n"
    );
    std::fs::write(&manifest, elixir.plugin_toml()).unwrap();

    // All of them load together, and their languages color files.
    let (loaded, errors) = load_dir(plugins.path(), |_| Box::new(NoHost));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(loaded.len(), grammars().len());
    let registry = Registry::new(loaded.iter().flat_map(Plugin::languages));
    let found = registry.lookup(Path::new("lib/app.ex")).unwrap();
    assert_eq!(
        of(found, "defmodule App do # x", Kind::Keyword),
        ["defmodule", "do"]
    );
    assert_eq!(of(found, "defmodule App do # x", Kind::Comment), ["# x"]);
}

#[test]
fn line_states_match_tokenizing_in_order() {
    let text = "a /* x\ny\nz */ b\nlet c = 1;";
    assert_eq!(
        line_states(rust(), text),
        [
            State::Code,
            State::BlockComment,
            State::BlockComment,
            State::Code
        ]
    );
}

#[test]
fn built_in_and_plugin_keywords_are_sorted_deduplicated_for_binary_search() {
    assert!(rust().keywords_sorted_and_unique());
    let custom = declared(&["dsl"], &["zeta", "Alpha", "beta", "Alpha", " self_kw"]);
    let lang = Language::from(&custom);
    assert!(lang.keywords_sorted_and_unique());
    assert_eq!(
        of(&lang, "zeta Alpha other beta", Kind::Keyword),
        ["zeta", "Alpha", "beta"]
    );
}
