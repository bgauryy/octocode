//! A type named by a string literal to a reflective loader.

use super::*;

/// The callee of every `reflects` call, in source order.
fn reflected(source: &str, path: &str) -> Vec<String> {
    facts_json(source, path)["calls"]
        .as_array()
        .expect("calls")
        .iter()
        .filter(|call| call["kind"] == "reflects")
        .map(|call| call["callee"].as_str().expect("callee").to_owned())
        .collect()
}

#[test]
fn java_class_for_name_with_a_literal_names_the_type() {
    let source = "class A { void m(String n) throws Exception {\n  Class.forName(\"com.acme.B\");\n  Class.forName(n);\n  Class.forName(\"x.\" + n);\n} }\n";
    assert_eq!(reflected(source, "A.java"), ["com.acme.B"]);
}

#[cfg(feature = "tree-sitter-c-sharp")]
#[test]
fn csharp_type_get_type_and_activator_with_literals_name_the_type() {
    let source = "class A { void M(string n) {\n  Type.GetType(\"Acme.B\");\n  Activator.CreateInstance(\"asm\", \"Acme.C\");\n  Type.GetType(n);\n  Activator.CreateInstance(n, n);\n  Activator.CreateInstance(typeof(A));\n} }\n";
    assert_eq!(reflected(source, "A.cs"), ["Acme.B", "Acme.C"]);
}

#[test]
fn ordinary_calls_never_reflect() {
    let source = "class A { void m() { Other.forName(\"x.Y\"); } }\n";
    assert!(reflected(source, "A.java").is_empty());
}
