//! C#: a simple method name binds the enclosing class (all its partial
//! parts) and its base classes, then a `using static` type; `base.M()` the
//! base class; types bind lexically, through a `using` alias, the caller's
//! namespace chain, then `using` namespaces.
use super::*;

const BASE: (&str, &str) = (
    "src/Core/Base.cs",
    "namespace Acme.Core\n{\n    public class Base\n    {\n        public virtual int Over() { return 1; }\n        public int BaseOp() { return 2; }\n    }\n}\n",
);
const UTIL: [(&str, &str); 3] = [
    (
        "src/Util/Strings.cs",
        "namespace Acme.Util;\n\npublic class Strings\n{\n    public static int Pad(int x) { return x; }\n    public int Inst() { return 1; }\n}\n",
    ),
    (
        "src/Util/Maths.cs",
        "namespace Acme.Util;\n\npublic static class Maths\n{\n    public static int Square(int x) { return x * x; }\n}\n",
    ),
    (
        "src/Util/Helper.cs",
        "namespace Acme.Util;\n\npublic class Helper\n{\n    public int Help() { return 1; }\n}\n",
    ),
];
const OTHER_HELPER: (&str, &str) = (
    "src/Other/Helper.cs",
    "namespace Acme.Other;\n\npublic class Helper\n{\n    public int Help() { return 2; }\n    public int Stray() { return 3; }\n}\n",
);

fn csharp(extra: &[(&'static str, &'static str)]) -> octocode_runtime_base::test_support::Fixture {
    let mut files = vec![BASE, OTHER_HELPER];
    files.extend_from_slice(&UTIL);
    files.extend_from_slice(extra);
    fixture(&files)
}

#[test]
fn base_this_and_bare_calls_bind_the_class_and_its_bases() {
    let temp = csharp(&[(
        "src/Core/Child.cs",
        "namespace Acme.Core;\n\npublic class Child : Base\n{\n    public override int Over() { return base.Over() + this.BaseOp() + BaseOp() + Stray(); }\n    class Inner { int In() { return BaseOp() + Local(); int Local() => 1; } }\n    int Local() => 2;\n}\n",
    )]);
    let root = ingested(&temp);
    let base = "src/Core/Base.cs#Acme.Core.Base";
    assert_eq!(
        callees(root, "src/Core/Child.cs#Child.Over"),
        [
            to(&format!("{base}.BaseOp"), "inherited"),
            to(&format!("{base}.Over"), "inherited"),
        ]
    );
    // A local function shadows the outer class's same-named method.
    assert_eq!(
        callees(root, "src/Core/Child.cs#Child.Inner.In"),
        [
            to(&format!("{base}.BaseOp"), "inherited"),
            to("src/Core/Child.cs#Child.Inner.In.Local", "local"),
        ]
    );
}

/// Partial parts of one class (same namespace and name) share members; a
/// same-named class of another namespace is a different class.
#[test]
fn partial_classes_are_one_class_across_files() {
    let temp = csharp(&[
        (
            "src/Core/Child.cs",
            "namespace Acme.Core;\n\npublic partial class Child\n{\n    int A() { return Other(); }\n}\n",
        ),
        (
            "src/Core/Child.Part.cs",
            "namespace Acme.Core\n{\n    public partial class Child : Base\n    {\n        int Other() { return BaseOp(); }\n    }\n}\n",
        ),
        (
            "src/Core/Elsewhere.cs",
            "namespace Acme.Elsewhere;\n\npublic partial class Child\n{\n    int Other() { return 0; }\n    int B() { return BaseOp(); }\n}\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        callees(root, "src/Core/Child.cs#Child.A"),
        [to("src/Core/Child.Part.cs#Acme.Core.Child.Other", "local")]
    );
    assert_eq!(
        callees(root, "src/Core/Child.Part.cs#Acme.Core.Child.Other"),
        [to("src/Core/Base.cs#Acme.Core.Base.BaseOp", "inherited")]
    );
    assert_eq!(callees(root, "src/Core/Elsewhere.cs#Child.B"), []);
}

/// `using N;` and the caller's namespace bring types in; an alias names its
/// type; `using static T;` brings `T`'s members in; another namespace's
/// same-named type stays out.
#[test]
fn usings_and_namespaces_bind_types() {
    let temp = csharp(&[(
        "src/App/Use.cs",
        "using Acme.Util;\nusing static Acme.Util.Maths;\nusing H = Acme.Other.Helper;\n\nnamespace Acme.App;\n\npublic class Use\n{\n    private readonly H helper = new H();\n    int A() { return Strings.Pad(1) + Square(2) + helper.Help(); }\n    int B() { var s = new Strings(); return s.Inst() + new Helper().Help(); }\n}\n",
    )]);
    let root = ingested(&temp);
    let other = "src/Other/Helper.cs#Helper";
    assert_eq!(
        callees(root, "src/App/Use.cs#Use.A"),
        [
            to(&format!("{other}.Help"), "receiver-type"),
            to("src/Util/Maths.cs#Maths.Square", "import"),
            to("src/Util/Strings.cs#Strings.Pad", "type-qualified"),
        ]
    );
    // A field initializer's call is the field's own.
    assert_eq!(
        callees(root, "src/App/Use.cs#Use.helper"),
        [to(other, "constructs:import")]
    );
    let util = "src/Util/Helper.cs#Helper";
    assert_eq!(
        callees(root, "src/App/Use.cs#Use.B"),
        [
            to(util, "constructs:import-glob"),
            to(&format!("{util}.Help"), "receiver-type"),
            to("src/Util/Strings.cs#Strings", "constructs:import-glob"),
            to("src/Util/Strings.cs#Strings.Inst", "receiver-type"),
        ]
    );
}

/// Without a `using`, a type or static method of another namespace is not
/// in scope; an extension method's receiver type is unknown; a literal
/// receiver names nothing.
#[test]
fn names_out_of_scope_stay_unlinked() {
    let temp = csharp(&[
        (
            "src/Util/Extensions.cs",
            "namespace Acme.Util;\n\npublic static class Extensions\n{\n    public static int Shout(this string s) { return s.Length; }\n}\n",
        ),
        (
            "src/App/Plain.cs",
            "namespace Acme.App;\n\npublic class Plain\n{\n    int A() { return Square(2) + Help() + \"Pad\".Shout() + new Strings().Inst(); }\n}\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(callees(root, "src/App/Plain.cs#Plain.A"), []);
}

/// Interface and struct receivers bind their declared type; a nested type
/// path binds the nested type; a property read is no call.
#[test]
fn interfaces_structs_and_nested_types_bind_their_type() {
    let temp = csharp(&[(
        "src/Core/Shapes.cs",
        "namespace Acme.Core;\n\npublic interface IShape { int Area(); }\npublic struct Square : IShape { public int Area() => 1; public int Side { get; set; } }\npublic class Outer { public class Inner { public static int Make() => 1; } }\npublic class Use { int U(IShape s, Square q) { return s.Area() + q.Area() + Outer.Inner.Make() + q.Side; } }\n",
    )]);
    let root = ingested(&temp);
    assert_eq!(
        callees(root, "src/Core/Shapes.cs#Use.U"),
        [
            to("src/Core/Shapes.cs#IShape.Area", "receiver-type"),
            to("src/Core/Shapes.cs#Outer.Inner.Make", "type-qualified"),
            to("src/Core/Shapes.cs#Square.Area", "receiver-type"),
        ]
    );
}

/// A conditional or null-forgiving access on `this` is still `this`.
#[test]
fn conditional_access_on_this_binds_the_member() {
    let temp = fixture(&[(
        "src/Box.cs",
        "class Box {\n  void Helper() {}\n  void Maybe() { this?.Helper(); }\n  void Sure() { this!.Helper(); }\n}\n",
    )]);
    let root = ingested(&temp);
    let helper = "src/Box.cs#Box.Helper";
    assert_eq!(callees(root, "src/Box.cs#Box.Maybe"), [to(helper, "local")]);
    assert_eq!(callees(root, "src/Box.cs#Box.Sure"), [to(helper, "local")]);
}

/// Overloads filter by structural arity: a default makes a parameter
/// optional, `params` is variadic, and an extension method's `this` receiver
/// is a first argument when called statically (the receiver form is covered by
/// the syntax crate's arity tests).
#[test]
fn csharp_overloads_filter_structural_arity() {
    let temp = fixture(&[
        (
            "Ops.cs",
            r#"
public static class Ops
{
    public static int F(int a) { return a; }
    public static int F(int a, int b) { return a + b; }
    public static int G(int a, int b = 2, int c = 3) { return a; }
    public static int H(int a, params string[] rest) { return a; }
    public static int Ext(this string s, int n) { return n; }
}
"#,
        ),
        (
            "Use.cs",
            r#"
public class Use
{
    int one() { return Ops.F(1); }
    int two() { return Ops.F(1, 2); }
    int none() { return Ops.F(); }
    int defaults_low() { return Ops.G(1); }
    int defaults_high() { return Ops.G(1, 2, 3); }
    int too_many() { return Ops.G(1, 2, 3, 4); }
    int params_none() { return Ops.H(1); }
    int params_many() { return Ops.H(1, "a", "b", "c"); }
    int ext_static(string s) { return Ops.Ext(s, 1); }
    int ext_wrong() { return Ops.Ext(1, 2, 3); }
}
"#,
        ),
    ]);
    let root = ingested(&temp);
    let ids = |caller: &str| {
        callees(root, caller)
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    let use_ = |name: &str| format!("Use.cs#Use.{name}");
    assert_eq!(ids(&use_("one")), ["Ops.cs#Ops.F@1"]);
    assert_eq!(ids(&use_("two")), ["Ops.cs#Ops.F@2"]);
    assert!(ids(&use_("none")).is_empty());
    assert_eq!(ids(&use_("defaults_low")), ["Ops.cs#Ops.G"]);
    assert_eq!(ids(&use_("defaults_high")), ["Ops.cs#Ops.G"]);
    assert!(ids(&use_("too_many")).is_empty());
    assert_eq!(ids(&use_("params_none")), ["Ops.cs#Ops.H"]);
    assert_eq!(ids(&use_("params_many")), ["Ops.cs#Ops.H"]);
    assert_eq!(ids(&use_("ext_static")), ["Ops.cs#Ops.Ext"]);
    assert!(ids(&use_("ext_wrong")).is_empty());
}

#[test]
fn a_call_no_overload_accepts_is_unresolved_as_an_arity_mismatch() {
    let temp = fixture(&[(
        "Ops.cs",
        "public static class Ops\n{\n    public static int F(int a) { return a; }\n    public static int F(int a, int b) { return a + b; }\n    static int Use() { return F(1, 2, 3); }\n}\n",
    )]);
    let root = temp.0.as_path();
    let out = ingest(root, root);
    assert_eq!(out.value.get("error"), None, "{}", out.value);
    assert_eq!(
        out.value["calls"]["unresolvedByReason"]["arity-mismatch"], 1,
        "{}",
        out.value
    );
}

/// `Type.GetType("A.B")` and `Activator.CreateInstance("asm", "A.B")` name a
/// type by a fully qualified literal; a name no in-repo type has stays
/// unresolved.
#[test]
fn reflective_type_literals_link_the_named_class() {
    let temp = csharp(&[
        ("B.cs", "namespace Acme { public class B {} }\n"),
        (
            "Use.cs",
            "namespace Acme.Host {\n  class Use {\n    void Load() {\n      System.Type.GetType(\"Acme.B\");\n      Activator.CreateInstance(\"asm\", \"Acme.B\");\n      Type.GetType(\"Nowhere.Missing\");\n      Type.GetType(\"Nowhere.B\");\n    }\n  }\n}\n",
        ),
    ]);
    let root = ingested(&temp);
    let edges = call_edges(root, "Use.cs#Acme.Host.Use.Load");
    let reflected = edges
        .iter()
        .filter(|(_, via, _)| via.starts_with("reflects:"))
        .map(|(id, _, _)| id.as_str())
        .collect::<Vec<_>>();
    // Both literal sites reach the one class: one edge.
    assert_eq!(reflected, ["B.cs#Acme.B"], "{edges:?}");
    assert_eq!(edges.len(), 1, "{edges:?}");
}

/// C# `foreach` binds its iteration variable scoped to the loop body without
/// poisoning the enclosing method's argument assessment.
#[test]
fn csharp_foreach_keeps_method_arguments_assessed() {
    let temp = fixture(&[(
        "Runner.cs",
        "class Handler {}\nclass item {}\nclass Runner {\n  void Sink(object cb) {}\n  void Run(int[] items) {\n    foreach (var item in items) {\n      Sink(item);\n      Sink(Handler);\n    }\n    Sink(item);\n  }\n}\n",
    )]);
    let root = ingested(&temp);
    let passes = ask_with(root, "witnesses", Some("Runner.cs#Runner.Run"), |o| {
        o.edges = vec!["passes".into()];
    });
    let unresolved = ask_with(root, "unresolved", Some("Runner.cs#Runner.Run"), |o| {
        o.edges = vec!["passes".into()];
    });
    let mut targets = stated_rows(&passes)
        .into_iter()
        .filter_map(|row| row["to"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    targets.sort();
    assert_eq!(
        targets,
        ["Runner.cs#Handler", "Runner.cs#item"],
        "foreach must keep method arguments assessed and scope its loop var to the loop body: passes={passes} unresolved={unresolved}"
    );
    let unresolved_reasons = stated_rows(&unresolved)
        .into_iter()
        .map(|row| {
            (
                row["targetName"].as_str().unwrap_or_default().to_owned(),
                row["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        unresolved_reasons,
        [("item".to_owned(), "binding-unrepresented".to_owned())],
        "foreach loop variable must bind locally inside the loop (never scope-not-assessed): {unresolved}"
    );
}
