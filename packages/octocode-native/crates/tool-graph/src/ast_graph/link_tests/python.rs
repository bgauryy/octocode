//! Python name resolution as pyright and scip-python model it: a module's
//! names are its own definitions and the names its imports bind (an
//! `__init__.py` re-exports what it imports); `self`/`cls`/`super()` bind
//! through the enclosing class and its bases; a bare name never reaches
//! another module without an import.
use super::*;

const UTIL: (&str, &str) = (
    "pkg/util.py",
    "def helper():\n    return 1\n\ndef _hidden():\n    return 2\n",
);

#[test]
fn python_targets_link_imported_receiver_and_index_unless_shadowed() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/util.py",
            "def factory(): return {}\ndef key(): return 'abc'\n",
        ),
        (
            "pkg/core.py",
            "from .util import factory, key as k
def read(x): return factory()[k()]
def write(x): factory()[k()] = x
def update(x): factory()[k()] += x
def store(x): x[k()] = factory()
def prop(x): factory().attr = k()
def delete(x): del factory()[k()]
def shadow(x, k): x[k()] = 0
",
        ),
    ]);
    let root = ingested(&temp);
    for caller in ["read", "write", "update", "store", "prop", "delete"] {
        assert_eq!(
            call_edges(root, &format!("pkg/core.py#{caller}")),
            [
                edge("pkg/util.py#factory", "import", "high"),
                edge("pkg/util.py#key", "import", "high"),
            ],
            "{caller}"
        );
    }
    assert!(call_edges(root, "pkg/core.py#shadow").is_empty());
}

#[test]
fn python_relative_absolute_and_aliased_imports_bind_module_names() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        UTIL,
        (
            "pkg/core.py",
            "from . import util\nfrom .util import helper as h\nimport pkg.util as u\nimport pkg.util\n\ndef named():\n    return h()\n\ndef relative_module():\n    return util.helper()\n\ndef aliased_module():\n    return u.helper()\n\ndef dotted_module():\n    return pkg.util.helper()\n",
        ),
    ]);
    let root = ingested(&temp);
    let helper = "pkg/util.py#helper";
    assert_eq!(
        call_edges(root, "pkg/core.py#named"),
        [edge(helper, "import", "high")]
    );
    for caller in ["relative_module", "aliased_module", "dotted_module"] {
        assert_eq!(
            call_edges(root, &format!("pkg/core.py#{caller}")),
            [edge(helper, "namespace", "high")],
            "{caller}"
        );
    }
}

/// `from pkg import Engine` reaches the class `pkg/__init__.py` imports,
/// under its alias too; `import pkg; pkg.Engine()` reads the same binding.
#[test]
fn python_package_init_reexports_resolve_to_the_defining_module() {
    let temp = fixture(&[
        (
            "pkg/__init__.py",
            "from .core import Engine\nfrom .util import helper as public_helper\n__all__ = ['Engine', 'public_helper']\n",
        ),
        UTIL,
        ("pkg/core.py", "class Engine:\n    pass\n"),
        (
            "app.py",
            "import pkg\nfrom pkg import Engine, public_helper\n\ndef named():\n    Engine()\n    public_helper()\n\ndef through_package():\n    return pkg.Engine()\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        call_edges(root, "app.py#named"),
        [
            edge("pkg/core.py#Engine", "import", "high"),
            edge("pkg/util.py#helper", "import", "high"),
        ]
    );
    assert_eq!(
        call_edges(root, "app.py#through_package"),
        [edge("pkg/core.py#Engine", "namespace", "high")]
    );
}

/// `from m import *` binds `m`'s public names; an underscore name stays
/// private to `m` unless imported by name.
#[test]
fn python_star_imports_bind_public_names_only() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        UTIL,
        (
            "pkg/star.py",
            "from pkg.util import *\n\ndef run():\n    helper()\n    _hidden()\n",
        ),
        (
            "pkg/named.py",
            "from pkg.util import _hidden\n\ndef run():\n    _hidden()\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        call_edges(root, "pkg/star.py#run"),
        [edge("pkg/util.py#helper", "import-glob", "high")]
    );
    assert_eq!(
        call_edges(root, "pkg/named.py#run"),
        [edge("pkg/util.py#_hidden", "import", "high")]
    );
}

/// A bare name is a local, a module global, an imported name or a builtin:
/// a same-named function in a sibling module (or anywhere else) is a
/// different binding, at every confidence.
#[test]
fn python_bare_names_never_bind_another_module_without_an_import() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        ("pkg/sibling.py", "def sibling_only():\n    return 1\n"),
        ("far/unique.py", "def unique_somewhere():\n    return 2\n"),
        (
            "pkg/caller.py",
            "def run():\n    sibling_only()\n    unique_somewhere()\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(call_edges(root, "pkg/caller.py#run"), []);
    let unresolved = ask_with(root, "unresolved", Some("pkg/caller.py"), |o| {
        o.edges = vec!["calls".into()];
    });
    assert_eq!(unresolved["pagination"]["total"], 2, "{unresolved}");
}

#[test]
fn python_self_cls_and_super_bind_through_the_class_and_its_bases() {
    let temp = fixture(&[(
        "shapes.py",
        "class Base:\n    def run(self):\n        return self.step()\n    def step(self):\n        return 1\n    @classmethod\n    def make(cls):\n        return cls.build()\n    @classmethod\n    def build(cls):\n        return 2\n\nclass Child(Base):\n    def step(self):\n        return super().step()\n    def again(self):\n        return self.step() + self.run()\n",
    )]);
    let root = ingested(&temp);
    assert_eq!(
        call_edges(root, "shapes.py#Base.run"),
        [edge("shapes.py#Base.step", "local", "high")]
    );
    assert_eq!(
        call_edges(root, "shapes.py#Base.make"),
        [edge("shapes.py#Base.build", "local", "high")]
    );
    assert_eq!(
        call_edges(root, "shapes.py#Child.step"),
        [edge("shapes.py#Base.step", "inherited", "high")]
    );
    assert_eq!(
        call_edges(root, "shapes.py#Child.again"),
        [
            edge("shapes.py#Base.run", "inherited", "high"),
            edge("shapes.py#Child.step", "local", "high"),
        ]
    );
}

/// `Engine()` instantiates the class; a constructed or annotated value
/// calls the class's methods, chained or through a local.
#[test]
fn python_instantiation_nested_functions_and_typed_receivers() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/engine.py",
            "class Engine:\n    def __init__(self, name):\n        self.name = name\n    def go(self):\n        def inner():\n            return 3\n        return inner()\n",
        ),
        (
            "pkg/app.py",
            "from pkg.engine import Engine\n\ndef build():\n    return Engine('a')\n\ndef local_receiver():\n    e = Engine('b')\n    return e.go()\n\ndef annotated(e: Engine):\n    return e.go()\n\ndef chained():\n    return Engine('c').go()\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        call_edges(root, "pkg/engine.py#Engine.go"),
        [edge("pkg/engine.py#Engine.go.inner", "local", "high")]
    );
    assert_eq!(
        call_edges(root, "pkg/app.py#build"),
        [edge("pkg/engine.py#Engine", "import", "high")]
    );
    assert_eq!(
        call_edges(root, "pkg/app.py#local_receiver"),
        [
            edge("pkg/engine.py#Engine", "import", "high"),
            edge("pkg/engine.py#Engine.go", "receiver-type", "high"),
        ]
    );
    assert_eq!(
        call_edges(root, "pkg/app.py#annotated"),
        [edge("pkg/engine.py#Engine.go", "receiver-type", "high")]
    );
    assert_eq!(
        call_edges(root, "pkg/app.py#chained"),
        [
            edge("pkg/engine.py#Engine", "import", "high"),
            edge("pkg/engine.py#Engine.go", "receiver-type", "high"),
        ]
    );
}

/// `@deco` applies `deco` to the function it decorates when the enclosing
/// scope (here the module) runs; `@deco(arg)` calls `deco` first.
#[test]
fn python_decorators_are_applied_calls() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/deco.py",
            "def traced(f):\n    return f\n\ndef route(path):\n    return traced\n",
        ),
        (
            "pkg/views.py",
            "from pkg.deco import traced, route\n\n@traced\ndef plain():\n    return 1\n\n@route('/x')\ndef with_args():\n    return 2\n",
        ),
    ]);
    let root = ingested(&temp);
    let deps = ask_with(root, "callers", Some("pkg/deco.py#traced"), |o| {
        o.confidence = Some("high".into());
    });
    assert_eq!(result_ids(&deps), ["pkg/views.py"], "{deps}");
    let deps = ask_with(root, "callers", Some("pkg/deco.py#route"), |o| {
        o.confidence = Some("high".into());
    });
    assert_eq!(result_ids(&deps), ["pkg/views.py"], "{deps}");
}

/// Imports under `if TYPE_CHECKING:` never run: they close no runtime
/// import cycle.
#[test]
fn python_type_checking_imports_are_not_runtime_cycles() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/a.py",
            "from pkg.b import B\n\nclass A:\n    def b(self) -> B:\n        return B()\n",
        ),
        (
            "pkg/b.py",
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from pkg.a import A\n\nclass B:\n    def a(self, x: 'A'):\n        return x\n",
        ),
    ]);
    let root = ingested(&temp);
    let cycles = ask(root, "cycles", None);
    let rows = cycles["rows"].as_array().cloned().unwrap_or_default();
    assert!(rows.iter().all(|row| row["runtime"] == false), "{cycles}");
}

/// `a.py` imports `b.py` at load; `b.py` imports `a.py` under `guard`. The
/// cycle's `runtime` is what that guard means.
fn guarded_cycle_runtime(guard: &str) -> Value {
    let b = format!("{guard}\n\nclass B:\n    pass\n");
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        ("pkg/a.py", "from pkg.b import B\n\nclass A:\n    pass\n"),
        ("pkg/b.py", &b),
    ]);
    let root = ingested(&temp);
    let cycles = ask(root, "cycles", None);
    let rows = cycles["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "{guard}: {cycles}");
    rows[0]["runtime"].clone()
}

/// However a file spells it, a branch `typing.TYPE_CHECKING` guards never
/// runs: the module's own alias, the constant's, a module-level name bound to
/// it, or a condition that is false whenever the constant is.
#[test]
fn every_spelling_of_type_checking_guards_a_type_import() {
    const IMPORT: &str = "    from pkg.a import A";
    for guard in [
        format!("import typing as t\nif t.TYPE_CHECKING:\n{IMPORT}"),
        format!("import typing\nif typing.TYPE_CHECKING:\n{IMPORT}"),
        format!("import typing_extensions as te\nif te.TYPE_CHECKING:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING as TC\nif TC:\n{IMPORT}"),
        format!("from typing_extensions import TYPE_CHECKING as TE\nif TE:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nFLAG = TYPE_CHECKING\nif FLAG:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif TYPE_CHECKING or False:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif (TYPE_CHECKING):\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif TYPE_CHECKING and other:\n{IMPORT}"),
        format!(
            "from typing import TYPE_CHECKING\nif not TYPE_CHECKING:\n    pass\nelse:\n{IMPORT}"
        ),
        format!(
            "from typing import TYPE_CHECKING\nif other:\n    pass\nelif TYPE_CHECKING:\n{IMPORT}"
        ),
    ] {
        assert_eq!(guarded_cycle_runtime(&guard), false, "{guard}");
    }
}

/// A condition that only looks alike does run: the same attribute on another
/// module, a plain `False` variable the program may rebind, the negated
/// branch, or an `or` whose other side can hold.
#[test]
fn a_lookalike_guard_stays_a_runtime_import() {
    const IMPORT: &str = "    from pkg.a import A";
    for guard in [
        format!("import config as t\nif t.TYPE_CHECKING:\n{IMPORT}"),
        format!("DEBUG = False\nif DEBUG:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif not TYPE_CHECKING:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif TYPE_CHECKING or other:\n{IMPORT}"),
        format!("from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    pass\nelse:\n{IMPORT}"),
    ] {
        assert_eq!(guarded_cycle_runtime(&guard), true, "{guard}");
    }
}

/// `from m import *` honors `__all__` (including listed `_name`s, while
/// excluding unlisted public definitions), whereas explicit `from m import helper`
/// continues to resolve any module attribute.
#[test]
fn python_star_import_honors_dunder_all_including_underscore_names() {
    let temp = fixture(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/mod_all.py",
            "__all__ = ['public_fn', '_exported_priv']\n\ndef public_fn():\n    return 1\n\ndef _exported_priv():\n    return 2\n\ndef unlisted_helper():\n    return 3\n",
        ),
        (
            "pkg/star_user.py",
            "from pkg.mod_all import *\n\ndef run():\n    public_fn()\n    _exported_priv()\n    unlisted_helper()\n",
        ),
        (
            "pkg/explicit_user.py",
            "from pkg.mod_all import unlisted_helper\n\ndef run():\n    unlisted_helper()\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        call_edges(root, "pkg/star_user.py#run"),
        [
            edge("pkg/mod_all.py#_exported_priv", "import-glob", "high"),
            edge("pkg/mod_all.py#public_fn", "import-glob", "high"),
        ]
    );
    assert_eq!(
        call_edges(root, "pkg/explicit_user.py#run"),
        [edge("pkg/mod_all.py#unlisted_helper", "import", "high")]
    );
}
