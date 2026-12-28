//! Structural arity read from C# and C++ declarations and calls.
use crate::signatures::extract_graph_facts;
use serde_json::{Value, json};

fn facts(src: &str, path: &str) -> Value {
    let document = extract_graph_facts(src, path).expect("graph facts expected");
    serde_json::to_value(&document).expect("valid graph json")
}

fn arity(parsed: &Value, name: &str) -> Value {
    parsed["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == name)
        .unwrap_or_else(|| panic!("declaration {name}"))["arity"]
        .clone()
}

#[test]
fn csharp_declarations_state_defaults_params_and_the_extension_receiver() {
    let parsed = facts(
        r#"static class Ops {
  static int Opt(int a, int b = 2, int c = 3) => a;
  static int Rest(int a, params string[] rest) => a;
  static int Ext(this string s, int n) => n;
  static int Plain(ref int a, out int b) { b = 0; return a; }
  static int Use(string s) { return Ext(s, 1) + s.Ext(2, "a,b"); }
}"#,
        "Ops.cs",
    );
    assert_eq!(
        arity(&parsed, "Opt"),
        json!({"required": 1, "optional": 2, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "Rest"),
        json!({"required": 1, "variadic": true})
    );
    assert_eq!(
        arity(&parsed, "Ext"),
        json!({"required": 2, "variadic": false, "receiver": true})
    );
    assert_eq!(
        arity(&parsed, "Plain"),
        json!({"required": 2, "variadic": false})
    );
    let counts: Vec<_> = parsed["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["callee"].as_str().is_some_and(|n| n.ends_with("Ext")))
        .map(|c| c["argumentCount"].clone())
        .collect();
    assert_eq!(counts, [json!(2), json!(2)]);
}

#[test]
fn extension_receiver_accepts_the_call_with_and_without_the_receiver_argument() {
    let ext = octocode_engine::graph::GraphArity {
        required: 2,
        receiver: true,
        ..Default::default()
    };
    assert!(ext.accepts(1) && ext.accepts(2));
    assert!(!ext.accepts(0) && !ext.accepts(3));
    let defaults = octocode_engine::graph::GraphArity {
        required: 1,
        optional: 2,
        ..Default::default()
    };
    assert!((1..=3).all(|n| defaults.accepts(n)));
    assert!(!defaults.accepts(0) && !defaults.accepts(4));
}

#[test]
fn cpp_declarations_state_defaults_ellipsis_and_void() {
    let parsed = facts(
        r#"int opt(int a, int b = 1);
int var(int fmt, ...);
int none(void);
struct S { int m(int x) const; int* p(int, int = 2); };
void (*fp)(int);
int use() { return opt(1, 2) + none() + var(1, 2, 3); }"#,
        "ops.cpp",
    );
    assert_eq!(
        arity(&parsed, "opt"),
        json!({"required": 1, "optional": 1, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "var"),
        json!({"required": 1, "variadic": true})
    );
    assert_eq!(
        arity(&parsed, "none"),
        json!({"required": 0, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "m"),
        json!({"required": 1, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "p"),
        json!({"required": 1, "optional": 1, "variadic": false})
    );
    let counts: Vec<_> = parsed["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["argumentCount"].clone())
        .collect();
    assert_eq!(counts, [json!(2), json!(0), json!(3)]);
}

#[test]
fn python_declarations_state_defaults_splats_and_the_method_receiver() {
    let parsed = facts(
        r#"def opt(a, b=1, c: int = 2): pass
def rest(a, *r, k, **kw): pass
def kwonly(a, *, k): pass
def posonly(a, /, b): pass
class K:
    def m(self, a): pass
    @staticmethod
    def s(self, a): pass
def use():
    opt(1, b=2)
    rest(1, 2, z=3)
    rest(*xs)
    rest(**kw)
"#,
        "ops.py",
    );
    assert_eq!(
        arity(&parsed, "opt"),
        json!({"required": 1, "optional": 2, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "rest"),
        json!({"required": 1, "variadic": true})
    );
    assert_eq!(
        arity(&parsed, "kwonly"),
        json!({"required": 1, "variadic": true})
    );
    assert_eq!(
        arity(&parsed, "posonly"),
        json!({"required": 2, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "m"),
        json!({"required": 2, "variadic": false, "receiver": true})
    );
    assert_eq!(
        arity(&parsed, "s"),
        json!({"required": 2, "variadic": false})
    );
    let counts: Vec<_> = parsed["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["callee"] != "staticmethod")
        .map(|c| c["argumentCount"].clone())
        .collect();
    assert_eq!(counts, [json!(2), json!(3), Value::Null, Value::Null]);
}

#[test]
fn scala_declarations_state_defaults_varargs_and_skip_curried_lists() {
    let parsed = facts(
        r#"object O {
  def opt(a: Int, b: Int = 2): Int = a
  def rest(a: Int, r: Int*): Int = a
  def curried(a: Int)(b: Int): Int = a
  def nullary: Int = 1
  def abs(a: Int): Int
  def use = opt(1) + rest(1, 2, 3) + curried(1)(2) + rest(xs: _*)
}"#,
        "O.scala",
    );
    assert_eq!(
        arity(&parsed, "opt"),
        json!({"required": 1, "optional": 1, "variadic": false})
    );
    assert_eq!(
        arity(&parsed, "rest"),
        json!({"required": 1, "variadic": true})
    );
    assert_eq!(
        arity(&parsed, "abs"),
        json!({"required": 1, "variadic": false})
    );
    for name in ["curried", "nullary"] {
        let declaration = parsed["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap();
        assert!(declaration.get("arity").is_none(), "{name}");
    }
    let counts: Vec<_> = parsed["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["argumentCount"].clone())
        .collect();
    // `curried(1)(2)` has no count, nor has `rest(xs: _*)`.
    assert_eq!(counts, [json!(1), json!(3), Value::Null, Value::Null]);
}
