//! A source of nested declarations and the 17 ranges reads of the O4 retest
//! over it (`ghGetFileContent` on a pinned file): a read from a
//! declaration's head, from inside it, to its last line, across two
//! declarations, and around a nested one. Every read that leaves part of a
//! declaration it touches unread names that declaration and its unread
//! lines, and the reads it offers return exactly those lines, once, and end.
//! Each layer walks the reads with its own call ([`check_walk`] judges it).
use std::collections::BTreeSet;

/// A declaration's name line through its last line (1-based, inclusive).
pub type Span = (usize, usize);

/// The source and each declaration in it, by name.
pub struct Shapes {
    pub text: String,
    pub declared: Vec<(&'static str, Span)>,
}

/// One retest case: the ranges it reads and the declarations it leaves
/// lines of unread, by name.
pub struct Case {
    pub name: &'static str,
    pub ranges: Vec<Span>,
    pub cut: Vec<&'static str>,
}

/// Writes the source one line at a time and records each declaration.
#[derive(Default)]
struct Writer {
    lines: Vec<String>,
    declared: Vec<(&'static str, Span)>,
}

impl Writer {
    fn line(&mut self, text: String) -> usize {
        self.lines.push(text);
        self.lines.len()
    }

    fn steps(&mut self, indent: &str, count: usize) {
        for _ in 0..count {
            let at = self.lines.len() + 1;
            self.line(format!("{indent}step({at});"));
        }
    }

    /// `head {`, the body `body` writes one level in, `return`, `}`.
    fn block(
        &mut self,
        indent: &str,
        name: &'static str,
        head: &str,
        body: impl FnOnce(&mut Self, &str),
    ) {
        let start = self.line(format!("{indent}{head} {{"));
        let inner = format!("{indent}  ");
        body(self, &inner);
        self.line(format!("{inner}return {start};"));
        let end = self.line(format!("{indent}}}"));
        self.declared.push((name, (start, end)));
    }

    fn function(&mut self, indent: &str, name: &'static str, body: impl FnOnce(&mut Self, &str)) {
        self.block(indent, name, &format!("function {name}(): number"), body);
    }

    fn method(&mut self, indent: &str, name: &'static str, steps: usize) {
        self.block(indent, name, &format!("{name}(): number"), |w, inner| {
            w.steps(inner, steps);
        });
    }
}

impl Shapes {
    /// The shapes of the rated file (follow-redirects `index.js`): two
    /// adjacent top-level functions, a function holding two nested ones and
    /// lines of its own, one holding three helpers, and a class of two
    /// methods. TypeScript, read at a `.ts` path.
    pub fn new() -> Self {
        let mut w = Writer::default();
        w.line("declare function step(n: number): void;".to_owned());
        w.function("", "perform", |w, inner| w.steps(inner, 12));
        w.line(String::new());
        w.line("// Processes a response.".to_owned());
        w.function("", "process", |w, inner| w.steps(inner, 20));
        w.function("", "wrap", |w, inner| {
            w.steps(inner, 2);
            w.function(inner, "request", |w, inner| w.steps(inner, 8));
            w.steps(inner, 1);
            w.function(inner, "get", |w, inner| w.steps(inner, 4));
            w.steps(inner, 1);
        });
        w.function("", "timer", |w, inner| {
            w.steps(inner, 1);
            w.function(inner, "a", |w, inner| w.steps(inner, 2));
            w.steps(inner, 2);
            w.function(inner, "b", |w, inner| w.steps(inner, 3));
            w.function(inner, "c", |w, inner| w.steps(inner, 2));
            w.steps(inner, 1);
        });
        let start = w.line("class Holder {".to_owned());
        w.method("  ", "first", 8);
        w.method("  ", "other", 8);
        let end = w.line("}".to_owned());
        w.declared.push(("Holder", (start, end)));
        w.line("const tail = 0;".to_owned());
        w.declared.sort_by_key(|&(_, span)| span);
        Self {
            text: w.lines.iter().map(|line| format!("{line}\n")).collect(),
            declared: w.declared,
        }
    }

    pub fn span(&self, name: &str) -> Span {
        let found = self.declared.iter().find(|(declared, _)| *declared == name);
        assert!(found.is_some(), "no declaration {name}");
        found.map_or((0, 0), |&(_, span)| span)
    }

    pub fn spans(&self) -> Vec<Span> {
        self.declared.iter().map(|&(_, span)| span).collect()
    }

    /// The 17 cases: six from a head, five inside a declaration, then the
    /// six the first fix left silent: to a last line (`500-519` of
    /// `409-519`), across two declarations, and around a nested one.
    pub fn cases(&self) -> Vec<Case> {
        let s = |name: &str| self.span(name);
        let (perform, process) = (s("perform"), s("process"));
        let (wrap, request) = (s("wrap"), s("request"));
        let (timer, a) = (s("timer"), s("a"));
        let (holder, first, other) = (s("Holder"), s("first"), s("other"));
        let case = |name, ranges: Vec<Span>, cut: Vec<&'static str>| Case { name, ranges, cut };
        vec![
            case(
                "process head",
                vec![(process.0, process.0 + 3)],
                vec!["process"],
            ),
            case(
                "perform head",
                vec![(perform.0, perform.0 + 3)],
                vec!["perform"],
            ),
            case(
                "wrap head into request",
                vec![(wrap.0, request.0 + 2)],
                vec!["wrap", "request"],
            ),
            case("timer head through a", vec![(timer.0, a.1)], vec!["timer"]),
            case(
                "class head into first",
                vec![(holder.0, first.0 + 2)],
                vec!["Holder", "first"],
            ),
            case(
                "timer head line",
                vec![(timer.0, timer.0 + 1)],
                vec!["timer"],
            ),
            case(
                "process middle",
                vec![(process.0 + 4, process.0 + 9)],
                vec!["process"],
            ),
            case(
                "perform middle",
                vec![(perform.0 + 4, perform.0 + 7)],
                vec!["perform"],
            ),
            case(
                "process two ranges",
                vec![
                    (process.0 + 2, process.0 + 4),
                    (process.0 + 8, process.0 + 10),
                ],
                vec!["process"],
            ),
            case("timer own lines", vec![(a.1 + 1, a.1 + 2)], vec!["timer"]),
            case(
                "wrap own lines",
                vec![(wrap.0 + 1, wrap.0 + 2)],
                vec!["wrap"],
            ),
            case(
                "process to its last line",
                vec![(process.0 + 15, process.1)],
                vec!["process"],
            ),
            case(
                "perform to its last line",
                vec![(perform.1 - 3, perform.1)],
                vec!["perform"],
            ),
            case(
                "perform tail into process",
                vec![(perform.1 - 3, process.0 + 3)],
                vec!["perform", "process"],
            ),
            case(
                "first tail into other",
                vec![(first.1 - 2, other.0 + 2)],
                vec!["Holder", "first", "other"],
            ),
            case("request whole inside wrap", vec![request], vec!["wrap"]),
            case(
                "first middle inside Holder",
                vec![(first.0 + 2, first.0 + 4)],
                vec!["Holder", "first"],
            ),
        ]
    }
}

impl Default for Shapes {
    fn default() -> Self {
        Self::new()
    }
}

/// Every line of `spans`.
pub fn lines_of(spans: impl IntoIterator<Item = Span>) -> BTreeSet<usize> {
    spans
        .into_iter()
        .flat_map(|(start, end)| start..=end)
        .collect()
}

/// Consecutive runs of `lines`.
pub fn runs(lines: &BTreeSet<usize>) -> Vec<Span> {
    let mut runs: Vec<Span> = Vec::new();
    for &line in lines {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == line => run.1 = line,
            _ => runs.push((line, line)),
        }
    }
    runs
}

/// The declarations of `declared` a read showing `shown` touches and leaves
/// lines of unread: the ones the read must name.
pub fn cut(declared: &[Span], shown: &BTreeSet<usize>) -> Vec<Span> {
    declared
        .iter()
        .copied()
        .filter(|&span| {
            let lines = lines_of([span]);
            !lines.is_disjoint(shown) && !lines.is_subset(shown)
        })
        .collect()
}

/// The warning that names `span` and the lines of it `shown` leaves unread.
pub fn warning(span: Span, shown: &BTreeSet<usize>) -> String {
    let unread: BTreeSet<usize> = lines_of([span]).difference(shown).copied().collect();
    let named = |(start, end): Span| format!("{start}-{end}");
    let unread = runs(&unread)
        .into_iter()
        .map(named)
        .collect::<Vec<_>>()
        .join(", ");
    format!("Block {}. Unread {unread}.", named(span))
}

/// What one walk read: the lines the first read showed, its warnings, and
/// the lines each later read showed (its pages, the saved remainders and
/// their pages), in the order they were read.
pub struct Walked<'a> {
    pub first: &'a BTreeSet<usize>,
    pub warnings: &'a [String],
    pub later: &'a [BTreeSet<usize>],
}

impl Shapes {
    /// Judges one walk of `case`: the rule ([`cut`]) names the case's
    /// declarations, and [`check_walk`] holds.
    pub fn check(&self, case: &Case, walked: &Walked<'_>) {
        let mut expected: Vec<Span> = case.cut.iter().map(|name| self.span(name)).collect();
        expected.sort_unstable();
        assert_eq!(
            cut(&self.spans(), walked.first),
            expected,
            "{}: the rule names the case's declarations",
            case.name
        );
        check_walk(case.name, &self.spans(), &case.ranges, walked);
    }
}

/// Judges one walk of a read of `ranges` over a source declaring
/// `declared`: the first read's warnings name exactly the declarations it
/// leaves lines of unread ([`cut`]), each with those lines; every later read
/// shows only lines no earlier read showed; together they show exactly the
/// selection and those declarations, so each declaration the walk touches
/// is read whole, once.
pub fn check_walk(name: &str, declared: &[Span], ranges: &[Span], walked: &Walked<'_>) {
    let first = walked.first;
    let expected = cut(declared, first);
    let blocks: BTreeSet<&String> = walked
        .warnings
        .iter()
        .filter(|warning| warning.starts_with("Block "))
        .collect();
    let named: BTreeSet<String> = expected.iter().map(|&span| warning(span, first)).collect();
    assert_eq!(
        blocks,
        named.iter().collect::<BTreeSet<_>>(),
        "{name}: one warning per declaration left partly unread"
    );
    let mut seen = first.clone();
    for (step, page) in walked.later.iter().enumerate() {
        assert!(
            seen.is_disjoint(page),
            "{name}: read {} repeats a shown line: {:?}",
            step + 2,
            page.intersection(&seen).collect::<Vec<_>>()
        );
        seen.extend(page.iter().copied());
    }
    let selected = lines_of(ranges.iter().copied());
    let whole: BTreeSet<usize> = selected
        .union(&lines_of(expected.iter().copied()))
        .copied()
        .collect();
    assert_eq!(
        runs(&seen),
        runs(&whole),
        "{name}: the walk reads the selection and each cut declaration once"
    );
    for &span in declared {
        let lines = lines_of([span]);
        assert!(
            lines.is_disjoint(&seen) || lines.is_subset(&seen),
            "{name}: the walk leaves {span:?} partly unread"
        );
    }
}
