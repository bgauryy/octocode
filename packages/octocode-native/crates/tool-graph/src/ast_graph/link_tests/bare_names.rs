//! A bare call binds by the scopes its language reads around it, never by the
//! first same-named declaration of the file: an enclosing function's nested
//! declaration, else the module's, else the import. A class member answers a
//! bare name only where the language has an implicit receiver. Each case asks
//! both directions, so a fix of a wrong link cannot lose the right one.
use super::*;

type CallerEdge = (&'static str, &'static str, &'static str);

/// A fixture and, per declaration, the calls that reach it.
struct Case {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    callers: &'static [(&'static str, &'static [CallerEdge])],
}

fn check(cases: &[Case]) {
    for case in cases {
        let temp = fixture(case.files);
        let root = ingested(&temp);
        for (target, expected) in case.callers {
            let expected = expected
                .iter()
                .map(|(id, via, confidence)| edge(id, via, confidence))
                .collect::<Vec<_>>();
            assert_eq!(
                caller_edges(root, target),
                expected,
                "{}: callers of {target}",
                case.name
            );
        }
    }
}

const PY_VIEWS: (&str, &str) = ("views.py", "def serve(request):\n    return 1\n");

#[test]
fn python_bare_call_binds_by_scope() {
    check(&[
        Case {
            name: "a method named as the import it calls",
            files: &[
                PY_VIEWS,
                (
                    "handlers.py",
                    "from views import serve\n\nclass Handler:\n    def serve(self, request):\n        return serve(request)\n\n    def again(self, request):\n        return self.serve(request)\n",
                ),
            ],
            callers: &[
                (
                    "views.py#serve",
                    &[("handlers.py#Handler.serve", "import", "high")],
                ),
                (
                    "handlers.py#Handler.serve",
                    &[("handlers.py#Handler.again", "local", "high")],
                ),
            ],
        },
        Case {
            name: "a nested function is visible only inside its parent",
            files: &[
                PY_VIEWS,
                (
                    "app.py",
                    "from views import serve\n\ndef outer():\n    def serve(r):\n        return 2\n\n    def inner():\n        return serve(1)\n\n    return serve(inner)\n\ndef direct():\n    return serve(1)\n",
                ),
            ],
            callers: &[
                (
                    "app.py#outer.serve",
                    &[
                        ("app.py#outer", "local", "high"),
                        ("app.py#outer.inner", "local", "high"),
                    ],
                ),
                ("views.py#serve", &[("app.py#direct", "import", "high")]),
            ],
        },
        Case {
            name: "the module's function, not the method",
            files: &[(
                "m.py",
                "def load(x):\n    return x\n\nclass Store:\n    def load(self):\n        return load(1)\n",
            )],
            callers: &[
                ("m.py#load", &[("m.py#Store.load", "local", "high")]),
                ("m.py#Store.load", &[]),
            ],
        },
        Case {
            name: "a class body sees the names it declared",
            files: &[(
                "m.py",
                "class Store:\n    def traced(fn):\n        return fn\n\n    @traced\n    def load(self):\n        return 1\n\n    cached = traced(load)\n",
            )],
            callers: &[(
                "m.py#Store.traced",
                &[
                    ("m.py#Store", "decorates:local", "high"),
                    ("m.py#Store.cached", "local", "high"),
                ],
            )],
        },
        Case {
            name: "an import written in the function binds before the module's name",
            files: &[
                PY_VIEWS,
                (
                    "shim.py",
                    "def serve(request):\n    from views import serve\n    return serve(request)\n\ndef direct():\n    return serve(1)\n",
                ),
            ],
            callers: &[
                ("views.py#serve", &[("shim.py#serve", "import", "high")]),
                ("shim.py#serve", &[("shim.py#direct", "local", "high")]),
            ],
        },
    ]);
}

#[test]
fn javascript_and_typescript_bare_call_binds_by_scope() {
    check(&[
        Case {
            name: "a method and a nested function named as the import",
            files: &[
                (
                    "views.ts",
                    "export function serve(n: number) { return n; }\n",
                ),
                (
                    "app.ts",
                    "import { serve } from './views';\nexport class Handler {\n  serve(n: number) { return serve(n); }\n}\nexport function outer() {\n  function serve(n: number) { return n; }\n  return serve(1);\n}\nexport const api = { serve(n: number) { return serve(n); } };\nexport function direct() { return serve(1); }\n",
                ),
            ],
            callers: &[
                (
                    "views.ts#serve",
                    &[
                        ("app.ts#Handler.serve", "import", "high"),
                        ("app.ts#api.serve", "import", "high"),
                        ("app.ts#direct", "import", "high"),
                    ],
                ),
                ("app.ts#Handler.serve", &[]),
                ("app.ts#outer.serve", &[("app.ts#outer", "local", "high")]),
            ],
        },
        Case {
            name: "JavaScript reads the same scopes",
            files: &[
                ("views.js", "export function serve(n) { return n; }\n"),
                (
                    "app.js",
                    "import { serve } from './views.js';\nexport function outer() {\n  function serve(n) { return n; }\n  return serve(1);\n}\nexport function direct() { return serve(1); }\n",
                ),
            ],
            callers: &[
                ("views.js#serve", &[("app.js#direct", "import", "high")]),
                ("app.js#outer.serve", &[("app.js#outer", "local", "high")]),
            ],
        },
        Case {
            name: "a reopened TypeScript namespace is one scope",
            files: &[(
                "n.ts",
                "namespace N {\n  export function helper() { return 1; }\n}\nnamespace N {\n  export function run() { return helper(); }\n}\n",
            )],
            callers: &[("n.ts#N.helper", &[("n.ts#N.run", "local", "high")])],
        },
    ]);
}

const RS_VIEWS: (&str, &str) = ("src/views.rs", "pub fn serve(n: i32) -> i32 { n }\n");

#[test]
fn rust_bare_call_binds_by_scope() {
    check(&[
        Case {
            name: "an associated and a nested function named as the import",
            files: &[
                CARGO_APP,
                ("src/lib.rs", "mod app;\nmod views;\n"),
                RS_VIEWS,
                (
                    "src/app.rs",
                    "use crate::views::serve;\npub struct Handler;\nimpl Handler {\n    pub fn serve(n: i32) -> i32 { serve(n) }\n}\npub fn outer() -> i32 {\n    fn serve(n: i32) -> i32 { n }\n    serve(1)\n}\npub fn direct() -> i32 { serve(1) }\n",
                ),
            ],
            callers: &[
                (
                    "src/views.rs#serve",
                    &[
                        ("src/app.rs#Handler.serve", "import", "high"),
                        ("src/app.rs#direct", "import", "high"),
                    ],
                ),
                ("src/app.rs#Handler.serve", &[]),
                (
                    "src/app.rs#outer.serve",
                    &[("src/app.rs#outer", "local", "high")],
                ),
            ],
        },
        Case {
            name: "an inline module's item is visible there and where a use brings it",
            files: &[
                CARGO_APP,
                (
                    "src/lib.rs",
                    "pub mod views;\nuse imp::imported;\npub mod imp {\n    pub fn helper() -> i32 { 1 }\n    pub fn imported() -> i32 { helper() }\n}\npub mod other {\n    use crate::views::serve;\n    pub fn run() -> i32 { serve(1) }\n}\npub fn serve() -> i32 { imported() }\n#[cfg(test)]\nmod tests {\n    use super::*;\n    fn checks() { serve(); }\n}\n",
                ),
                RS_VIEWS,
            ],
            callers: &[
                (
                    "src/lib.rs#imp.helper",
                    &[("src/lib.rs#imp.imported", "local", "high")],
                ),
                (
                    "src/lib.rs#imp.imported",
                    &[("src/lib.rs#serve", "local", "high")],
                ),
                (
                    "src/lib.rs#serve",
                    &[("src/lib.rs#tests.checks", "local", "high")],
                ),
                (
                    "src/views.rs#serve",
                    &[("src/lib.rs#other.run", "import", "high")],
                ),
            ],
        },
        Case {
            name: "a use written in the function binds before the module's name",
            files: &[
                CARGO_APP,
                (
                    "src/lib.rs",
                    "pub mod views;\npub fn serve(n: i32) -> i32 {\n    use crate::views::serve;\n    serve(n)\n}\npub fn direct() -> i32 { serve(1) }\n",
                ),
                RS_VIEWS,
            ],
            callers: &[
                (
                    "src/views.rs#serve",
                    &[("src/lib.rs#serve", "import", "high")],
                ),
                (
                    "src/lib.rs#serve",
                    &[("src/lib.rs#direct", "local", "high")],
                ),
            ],
        },
    ]);
}

#[test]
fn go_bare_call_binds_by_scope() {
    check(&[Case {
        name: "a method named as the package function it calls",
        files: &[
            ("go.mod", "module example.com/app\n"),
            (
                "app.go",
                "package app\n\ntype Handler struct{}\n\nfunc (h Handler) Serve() int { return Serve() }\n\nfunc scoped() int {\n\ttype Size int\n\treturn int(Size(1))\n}\n\nfunc direct() int { return int(Size(2)) }\n",
            ),
            (
                "views.go",
                "package app\n\ntype Size int\n\nfunc Serve() int { return 1 }\n",
            ),
        ],
        callers: &[
            (
                "views.go#Serve",
                &[("app.go#Handler.Serve", "same-package", "high")],
            ),
            ("app.go#Handler.Serve", &[]),
        ],
    }]);
}

/// C++ has an implicit receiver: a member, its own or a base's, answers a bare
/// name in its class's functions, defined inside the body or out of line; no
/// other class's member ever does.
#[test]
fn cpp_and_cuda_bare_call_binds_by_scope() {
    for (file, ids) in [
        (
            "m.cpp",
            [
                "m.cpp#helper",
                "m.cpp#direct",
                "m.cpp#Base.helper",
                "m.cpp#Widget.draw",
                "m.cpp#Widget.paint@2",
                "m.cpp#Other.helper",
                "m.cpp#Other.run",
                "m.cpp#Plain.run",
            ],
        ),
        (
            "m.cu",
            [
                "m.cu#helper",
                "m.cu#direct",
                "m.cu#Base.helper",
                "m.cu#Widget.draw",
                "m.cu#Widget.paint@2",
                "m.cu#Other.helper",
                "m.cu#Other.run",
                "m.cu#Plain.run",
            ],
        ),
    ] {
        let [free, direct, base, draw, paint, member, run, plain] = ids;
        let temp = fixture(&[(
            file,
            "int helper() { return 1; }\nint direct() { return helper(); }\nstruct Base { int helper() { return 2; } };\nstruct Widget : Base { int draw() { return helper(); } int paint(); };\nint Widget::paint() { return helper(); }\nstruct Other { int helper() { return 3; } int run() { return helper(); } };\nstruct Plain { int run() { return helper(); } };\n",
        )]);
        let root = ingested(&temp);
        assert_eq!(
            caller_edges(root, free),
            [edge(plain, "local", "high"), edge(direct, "local", "high")],
            "{file}"
        );
        assert_eq!(
            caller_edges(root, base),
            [
                edge(draw, "inherited", "high"),
                edge(paint, "inherited", "high")
            ],
            "{file}"
        );
        assert_eq!(
            caller_edges(root, member),
            [edge(run, "local", "high")],
            "{file}"
        );
    }
}

/// A namespace reopened in the file is one scope; a name of another namespace
/// may come in through a using directive or the argument's type, which the
/// facts do not record: it links, and not as certain.
#[test]
fn cpp_namespace_names_bind_in_their_namespace_and_are_candidates_outside_it() {
    check(&[Case {
        name: "namespaces",
        files: &[(
            "n.cpp",
            "namespace a { int helper() { return 1; } }\nnamespace a { int inside() { return helper(); } }\nnamespace b { int helper() { return 2; } int own() { return helper(); } }\nnamespace c { int only() { return 3; } }\nusing namespace c;\nint outside() { return only(); }\n",
        )],
        callers: &[
            ("n.cpp#a.helper", &[("n.cpp#a.inside", "local", "high")]),
            ("n.cpp#b.helper", &[("n.cpp#b.own", "local", "high")]),
            ("n.cpp#c.only", &[("n.cpp#outside", "local", "medium")]),
        ],
    }]);
}

/// A constructor is named where its class is: from a function beside the
/// class, and from the class that holds it.
#[test]
fn cpp_constructor_is_named_where_its_class_is() {
    check(&[Case {
        name: "constructors",
        files: &[(
            "h.cpp",
            "namespace num {\nstruct half { half(int v) {} };\nhalf twice(int v) { return half(v); }\nstruct Iterator {\n  struct Params { Params(int v) {} };\n  Params make() { return Params(1); }\n};\n}\n",
        )],
        callers: &[
            (
                "h.cpp#num.half.half",
                &[("h.cpp#num.twice", "local", "high")],
            ),
            (
                "h.cpp#num.Iterator.Params.Params",
                &[("h.cpp#num.Iterator.make", "local", "high")],
            ),
        ],
    }]);
}

/// Another class's member is out of a free function's reach. Where the parse
/// does not settle the function's scope (the file parsed past an error, or a
/// macro declares the function and may make it a member), the member is a
/// candidate, never certain.
#[test]
fn cpp_member_is_a_candidate_only_where_the_callers_scope_is_not_settled() {
    let class = "struct Fixture { int count() { return 1; } };\n";
    for (name, rest, expected) in [
        ("free", "int scan() { return count(); }\n", None),
        (
            "recovered",
            "int scan() { return count(); }\nint broken( { ;\n",
            Some("m.cpp#scan"),
        ),
        (
            "macro",
            "TEST_F(Fixture, counts) { count(); }\n",
            Some("m.cpp#TEST_F"),
        ),
    ] {
        let source = format!("{class}{rest}");
        let temp = fixture(&[("m.cpp", &source)]);
        let callers = caller_edges(ingested(&temp), "m.cpp#Fixture.count");
        let expected = expected.map(|id| edge(id, "local", "medium"));
        assert_eq!(callers, Vec::from_iter(expected), "{name}");
    }
}

/// A class whose base has its own name extends the one an outer scope or an
/// import binds: its members reach what that base declares.
#[test]
fn python_base_of_the_classs_own_name_is_the_outer_one() {
    check(&[Case {
        name: "a nested class named as its base",
        files: &[
            (
                "base.py",
                "class Handle:\n    def origin(self):\n        return 1\n",
            ),
            (
                "m.py",
                "class Item:\n    def origin(self):\n        return 1\n\nclass Pipe:\n    class Item(Item):\n        def release(self):\n            return self.origin()\n",
            ),
            (
                "n.py",
                "from base import Handle\n\nclass Handle(Handle):\n    def release(self):\n        return self.origin()\n",
            ),
        ],
        callers: &[
            (
                "m.py#Item.origin",
                &[("m.py#Pipe.Item.release", "inherited", "high")],
            ),
            (
                "base.py#Handle.origin",
                &[("n.py#Handle.release", "inherited", "high")],
            ),
        ],
    }]);
}

#[test]
fn c_bare_call_binds_the_files_function() {
    check(&[Case {
        name: "C",
        files: &[
            ("a.h", "int serve(int n);\n"),
            ("a.c", "#include \"a.h\"\nint serve(int n) { return n; }\n"),
            (
                "b.c",
                "#include \"a.h\"\nstruct ops { int (*serve)(int); };\nstatic int helper(void) { return serve(1); }\nint run(void) { return helper(); }\n",
            ),
        ],
        callers: &[
            ("b.c#helper", &[("b.c#run", "local", "high")]),
            ("a.c#serve", &[("b.c#helper", "same-package", "medium")]),
        ],
    }]);
}

/// Java, C# and Scala have an implicit receiver: a bare name is a member of an
/// enclosing class, never of another class of the file.
#[test]
fn java_csharp_and_scala_bare_call_binds_the_enclosing_class_member() {
    check(&[
        Case {
            name: "Java",
            files: &[(
                "A.java",
                "class A {\n  int serve() { return 1; }\n  int run() { return serve(); }\n  class Inner { int deep() { return serve(); } }\n}\nclass B {\n  int serve() { return 2; }\n}\nclass C {\n  int run() { return serve(); }\n}\n",
            )],
            callers: &[
                (
                    "A.java#A.serve",
                    &[
                        ("A.java#A.Inner.deep", "local", "high"),
                        ("A.java#A.run", "local", "high"),
                    ],
                ),
                ("A.java#B.serve", &[]),
            ],
        },
        Case {
            name: "C#",
            files: &[(
                "A.cs",
                "class A {\n  int Serve() { return 1; }\n  int Run() { return Serve(); }\n  int Local() { int Serve() { return 3; } return Serve(); }\n}\nclass B { int Serve() { return 2; } }\nclass C { int Run() { return Serve(); } }\n",
            )],
            callers: &[
                ("A.cs#A.Serve", &[("A.cs#A.Run", "local", "high")]),
                ("A.cs#A.Local.Serve", &[("A.cs#A.Local", "local", "high")]),
                ("A.cs#B.Serve", &[]),
            ],
        },
        Case {
            name: "Scala",
            files: &[(
                "a.scala",
                "object A {\n  def serve(): Int = 1\n  def run(): Int = serve()\n  def local(): Int = { def serve(): Int = 3; serve() }\n}\nobject B { def serve(): Int = 2 }\nobject C { def run(): Int = serve() }\n",
            )],
            callers: &[
                ("a.scala#A.serve", &[("a.scala#A.run", "local", "high")]),
                (
                    "a.scala#A.local.serve",
                    &[("a.scala#A.local", "local", "high")],
                ),
                ("a.scala#B.serve", &[]),
            ],
        },
    ]);
}
