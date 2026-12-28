//! Overloads in TypeScript, Python and Scala: a call binds the one
//! declaration whose parameter list fits its arguments; signature-only
//! overloads stand for their implementation.
use super::*;

fn ids(root: &Path, caller: &str) -> Vec<String> {
    callees(root, caller)
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn typescript_overload_signatures_collapse_to_the_implementation() {
    let temp = fixture(&[
        (
            "lib.ts",
            "export function over(a: number): number;\nexport function over(a: string, b: number): number;\nexport function over(a: any, b?: any): number { return 1; }\nexport function opt(a: number, b?: string, c = 1) {}\nexport function rest(a: number, ...r: number[]) {}\nexport class K {\n  m(x: number): void;\n  m(x: string, y: number): void;\n  m(x: any, y?: any) {}\n}\n",
        ),
        (
            "main.ts",
            "import { over, opt, rest, K } from './lib';\nexport function use1() { over(1); }\nexport function use2() { over('a', 2); }\nexport function use3() { opt(1, 'a'); opt(1); opt(1, 'a', 2); }\nexport function use4() { opt(); opt(1, 'a', 2, 3); }\nexport function use5() { rest(1, 2, 3); rest(...xs); }\nexport function use6(k: K) { k.m(1); }\n",
        ),
    ]);
    let root = ingested(&temp);
    // Signatures stand for the implementation: one target, never `over@1`/`over@2`.
    assert_eq!(ids(root, "main.ts#use1"), ["lib.ts#over@3"]);
    assert_eq!(ids(root, "main.ts#use2"), ["lib.ts#over@3"]);
    assert_eq!(ids(root, "main.ts#use3"), ["lib.ts#opt"]);
    assert!(ids(root, "main.ts#use4").is_empty());
    assert_eq!(ids(root, "main.ts#use5"), ["lib.ts#rest"]);
    assert_eq!(ids(root, "main.ts#use6"), ["lib.ts#K.m@3"]);
}

#[test]
fn python_defaults_and_overload_stubs_select_by_arity() {
    let temp = fixture(&[
        (
            "a.py",
            "from typing import overload\n@overload\ndef over(a): ...\n@overload\ndef over(a, b): ...\ndef over(a, b=None): return 1\ndef dflt(a, b=1): pass\ndef var(a, *r, **k): pass\nclass K:\n    def m(self, a): pass\n",
        ),
        (
            "b.py",
            "from a import over, dflt, var, K\ndef use1(): over(1)\ndef use2(): over(1, 2)\ndef use3(): dflt(1, 2); dflt(1); var(1, 2, 3, z=4)\ndef use4(k: K): k.m(1)\ndef use5(): over(1, 2, 3)\ndef use6(): dflt()\n",
        ),
    ]);
    let root = ingested(&temp);
    // Stubs stand for the implementation: one target, never `over@1`/`over@2`.
    assert_eq!(ids(root, "b.py#use1"), ["a.py#over@3"]);
    assert_eq!(ids(root, "b.py#use2"), ["a.py#over@3"]);
    assert_eq!(ids(root, "b.py#use3"), ["a.py#dflt", "a.py#var"]);
    assert_eq!(ids(root, "b.py#use4"), ["a.py#K.m"]);
    assert!(ids(root, "b.py#use5").is_empty());
    assert!(ids(root, "b.py#use6").is_empty());
}

#[test]
fn scala_overloads_select_by_parameter_count() {
    let temp = fixture(&[(
        "Child.scala",
        "class Child {\n  def greet(a: Int): Int = a\n  def greet(a: Int, b: Int): Int = a\n  def dflt(a: Int, b: Int = 2): Int = a\n  def many(a: Int, r: Int*): Int = a\n  def go = greet(1)\n  def go2 = greet(1, 2)\n  def go3 = dflt(1)\n  def go4 = many(1, 2, 3)\n  def go5 = greet(1, 2, 3)\n}\n",
    )]);
    let root = ingested(&temp);
    let go = |name: &str| ids(root, &format!("Child.scala#Child.{name}"));
    assert_eq!(go("go"), ["Child.scala#Child.greet@1"]);
    assert_eq!(go("go2"), ["Child.scala#Child.greet@2"]);
    assert_eq!(go("go3"), ["Child.scala#Child.dflt"]);
    assert_eq!(go("go4"), ["Child.scala#Child.many"]);
    assert!(go("go5").is_empty());
}
