//! The modifiers a declaration's header writes, in every language that has
//! them: an outline says what a call of the name needs (`async`, `static`)
//! without a read.

use octocode_engine::graph::GraphModifier::{
    self, Abstract, Async, Generator, Getter, Setter, Static,
};

/// Each declaration of `source` with its modifiers, in both documents that
/// list declarations.
fn modifiers(source: &str, path: &str) -> Vec<(String, Vec<GraphModifier>)> {
    let listed = |document: &octocode_engine::graph::GraphFactsDocument| {
        document
            .declarations
            .iter()
            .filter(|declaration| !declaration.modifiers.is_empty())
            .map(|declaration| (declaration.name.clone(), declaration.modifiers.clone()))
            .collect::<Vec<_>>()
    };
    let facts = crate::signatures::extract_graph_facts(source, path).expect("graph facts");
    let outline =
        crate::signatures::extract_declarations_document(source, path).expect("outline");
    assert_eq!(listed(&facts), listed(&outline), "{path}");
    listed(&outline)
}

fn check(path: &str, source: &str, expected: &[(&str, &[GraphModifier])]) {
    let expected = expected
        .iter()
        .map(|(name, modifiers)| ((*name).to_owned(), modifiers.to_vec()))
        .collect::<Vec<_>>();
    assert_eq!(modifiers(source, path), expected, "{path}:\n{source}");
}

const CLASS: &str = "abstract class Dog extends Animal {\n  static count = 0;\n  static async load(id) { return 1; }\n  async bark() { return 1; }\n  *gen() { yield 1; }\n  get age() { return 1; }\n  set age(v) {}\n  plain() {}\n  run = async () => { await 1; };\n}\nasync function all() {}\nfunction* ids() {}\nconst go = async () => 1;\nconst old = function () {};\n";

const CLASS_MODIFIERS: &[(&str, &[GraphModifier])] = &[
    ("Dog", &[Abstract]),
    ("count", &[Static]),
    ("load", &[Static, Async]),
    ("bark", &[Async]),
    ("gen", &[Generator]),
    ("age", &[Getter]),
    ("age", &[Setter]),
    ("run", &[Async]),
    ("all", &[Async]),
    ("ids", &[Generator]),
    ("go", &[Async]),
];

#[test]
fn javascript_and_typescript_state_their_modifiers() {
    check("dog.ts", CLASS, CLASS_MODIFIERS);
    check(
        "dog.js",
        &CLASS.replace("abstract ", ""),
        &CLASS_MODIFIERS[1..],
    );
    // A nested declaration and an object's method state theirs too.
    check(
        "nested.ts",
        "function outer() {\n  async function inner() {}\n  const arrow = async () => {};\n}\nconst api = { async get() {}, plain() {} };\n",
        &[
            ("inner", &[Async]),
            ("arrow", &[Async]),
            ("get", &[Async]),
        ],
    );
    check(
        "members.ts",
        "abstract class A {\n  abstract run(): void;\n  static accessor x = 1;\n  abstract name: string;\n}\ninterface I { get size(): number }\n",
        &[
            ("A", &[Abstract]),
            ("run", &[Abstract]),
            ("x", &[Static]),
            ("name", &[Abstract]),
            ("size", &[Getter]),
        ],
    );
}

#[test]
fn other_languages_state_their_modifiers() {
    check(
        "a.py",
        "class Dog(Animal):\n    @classmethod\n    async def load(cls):\n        return 1\n    def bark(self):\n        pass\nasync def main():\n    pass\n",
        &[("load", &[Async]), ("main", &[Async])],
    );
    check(
        "a.rs",
        "impl Dog {\n    async fn bark(&self) {}\n    const fn size() -> u8 { 1 }\n}\npub async fn main() {}\npub(crate) async unsafe fn raw() {}\nfn plain() {}\n",
        &[("bark", &[Async]), ("main", &[Async]), ("raw", &[Async])],
    );
    check(
        "A.java",
        "public abstract class A extends B {\n  public static void main(String[] args) {}\n  static int x = 1;\n  protected abstract int y();\n  int z;\n}\n",
        &[
            ("A", &[Abstract]),
            ("main", &[Static]),
            ("x", &[Static]),
            ("y", &[Abstract]),
        ],
    );
    check(
        "a.cpp",
        "class A {\n  static int made;\n  static A make() { return A(); }\n  static void proto();\n  int plain() { return 1; }\n};\nstatic int hidden() { return 1; }\n",
        &[
            ("made", &[Static]),
            ("make", &[Static]),
            ("proto", &[Static]),
            ("hidden", &[Static]),
        ],
    );
    #[cfg(feature = "tree-sitter-c-sharp")]
    check(
        "A.cs",
        "public abstract class A : B, IC {\n  public static int X = 1;\n  public static async Task Load() {}\n  protected abstract void Y();\n  int Z() => 1;\n}\npublic static class Ext {}\n",
        &[
            ("A", &[Abstract]),
            ("X", &[Static]),
            ("Load", &[Static, Async]),
            ("Y", &[Abstract]),
            ("Ext", &[Static]),
        ],
    );
    #[cfg(feature = "tree-sitter-scala")]
    check(
        "A.scala",
        "abstract class A extends B with C {\n  def run(): Int = 1\n}\n",
        &[("A", &[Abstract])],
    );
}

/// A word of the body is no modifier of the declaration around it.
#[test]
fn a_body_states_no_modifier_of_its_declaration() {
    check(
        "body.ts",
        "function outer() { return async () => 1; }\nclass A { run() { static_(); } }\nconst a = wrap(async () => 1);\n",
        &[],
    );
    check(
        "body.py",
        "def outer():\n    async with x:\n        pass\n",
        &[],
    );
    check(
        "Body.java",
        "class A { static { init(); } void run() { abstract_(); } }\n",
        &[],
    );
}
