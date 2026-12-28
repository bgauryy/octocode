use super::*;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("canonical");
    (dir, root)
}

fn write(root: &Path, name: &str, text: &str) -> String {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(&path, text).expect("write");
    path.to_string_lossy().into_owned()
}

const ANCHOR: &str =
    "export function errorMessage(error: unknown): string {\n  return String(error);\n}\n";

/// The filter applies only to a symbol the anchor exports itself.
#[test]
fn only_an_anchor_that_exports_the_symbol_filters() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "a.ts", ANCHOR);
    assert!(AnchorModule::of(&anchor, ANCHOR, "errorMessage").is_some());
    let default = "export default function errorMessage() {}\n";
    assert!(AnchorModule::of(&anchor, default, "errorMessage").is_some());
    let listed = "function errorMessage() {}\nexport { errorMessage };\n";
    assert!(AnchorModule::of(&anchor, listed, "errorMessage").is_some());
    // A script's global or a member: no import of the module names it.
    assert!(AnchorModule::of(&anchor, "function errorMessage() {}\n", "errorMessage").is_none());
    let member = "export class A { errorMessage() {} }\n";
    assert!(AnchorModule::of(&anchor, member, "errorMessage").is_none());
}

/// A CommonJS export filters like an ES one: its importers name the module
/// in a `require` or an `import`, so a file whose module references all
/// resolve elsewhere cannot use it, and one that loads the module can.
#[test]
fn a_commonjs_export_filters_like_an_es_export() {
    let (_dir, root) = fixture();
    let text = "function stage(a) {\n  return a;\n}\nmodule.exports = { stage };\n";
    let anchor = write(&root, "fx/a.cjs", text);
    let module = AnchorModule::of(&anchor, text, "stage").expect("a CommonJS export filters");
    let assigned = "exports.stage = function stage() {};\n";
    assert!(AnchorModule::of(&anchor, assigned, "stage").is_some());
    write(&root, "other/z.ts", "export const stage = 1;\n");
    let reached = |name: &str, text: &str| {
        let file = write(&root, name, text);
        module.reached_by(&file, text, &mut HashMap::new())
    };
    assert!(reached(
        "fx/b.cjs",
        "const { stage } = require('./a.cjs');\nstage(1);\n"
    ));
    assert!(reached(
        "fx/c.cjs",
        "const a = require('./a.cjs');\na.stage(1);\n"
    ));
    assert!(reached(
        "fx/d.mjs",
        "import a from './a.cjs';\na.stage(1);\n"
    ));
    // Another module's name, and no module at all.
    assert!(!reached(
        "other/y.ts",
        "import { stage } from './z';\nstage;\n"
    ));
    assert!(!reached("other/w.js", "const stage = 2;\nstage;\n"));
}

/// A file reaches the anchor through a relative import that resolves to
/// it (a compiled `.js` name, a directory index) or to a barrel that
/// relays it; one importing a same-named declaration from another module,
/// or naming no module, does not.
#[test]
fn relative_imports_reach_the_anchor_or_a_relay_only() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "cli/native.ts", ANCHOR);
    let module = AnchorModule::of(&anchor, ANCHOR, "errorMessage").expect("module");
    write(
        &root,
        "shared/util.ts",
        "export function errorMessage() { return ''; }\n",
    );
    write(&root, "cli/index.ts", "export * from './native.js';\n");
    write(
        &root,
        "relay.ts",
        "import { errorMessage } from './cli/native';\nexport { errorMessage };\n",
    );
    let reached = |name: &str, text: &str| {
        let file = write(&root, name, text);
        module.reached_by(&file, text, &mut HashMap::new())
    };
    assert!(reached(
        "b.ts",
        "import { errorMessage } from './cli/native.js';\n"
    ));
    assert!(reached(
        "c.ts",
        "import * as n from './cli/native';\nn.errorMessage(1);\n"
    ));
    assert!(reached("d.ts", "import { errorMessage } from './cli';\n"));
    assert!(reached("e.ts", "import { errorMessage } from './relay';\n"));
    // A module declaring its own name relays nothing, whatever types it imports.
    write(
        &root,
        "shared/typed.ts",
        "export function errorMessage() {}\nexport type Db = typeof import('node:sqlite');\n",
    );
    assert!(!reached(
        "e2.ts",
        "import { errorMessage } from './shared/typed';\n"
    ));
    assert!(reached(
        "f.cjs",
        "const { errorMessage } = require('./cli/native');\n"
    ));
    assert!(reached(
        "g.ts",
        "export { errorMessage } from './cli/native';\n"
    ));
    // Another module's declaration of the same name.
    assert!(!reached(
        "h.ts",
        "import { errorMessage } from './shared/util.js';\n"
    ));
    assert!(!reached(
        "i.cjs",
        "const { errorMessage } = require('./shared/util');\n"
    ));
    // Its own declaration, and no module at all.
    assert!(!reached(
        "j.ts",
        "function errorMessage() {}\nerrorMessage();\n"
    ));
    // A relative module that names no file binds nothing.
    assert!(!reached(
        "k.ts",
        "import { errorMessage } from './missing';\n"
    ));
    // A dynamic load binds what its statement destructures, on any line.
    assert!(reached(
        "l.ts",
        "async function f() {\n  const [other, { errorMessage }] = await Promise.all([\n    import('./shared/util'),\n    import('./cli'),\n  ]);\n  return errorMessage(other);\n}\n"
    ));
    assert!(reached(
        "m.ts",
        "import('./cli')\n  .then(({ errorMessage }) => errorMessage(1));\n"
    ));
    // Another statement's name is no binding of the load.
    assert!(!reached(
        "n.ts",
        "await import('./cli');\nconst errorMessage = 1;\n"
    ));
}

/// A bare or aliased specifier is the project's to resolve: it may reach
/// the anchor when it binds the name or a member of it; computed loads,
/// dynamic imports and unparsable files stay candidates.
#[test]
fn bare_and_undecidable_references_stay_candidates() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "a.ts", ANCHOR);
    let module = AnchorModule::of(&anchor, ANCHOR, "errorMessage").expect("module");
    let reached = |name: &str, text: &str| {
        let file = write(&root, name, text);
        module.reached_by(&file, text, &mut HashMap::new())
    };
    assert!(reached(
        "b.ts",
        "import { errorMessage } from '@scope/cli';\n"
    ));
    assert!(reached(
        "c.ts",
        "import * as cli from '@/cli';\ncli.errorMessage(1);\n"
    ));
    assert!(reached(
        "d.cjs",
        "const { errorMessage } = require('pkg');\n"
    ));
    assert!(!reached(
        "e.ts",
        "import fs from 'node:fs';\nconst errorMessage = fs.readFileSync('x', 'utf8');\n"
    ));
    assert!(reached(
        "f.js",
        "const m = require(name);\nm.errorMessage();\n"
    ));
    assert!(reached(
        "g.ts",
        "const m = await import('./a');\nm.errorMessage();\n"
    ));
    assert!(reached("h.ts", "import { errorMessage from './a';\n"));
    assert!(reached("g2.ts", "const m = await import(name);\n"));
    // A literal dynamic import is resolved like a static one.
    assert!(!reached(
        "g3.ts",
        "type Db = typeof import('node:sqlite');\nconst errorMessage = 1;\n"
    ));
    // A namespace or default binding reaches the name only qualified by it.
    assert!(!reached(
        "i.ts",
        "import path from 'node:path';\nconst x = error.errorMessage;\n"
    ));
    assert!(!reached(
        "j.ts",
        "import * as ns from 'pkg';\nconst x = xns.errorMessage;\n"
    ));
}

/// The split keeps every candidate without an anchor module, and sets
/// aside the files that cannot reach it otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_sets_aside_unreached_candidates() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "a.ts", ANCHOR);
    let importer = write(&root, "b.ts", "import { errorMessage } from './a';\n");
    let local = write(&root, "c.ts", "const errorMessage = 'x';\n");
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let cancel = &octocode_runtime_base::execution::cancel::NeverCancel;
    let candidates = vec![importer.clone(), local.clone()];
    let (kept, unreached) = split_reachable(candidates.clone(), None, &policy, None, cancel)
        .await
        .expect("split");
    assert_eq!((kept, unreached), (candidates.clone(), Vec::new()));
    let module = AnchorModule::of(&anchor, ANCHOR, "errorMessage").map(Arc::new);
    let (kept, unreached) = split_reachable(candidates, module, &policy, None, cancel)
        .await
        .expect("split");
    assert_eq!((kept, unreached), (vec![importer], vec![local]));
}

/// A project of one workspace: a `paths` alias and a workspace package that
/// reach the anchor's package, and an installed package outside the listing.
fn project_fixture(root: &Path) -> String {
    write(
        root,
        "tsconfig.json",
        r#"{"compilerOptions":{"baseUrl":".","paths":{"@lib/*":["packages/lib/src/*"]}}}"#,
    );
    write(
        root,
        "package.json",
        r#"{"name":"mono","private":true,"workspaces":["packages/*"]}"#,
    );
    write(
        root,
        "packages/lib/package.json",
        r#"{"name":"@acme/lib","main":"src/index.ts"}"#,
    );
    write(
        root,
        "packages/lib/src/index.ts",
        "export * from './errors';\n",
    );
    write(
        root,
        "packages/lib/src/other.ts",
        "export function errorMessage() { return ''; }\n",
    );
    write(root, ".gitignore", "node_modules/\n");
    write(
        root,
        "node_modules/left-pad/package.json",
        r#"{"name":"left-pad","main":"index.js"}"#,
    );
    write(
        root,
        "node_modules/left-pad/index.js",
        "exports.errorMessage = () => '';\n",
    );
    write(root, "packages/lib/src/errors.ts", ANCHOR)
}

/// The importers of the project fixture, and whether each may reach the
/// anchor: a specifier the project places in another module (a Node
/// builtin, an installed package, an alias of another file) does not; one
/// it places at the anchor or a relay (a `paths` alias, a workspace package
/// name, a `baseUrl` module) does, as does project code it cannot link.
const PROJECT_IMPORTERS: [(&str, &str, bool); 9] = [
    (
        "app/builtin.ts",
        "import { errorMessage } from 'node:child_process';\n",
        false,
    ),
    (
        "app/installed.ts",
        "import { errorMessage } from 'left-pad';\n",
        false,
    ),
    (
        "app/required.cjs",
        "const { errorMessage } = require('left-pad');\n",
        false,
    ),
    (
        "app/other.ts",
        "import { errorMessage } from '@lib/other';\n",
        false,
    ),
    (
        "app/alias.ts",
        "import { errorMessage } from '@lib/errors';\n",
        true,
    ),
    (
        "app/package.ts",
        "import { errorMessage } from '@acme/lib';\n",
        true,
    ),
    (
        "app/base.ts",
        "import { errorMessage } from 'packages/lib/src/errors';\n",
        true,
    ),
    (
        "app/renamed.ts",
        "import render from '@lib/errors';\nrender(1);\nconst errorMessage = 1;\n",
        true,
    ),
    (
        "app/unlinked.ts",
        "import { errorMessage } from '@lib/missing';\n",
        true,
    ),
];

/// With the scope's listed files a bare specifier is resolved as the
/// project resolves it: a candidate stays only when the module it names is
/// the anchor's, may relay it, or is project code no file was found for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bare_specifier_is_placed_by_the_project() {
    let (_dir, root) = fixture();
    let anchor = project_fixture(&root);
    let candidates = PROJECT_IMPORTERS
        .iter()
        .map(|(name, text, _)| write(&root, name, text))
        .collect::<Vec<_>>();
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let cancel = &octocode_runtime_base::execution::cancel::NeverCancel;
    // The listing is the request's own text scan of the scope.
    let scope = Scope::new(
        root.to_string_lossy().into_owned(),
        vec!["*.ts".to_owned(), "*.cjs".to_owned()],
    );
    let spelled = scope
        .text_files("errorMessage", &policy, cancel)
        .await
        .expect("scan")
        .expect("files");
    assert!(
        !spelled.iter().any(|file| file.contains("node_modules")),
        "{spelled:?}"
    );
    let listed = scope.listed_files("errorMessage").expect("listed");
    let module = AnchorModule::of(&anchor, ANCHOR, "errorMessage")
        .expect("module")
        .within(&root, &listed, &policy);
    for ((name, text, reaches), file) in PROJECT_IMPORTERS.iter().zip(&candidates) {
        assert_eq!(
            module.reached_by(file, text, &mut HashMap::new()),
            *reaches,
            "{name}"
        );
    }
    let expected = |reaches: bool| {
        let mut files = PROJECT_IMPORTERS
            .iter()
            .zip(&candidates)
            .filter(|((_, _, reached), _)| *reached == reaches)
            .map(|(_, file)| file.clone())
            .collect::<Vec<_>>();
        files.sort();
        files
    };
    let mut sorted = candidates.clone();
    sorted.sort();
    let (kept, unreached) = split_reachable(sorted, Some(Arc::new(module)), &policy, None, cancel)
        .await
        .expect("split");
    assert_eq!((kept, unreached), (expected(true), expected(false)));
}

/// A relay names the alias it exports the symbol under: re-exported from a
/// module that may be the anchor's, or exported from a binding that imports
/// it. Another module's same-named export, a default and a namespace name
/// none.
#[test]
fn a_relay_names_the_aliases_it_exports_the_symbol_under() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "a/lib.ts", ANCHOR);
    let module = AnchorModule::of(&anchor, ANCHOR, "errorMessage").expect("module");
    write(
        &root,
        "other.ts",
        "export function errorMessage() { return ''; }\n",
    );
    let aliases = |name: &str, text: &str| {
        let file = write(&root, name, text);
        module
            .renamed_by(&file, text, &mut HashMap::new())
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        aliases(
            "c/re.ts",
            "export { errorMessage as viaC } from '../a/lib';\n"
        ),
        ["viaC"]
    );
    assert_eq!(
        aliases(
            "c/local.ts",
            "import { errorMessage as inner } from '../a/lib';\nexport { inner as viaG, inner };\n"
        ),
        ["inner", "viaG"]
    );
    assert_eq!(
        aliases(
            "c/same.ts",
            "import { errorMessage } from '../a/lib';\nexport { errorMessage as viaS, errorMessage };\n"
        ),
        ["viaS"]
    );
    // The same name of another module, and names no importer must spell.
    assert!(
        aliases(
            "c/far.ts",
            "export { errorMessage as viaC } from '../other';\n"
        )
        .is_empty()
    );
    assert!(
        aliases(
            "c/shapes.ts",
            "export { errorMessage as default } from '../a/lib';\nexport * as ns from '../a/lib';\nexport * from '../a/lib';\n"
        )
        .is_empty()
    );
    // The alias is the name its importers reach the relay by.
    let relay = module.relay(&root.join("c/re.ts").to_string_lossy(), "viaC".to_owned());
    let user = "import { viaC } from '../c/re';\nviaC(1);\n";
    let file = write(&root, "d/user.ts", user);
    assert!(relay.reached_by(&file, user, &mut HashMap::new()));
    let stranger = "import { viaC } from '../other';\nviaC(1);\n";
    let file = write(&root, "d/stranger.ts", stranger);
    assert!(!relay.reached_by(&file, stranger, &mut HashMap::new()));
}

/// A test that imports the package's built entry (`../dist/runtime.js`)
/// binds what TypeScript resolves it to: the emitted `dist/runtime.d.ts`
/// ahead of the bundle beside it, through its re-exports into the
/// declaration output (`outDir` of a second config) that mirrors the
/// sources, so a namespace member it reads (`validation.asObject`) reaches
/// the anchor. An import of the entry that never reads the name as a member
/// binds nothing of it.
#[test]
fn a_namespace_read_through_the_built_entry_reaches_the_anchor() {
    let (_dir, root) = fixture();
    let anchor_text =
        "export function asObject(value: unknown): object {\n  return value as object;\n}\n";
    write(&root, "pkg/package.json", r#"{"name":"pkg"}"#);
    write(
        &root,
        "pkg/tsconfig.json",
        r#"{"compilerOptions":{"noEmit":true,"rootDirs":["dist","src/entries","src"]},"include":["src/**/*.ts","tests/**/*.ts"]}"#,
    );
    write(
        &root,
        "pkg/tsconfig.types.json",
        r#"{"extends":"./tsconfig.json","compilerOptions":{"noEmit":false,"declaration":true,"outDir":"dist/types","rootDir":".."},"include":["src/entries/*.ts"]}"#,
    );
    let anchor = write(&root, "pkg/src/runtime/validation.ts", anchor_text);
    write(
        &root,
        "pkg/src/runtime/other.ts",
        "export function asObject() { return {}; }\n",
    );
    let entry = "export * as validation from '../runtime/validation.js';\nexport * as other from '../runtime/other.js';\n";
    write(&root, "pkg/src/entries/runtime.ts", entry);
    write(&root, "pkg/dist/types/pkg/src/entries/runtime.d.ts", entry);
    write(
        &root,
        "pkg/dist/types/pkg/src/runtime/validation.d.ts",
        "export declare function asObject(value: unknown): object;\n",
    );
    write(
        &root,
        "pkg/dist/types/pkg/src/runtime/other.d.ts",
        "export declare function asObject(): object;\n",
    );
    write(
        &root,
        "pkg/dist/runtime.d.ts",
        "export * from './types/pkg/src/entries/runtime.js';\n",
    );
    // The bundle names no source module: only its types bind the import.
    write(
        &root,
        "pkg/dist/runtime.js",
        "import { validation_exports } from './chunk-A.js';\nexport { validation_exports as validation };\n",
    );
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let listed = [
        "pkg/src/runtime/validation.ts",
        "pkg/src/runtime/other.ts",
        "pkg/src/entries/runtime.ts",
        "pkg/dist/runtime.d.ts",
    ]
    .map(|name| root.join(name));
    let module = AnchorModule::of(&anchor, anchor_text, "asObject")
        .expect("module")
        .within(&root, &listed, &policy);
    let reached = |name: &str, text: &str| {
        let file = write(&root, name, text);
        module.reached_by(&file, text, &mut HashMap::new())
    };
    assert!(reached(
        "pkg/tests/boundary.test.ts",
        "import { validation } from '../dist/runtime.js';\nvalidation.asObject(1);\n"
    ));
    assert!(!reached(
        "pkg/tests/other.test.ts",
        "import { other } from '../dist/runtime.js';\nconst asObject = 1;\nother.run(asObject);\n"
    ));
    // A support module exporting the loaded entry relays it: a test reading
    // the name off an object it destructures or walks reaches the anchor.
    write(
        &root,
        "pkg/tests/support.ts",
        "export const bundle = 'dist/runtime.js';\nexport const runtime = await import('../dist/runtime.js');\n",
    );
    assert!(reached(
        "pkg/tests/destructured.test.ts",
        "import { runtime } from './support.ts';\nconst { validation } = runtime;\nvalidation.asObject(1);\n"
    ));
    assert!(reached(
        "pkg/tests/walked.test.ts",
        "import { runtime } from './support.ts';\nruntime.validation.asObject(1);\n"
    ));
    // A module re-exporting an imported namespace relays it the same way.
    write(
        &root,
        "pkg/tests/namespace.ts",
        "import * as entry from '../src/entries/runtime.js';\nexport { entry };\n",
    );
    assert!(reached(
        "pkg/tests/namespace.test.ts",
        "import { entry } from './namespace.ts';\nentry.validation.asObject(1);\n"
    ));
    // A module that loads the entry but exports none of it relays nothing.
    write(
        &root,
        "pkg/tests/private.ts",
        "const loaded = await import('../dist/runtime.js');\nexport const ready = Boolean(loaded);\n",
    );
    assert!(!reached(
        "pkg/tests/private.test.ts",
        "import { ready } from './private.ts';\nconst item = { asObject: ready };\nitem.asObject;\n"
    ));
}

/// A member read is judged with the request's one compiled pattern, for as
/// many files and bindings as the request visits.
#[test]
fn one_compiled_member_pattern_judges_every_file_and_binding() {
    let reads = member_reads("errorMessage");
    let reads = reads.as_ref();
    assert!(reads_member_of("api.errorMessage(e)", "api", reads));
    assert!(!reads_member_of("other.errorMessage(e)", "api", reads));
    assert!(reads_member_of(
        "const { ns } = api;\nns.errorMessage(e)",
        "api",
        reads
    ));
    assert!(reads_member_of("load().errorMessage", "api", reads));
    assert!(!reads_member_of("api.errorMessages(e)", "api", reads));
}

#[tokio::test]
async fn split_reachable_filters_beyond_two_thousand_candidates_deterministically() {
    let (_dir, root) = fixture();
    let anchor = write(&root, "anchor.ts", ANCHOR);
    let _other = write(&root, "other.ts", ANCHOR);
    let module = Arc::new(AnchorModule::of(&anchor, ANCHOR, "errorMessage").expect("anchor"));
    let mut candidates = Vec::with_capacity(2_200);
    for index in 0..2_200 {
        let name = format!("candidates/c{index:04}.ts");
        let body = if index == 2_150 {
            "import { errorMessage } from '../anchor.ts';\nerrorMessage(1);\n"
        } else {
            "import { errorMessage } from '../other.ts';\nerrorMessage(1);\n"
        };
        candidates.push(write(&root, &name, body));
    }
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let cancel = octocode_runtime_base::execution::cancel::NeverCancel;
    let (kept, unreached) = split_reachable(candidates, Some(module), &policy, None, &cancel)
        .await
        .expect("split");
    assert_eq!(kept.len(), 1);
    assert!(kept[0].ends_with("c2150.ts"), "{kept:?}");
    assert_eq!(unreached.len(), 2_199);
}
