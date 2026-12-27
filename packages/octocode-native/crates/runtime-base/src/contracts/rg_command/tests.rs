use super::{decode, encode, mended, readings};
use serde_json::{Map, Value, json};

fn row(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

macro_rules! row {
    ($($json:tt)+) => {
        row(json!($($json)+))
    };
}

fn decoded(command: &str) -> Value {
    Value::Object(decode(command).unwrap_or_else(|error| panic!("{command}: {error}")))
}

fn refused(command: &str) -> String {
    match decode(command) {
        Ok(row) => panic!("{command} decoded to {}", Value::Object(row)),
        Err(error) => error.to_string(),
    }
}

/// What a row asks the engine to do, with every default stated and the
/// spellings that match alike made one: a literal term without regex syntax
/// is that regex, smart case is the case its terms resolve to, and
/// `--no-ignore` lifts the ignore files and the default excludes together.
fn effective(row: &Map<String, Value>) -> Map<String, Value> {
    let terms: Vec<String> = row["matchString"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|term| term.as_str().map(str::to_owned))
        .collect();
    let engine = row
        .get("regexEngine")
        .and_then(Value::as_str)
        .unwrap_or("literal");
    let engine = if engine == "literal" && !terms.iter().any(|term| super::has_regex_syntax(term)) {
        "rust"
    } else {
        engine
    };
    let case = match row
        .get("caseMode")
        .and_then(Value::as_str)
        .unwrap_or("smart")
    {
        "smart"
            if terms
                .iter()
                .all(|term| term.chars().any(char::is_uppercase)) =>
        {
            "sensitive"
        }
        "smart"
            if !terms
                .iter()
                .any(|term| term.chars().any(char::is_uppercase)) =>
        {
            "insensitive"
        }
        other => other,
    };
    let flag = |name: &str| row.get(name).and_then(Value::as_bool).unwrap_or(false);
    let lifted = flag("includeIgnored");
    let side = |name: &str| {
        row.get("contextLines")
            .and_then(|context| context.get(name))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let context = json!({"before": side("before"), "after": side("after")});
    let sort = row.get("sort").cloned().map(|sort| {
        let by = sort["by"].as_str().unwrap_or("traversal").to_owned();
        let order = sort["order"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if matches!(by.as_str(), "traversal" | "path") {
                    "asc"
                } else {
                    "desc"
                }
                .to_owned()
            });
        json!({"by": by, "order": order})
    });
    let sort = sort.filter(|sort| sort["by"] != "traversal");
    let mut out = row!({
        "matchString": terms,
        "path": row.get("path").and_then(Value::as_str).filter(|path| *path != ".").unwrap_or("."),
        "regexEngine": engine,
        "caseMode": case,
        "wholeWord": flag("wholeWord"),
        "invertMatch": flag("invertMatch"),
        "view": row.get("view").and_then(Value::as_str).unwrap_or("content"),
        "contextLines": context,
        "include": row.get("include").cloned().unwrap_or(json!([])),
        "exclude": row.get("exclude").cloned().unwrap_or(json!([])),
        "includeHidden": flag("includeHidden"),
        "lifted": lifted,
        "multiline": row.get("multiline").and_then(Value::as_str).unwrap_or("off"),
        "testCode": row.get("testCode").and_then(Value::as_str).unwrap_or("include"),
    });
    for field in ["fileType", "maxDepth"] {
        if let Some(value) = row.get(field) {
            out.insert(field.to_owned(), value.clone());
        }
    }
    if let Some(sort) = sort {
        out.insert("sort".to_owned(), sort);
    }
    out
}

#[test]
fn decodes_the_common_forms() {
    assert_eq!(
        decoded("rg -nw -t go NewRegistry pkg/"),
        json!({
            "matchString": ["NewRegistry"],
            "path": "pkg/",
            "regexEngine": "rust",
            "caseMode": "sensitive",
            "wholeWord": true,
            "fileType": "go",
        })
    );
    // ripgrep's defaults are regex and case-sensitive.
    assert_eq!(
        decoded("rg -F 'a.b(' src"),
        json!({"matchString": ["a.b("], "path": "src", "regexEngine": "literal", "caseMode": "sensitive"})
    );
    assert_eq!(
        decoded("rg -i -e foo -e bar"),
        json!({"matchString": ["foo", "bar"], "regexEngine": "rust", "caseMode": "insensitive"})
    );
    assert_eq!(decoded("rg -P '(?<=x)y'")["regexEngine"], "pcre2");
    assert_eq!(decoded("rg -S foo")["caseMode"], "smart");
    // A later case flag wins, as in ripgrep.
    assert_eq!(decoded("rg -i -s foo")["caseMode"], "sensitive");
}

#[test]
fn decodes_each_view() {
    for (flag, view) in [
        ("-l", "files"),
        ("--files-with-matches", "files"),
        ("--files-without-match", "filesWithout"),
        ("-c", "countLines"),
        ("--count", "countLines"),
        ("--count-matches", "countMatches"),
        ("-o", "matchOnly"),
        ("--only-matching", "matchOnly"),
    ] {
        assert_eq!(decoded(&format!("rg {flag} foo"))["view"], view, "{flag}");
    }
    assert!(decoded("rg foo").get("view").is_none());
    assert!(refused("rg -l -c foo").contains("one of"));
}

#[test]
fn decodes_context_scope_and_order() {
    assert_eq!(
        decoded("rg -C2 foo")["contextLines"],
        json!({"before": 2, "after": 2})
    );
    // -A and -B win over -C for their own side, as in ripgrep.
    assert_eq!(
        decoded("rg -A 3 -C 5 -B1 foo")["contextLines"],
        json!({"before": 1, "after": 3})
    );
    assert!(refused("rg -l -C2 foo").contains("-A/-B/-C"));
    let scoped = decoded("rg -g '*.rs' -g '!**/tests/**' --hidden --max-depth=2 foo");
    assert_eq!(scoped["include"], json!(["*.rs"]));
    assert_eq!(scoped["exclude"], json!(["**/tests/**"]));
    assert_eq!(scoped["includeHidden"], true);
    assert_eq!(scoped["maxDepth"], 2);
    assert_eq!(decoded("rg -d2 foo")["maxDepth"], 2);
    let lifted = decoded("rg --no-ignore foo");
    assert_eq!(lifted["includeIgnored"], true);
    let unrestricted = decoded("rg -uu foo");
    assert_eq!(unrestricted["includeHidden"], true);
    assert_eq!(unrestricted["includeIgnored"], true);
    assert!(refused("rg -uuu foo").contains("binary"));
    assert_eq!(
        decoded("rg -U --multiline-dotall 'a.*b'")["multiline"],
        "dotall"
    );
    assert_eq!(decoded("rg -U 'a\\nb'")["multiline"], "on");
    assert!(refused("rg --multiline-dotall foo").contains("-U"));
    assert_eq!(
        decoded("rg --sort path foo")["sort"],
        json!({"by": "path", "order": "asc"})
    );
    assert_eq!(
        decoded("rg --sortr modified foo")["sort"],
        json!({"by": "modifiedAt", "order": "desc"})
    );
    assert_eq!(
        decoded("rg --sort=accessed foo")["sort"],
        json!({"by": "accessedAt", "order": "asc"})
    );
    assert!(decoded("rg --sort none foo").get("sort").is_none());
    assert_eq!(decoded("rg --tests=exclude foo")["testCode"], "exclude");
    assert_eq!(decoded("rg --tests only foo")["testCode"], "only");
    assert_eq!(decoded("rg -v foo")["invertMatch"], true);
}

#[test]
fn reads_words_as_a_shell_would() {
    assert_eq!(
        decoded(r#"rg "a \"b\" \$x" 'c d'"#),
        json!({"matchString": ["a \"b\" $x"], "path": "c d", "regexEngine": "rust", "caseMode": "sensitive"})
    );
    assert_eq!(decoded(r"rg foo\ bar")["matchString"], json!(["foo bar"]));
    // A pattern that starts with a dash goes after `--` or `-e`.
    assert_eq!(decoded("rg -- -foo")["matchString"], json!(["-foo"]));
    assert_eq!(decoded("rg -e -foo src")["path"], "src");
    // Characters a shell would glob stay as written: no shell runs.
    assert_eq!(decoded("rg -g *.rs foo")["include"], json!(["*.rs"]));
    // Presentation flags change no evidence.
    for command in [
        "rg -n -H --no-heading --color=never --column foo",
        "rg --stats foo",
        "rg --json foo",
        "rg --vimgrep foo",
    ] {
        assert_eq!(decoded(command), decoded("rg foo"), "{command}");
    }
    assert!(refused("rg 'unclosed").contains("quote"));
    assert!(refused("rg foo\\").contains("backslash"));
}

#[test]
fn refuses_shell_syntax() {
    for (command, said) in [
        ("rg foo | head", "pipe"),
        ("rg foo; ls", "one command"),
        ("rg foo && rg bar", "one command"),
        ("rg foo > out.txt", "redirect"),
        ("rg $(cat terms) src", "substitution"),
        ("rg `cat terms`", "substitution"),
        ("rg \"$HOME\" src", "variable"),
        ("rg $PATTERN", "variable"),
    ] {
        let error = refused(command);
        assert!(error.contains(said), "{command}: {error}");
    }
}

#[test]
fn refuses_what_a_local_search_does_not_do() {
    for (command, said) in [
        ("rg --pre cat foo", "runs a program"),
        ("rg --pre=cat foo", "runs a program"),
        ("rg --hostname-bin x foo", "runs a program"),
        ("rg -z foo", "runs a program"),
        ("rg -L foo", "symlink"),
        ("rg -f terms.txt", "from a file"),
        ("rg --ignore-file x foo", "from a file"),
        ("rg -m 5 foo", "every hit"),
        ("rg --files", "structureSearch"),
        ("rg -r x foo", "replace"),
        ("rg foo a b", "one path"),
        ("rg", "pattern"),
        ("rg -i", "pattern"),
        ("rg -t rust -t go foo", "one -t"),
        ("rg -T rust foo", "-g '!"),
        ("rg -x foo", "unsupported"),
        ("rg --frobnicate foo", "unsupported"),
        ("rg foo -", "stdin"),
        ("rg -A x foo", "number"),
        ("rg --max-depth 0 foo", "localFetch"),
        ("rg --tests=sometimes foo", "include, exclude or only"),
        ("rg --sort size foo", "path, modified, accessed or created"),
    ] {
        let error = refused(command);
        assert!(error.contains(said), "{command}: {error}");
    }
}

/// A flag of display or speed changes no evidence a reply carries: the
/// command reads as it does without the flag, the flag's value gone with it.
#[test]
fn a_flag_of_display_or_speed_is_left_out() {
    let plain = decoded("rg foo src");
    for flag in [
        "-n",
        "-M 200",
        "--max-columns=200",
        "--max-columns-preview",
        "-j4",
        "--threads 1",
        "--no-messages",
        "--line-buffered",
        "-0",
        "--color never",
        "--colors match:none",
        "--no-mmap",
    ] {
        assert_eq!(decoded(&format!("rg {flag} foo src")), plain, "{flag}");
    }
}

/// A grep's recursion flags change nothing under rg, which walks directories
/// itself: the repair reads `grep -rn` as the command without them, while
/// rg's own `-r` stays refused.
#[test]
fn a_greps_recursion_flags_are_dropped_in_its_repair() {
    let plain = mended("grep -n fn src").expect("plain");
    for command in [
        "grep -rn fn src",
        "grep -Rn fn src",
        "grep -r -n fn src",
        "grep --recursive -n fn src",
        "grep -nr fn src",
    ] {
        assert_eq!(mended(command), Some(plain.clone()), "{command}");
    }
    assert_eq!(mended("grep -r fn src"), mended("grep fn src"));
    // A cluster that may hold a flag's value is left alone.
    assert_eq!(mended("grep -er src"), mended("grep -e r src"));
    refused("rg -r x fn src");
}

#[test]
fn a_command_opens_with_rg() {
    for command in ["ripgrep foo", "/usr/bin/rg foo", "foo src", "", "-w foo"] {
        let error = refused(command);
        assert!(error.contains("start it with rg"), "{command}: {error}");
    }
    // After rg, any word is a pattern like another.
    assert_eq!(decoded("rg ripgrep src")["matchString"], json!(["ripgrep"]));
    assert_eq!(decoded("rg -w find")["matchString"], json!(["find"]));
}

#[test]
fn every_refusal_names_the_supported_flags_or_the_fix() {
    let error = refused("rg --frobnicate foo");
    for flag in ["-F", "-l", "-g", "--no-ignore"] {
        assert!(error.contains(flag), "{error}");
    }
}

#[test]
fn encodes_engine_rows_as_short_commands() {
    for (row, command) in [
        (
            row!({"matchString": ["ecmaVersion"], "path": "x/acorn.js", "view": "countMatches"}),
            "rg --count-matches ecmaVersion x/acorn.js",
        ),
        (
            row!({"matchString": ["registerhandler"]}),
            "rg -i registerhandler",
        ),
        (row!({"matchString": ["a.b("]}), "rg -F -i 'a.b('"),
        (row!({"matchString": ["Foo", "bar"]}), "rg -S -e Foo -e bar"),
        (
            row!({"matchString": ["-x"], "caseMode": "sensitive"}),
            "rg -e -x",
        ),
        (
            row!({"matchString": ["X"], "include": ["*.rs"], "exclude": ["vendor/**"], "path": "src dir"}),
            "rg -g '*.rs' -g '!vendor/**' X 'src dir'",
        ),
        (
            row!({"matchString": ["X"], "contextLines": {"before": 2, "after": 2}}),
            "rg -C 2 X",
        ),
        (
            row!({"matchString": ["X"], "contextLines": {"before": 1, "after": 3}}),
            "rg -B 1 -A 3 X",
        ),
        (
            row!({"matchString": ["X"], "sort": {"by": "modifiedAt"}}),
            "rg --sortr modified X",
        ),
        (
            row!({"matchString": ["X"], "sort": {"by": "path", "order": "asc"}}),
            "rg --sort path X",
        ),
        (
            row!({"matchString": ["X"], "regexEngine": "rust", "path": "."}),
            "rg X",
        ),
        (row!({"matchString": ["X"], "path": "-odd"}), "rg -- X -odd"),
        (
            row!({"matchString": ["X"], "includeIgnored": true, "includeHidden": true}),
            "rg --hidden --no-ignore X",
        ),
        (
            row!({"matchString": ["X"], "testCode": "exclude", "maxDepth": 2}),
            "rg --max-depth 2 --tests=exclude X",
        ),
        (
            row!({"matchString": ["a\\nb"], "regexEngine": "rust", "multiline": "dotall"}),
            "rg -i -U --multiline-dotall 'a\\nb'",
        ),
        (row!({"matchString": ["it's"]}), r"rg -i 'it'\''s'"),
    ] {
        assert_eq!(
            encode(&row).as_deref(),
            Ok(command),
            "{}",
            Value::Object(row.clone())
        );
    }
}

#[test]
fn refuses_rows_no_command_states() {
    for (row, field) in [
        (row!({"matchString": ["X"], "keyPath": "a.b"}), "keyPath"),
        (
            row!({"matchString": ["X"], "view": "relevance"}),
            "relevance",
        ),
        (
            row!({"matchString": ["X"], "sort": {"by": "matchCount"}}),
            "matchCount",
        ),
        (row!({"matchString": ["X"], "limit": 5}), "limit"),
        (row!({"matchString": ["X"], "fileHas": ["Y"]}), "fileHas"),
        (
            row!({"matchString": ["X"], "view": "matchOnly", "unique": "count"}),
            "unique",
        ),
        (
            row!({"matchString": ["X"], "defaultExcludes": false}),
            "defaultExcludes",
        ),
        (row!({"matchString": ["X"], "walkOffset": 3}), "walkOffset"),
        (row!({"path": "src"}), "matchString"),
    ] {
        let error = encode(&row).expect_err(field);
        assert!(error.to_string().contains(field), "{field}: {error}");
    }
}

/// Every row a command can state comes back from its command as the same
/// search: the field forms the 2026-12-10 benchmark agents sent, with
/// synthetic values.
#[test]
fn round_trips_rows() {
    let rows = [
        row!({"matchString": ["registerHandler"]}),
        row!({"matchString": ["fn\\s+\\w+"], "regexEngine": "rust", "include": ["*.rs"], "path": "src"}),
        row!({"matchString": ["TODO", "FIXME"], "caseMode": "insensitive", "view": "countMatches"}),
        row!({"matchString": ["x"], "regexEngine": "pcre2", "multiline": "on", "testCode": "only"}),
        row!({"matchString": ["Config"], "view": "files", "testCode": "exclude", "exclude": ["**/vendor/**"]}),
        row!({"matchString": ["a(b"], "contextLines": {"before": 0, "after": 4}, "wholeWord": true}),
        row!({"matchString": ["needle"], "includeHidden": true, "includeIgnored": true, "maxDepth": 3}),
        row!({"matchString": ["^use "], "regexEngine": "rust", "view": "countLines", "fileType": "rust"}),
        row!({"matchString": ["x"], "view": "filesWithout", "invertMatch": false, "path": "a b/c"}),
        row!({"matchString": ["Name"], "view": "matchOnly", "regexEngine": "rust", "caseMode": "smart"}),
        row!({"matchString": ["-flag"], "sort": {"by": "createdAt", "order": "asc"}}),
        row!({"matchString": ["x"], "sort": {"by": "path", "order": "desc"}, "path": "-dir"}),
        row!({"matchString": ["^"], "regexEngine": "rust", "caseMode": "sensitive"}),
        row!({"matchString": ["it's \"q\" $x `y`"]}),
    ];
    for row in rows {
        let command =
            encode(&row).unwrap_or_else(|error| panic!("{}: {error}", Value::Object(row.clone())));
        let back = decode(&command).unwrap_or_else(|error| panic!("{command}: {error}"));
        assert_eq!(effective(&back), effective(&row), "{command}");
        // A command a row encodes to is its one spelling.
        assert_eq!(encode(&back).as_deref(), Ok(command.as_str()));
    }
}

/// An empty pattern matches every line, as `rg -c ''` (a line count) and
/// `rg -n ''` mean it, beside other patterns and with `-F` too.
#[test]
fn an_empty_pattern_is_every_line() {
    for command in ["rg -c '' a.rs", "rg -c -F '' a.rs", "rg -c -e x -e '' a.rs"] {
        assert_eq!(decoded(command), decoded("rg -c '^' a.rs"), "{command}");
    }
}

/// A per-file limit has no localSearch form: the refusal names the two that
/// answer what it is sent for.
#[test]
fn a_per_file_limit_names_the_forms_that_answer_it() {
    for command in ["rg -m1 x src", "rg --max-count 1 x src"] {
        let refusal = refused(command);
        assert!(
            refusal.contains("-l") && refusal.contains("-c"),
            "{refusal}"
        );
        assert!(!refusal.contains("cursor"), "{refusal}");
    }
}

/// A caller's capped command is read as the search without its cap; a cap
/// that is no number does not read.
#[test]
fn a_capped_command_reads_as_the_search_without_its_cap() {
    for command in ["rg -m1 x src", "rg -wm 5 x src", "rg --max-count=3 x src"] {
        let read = readings(command).unwrap_or_else(|| panic!("{command}"));
        assert!(read.uncapped, "{command}");
        let plain = command.replace("-wm 5", "-w").replace("-m1 ", "");
        let plain = plain.replace("--max-count=3 ", "");
        assert_eq!(read.commands.len(), 1);
        assert_eq!(decoded(&read.commands[0]), decoded(&plain), "{command}");
    }
    assert!(readings("rg -m five x src").is_none());
    assert!(readings("rg x src").is_none());
}

/// rg's `-c` counts matches, not lines, when `-U` lets the pattern match a
/// line break (`rg --help`, `-c/--count`: "equivalent to --count-matches"):
/// such a command is the count-matches search, which states the number rg
/// prints. Without `-U`, with a pattern that cannot match a line break, or
/// inverted (rg counts the lines it prints), `-c` counts lines.
#[test]
fn a_multiline_count_of_a_pattern_that_can_match_a_line_break_counts_matches() {
    let view = |command: &str| decoded(command)["view"].clone();
    for command in [
        r"rg -U -c 'pub\s' src",
        r"rg -U -c 'b\nc' src",
        "rg -U -c '[^x]' src",
        "rg -U -c '(?s)pub.' src",
        "rg -U --multiline-dotall -c 'pub.' src",
        r"rg -U -c -e pub -e 'b\s' src",
        "rg -U -P -c pub src",
    ] {
        assert_eq!(
            view(command),
            view("rg --count-matches pub src"),
            "{command}"
        );
    }
    for command in [
        r"rg -c 'pub\s' src",
        "rg -U -c pub src",
        r"rg -U -c '\w+' src",
        "rg -U -F -c pub src",
        r"rg -U -v -c 'pub\s' src",
    ] {
        assert_eq!(view(command), view("rg -c pub src"), "{command}");
    }
}

/// A refusal names the flag it refuses once, at its start.
#[test]
fn a_refused_flag_is_named_once() {
    for flag in ["-T", "--type-not", "-L", "--follow", "-z", "-a", "-r", "-m"] {
        let refusal = refused(&format!("rg {flag} 1 foo src"));
        let why = refusal
            .strip_prefix(flag)
            .unwrap_or_else(|| panic!("{flag}: {refusal}"));
        assert!(
            !why.split([' ', ':', ',', '(', ')'])
                .any(|word| word == flag),
            "{refusal}"
        );
    }
}

/// A command that follows symlinks is refused with the command that runs:
/// the same search of the files its scope holds.
#[test]
fn a_command_that_follows_links_is_mended_to_the_search_of_its_scope() {
    for command in ["rg -L foo src", "rg --follow foo src", "rg -nL -w foo src"] {
        refused(command);
        let mended = mended(command).expect(command);
        let without = command
            .replace("-nL", "-n")
            .replace("-L ", "")
            .replace("--follow ", "");
        assert_eq!(decoded(&mended), decoded(&without), "{mended}");
    }
    assert_eq!(mended("rg -z foo src"), None);
}

/// An empty pattern has no hit to count or show, so the refusal says so in
/// the command's own words and names one that reads.
#[test]
fn an_empty_pattern_is_refused_where_a_hit_is_counted_or_shown() {
    for command in ["rg --count-matches '' src", "rg -o '' src", "rg -w '' src"] {
        let refusal = refused(command);
        assert!(refusal.contains("empty pattern"), "{refusal}");
        assert!(!refusal.contains("matchString"), "{refusal}");
        assert!(refusal.contains("-c ''"), "{refusal}");
    }
    assert_eq!(decoded("rg -c '' src")["view"], "countLines");
}

#[test]
fn boolean_long_flags_reject_attached_values_and_short_flags_preserve_leading_equals() {
    let err = refused("rg --hidden=false foo src");
    assert!(err.contains("takes no value"), "{err}");
    let err_ignore = refused("rg --no-ignore=true foo src");
    assert!(err_ignore.contains("takes no value"), "{err_ignore}");

    // ripgrep treats `-e=foo` as searching for the literal pattern `=foo`.
    assert_eq!(decoded("rg -e=foo src")["matchString"], json!(["=foo"]));
}
