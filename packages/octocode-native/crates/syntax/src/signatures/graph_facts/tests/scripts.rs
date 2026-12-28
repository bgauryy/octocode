use super::*;

#[test]
fn script_grammars_capture_literal_file_loads_but_skip_computed_paths() {
    for (path, source, literal) in [
        (
            "load.sh",
            "source './dep.sh'\n. \"$dir/dep.sh\"\n",
            "./dep.sh",
        ),
        ("load.bash", ". ./dep.bash\nsource $(pick)\n", "./dep.bash"),
        ("load.ps1", ". './dep.ps1'\n. $file\n", "./dep.ps1"),
        (
            "load.psm1",
            ". ./lib.ps1\n. \"$dir/lib.ps1\"\n",
            "./lib.ps1",
        ),
        (
            "load.php",
            "<?php\nrequire_once('dep.php');\ninclude $var;\n",
            "dep.php",
        ),
        (
            "load.php",
            "<?php\ninclude_once \"dep.php\";\nrequire 'p' . $name;\n",
            "dep.php",
        ),
    ] {
        let Some(entry) = languages::find_entry(&extension_of(path, true, "")) else {
            continue;
        };
        let facts = extract_graph_facts_with_metadata(source, path)
            .unwrap()
            .facts;
        assert_eq!(
            facts.imports.len(),
            1,
            "{path}: {:?} {:?}",
            facts.imports,
            {
                let mut parser = tree_sitter::Parser::new();
                parser.set_language(&entry.language).unwrap();
                parser.parse(source, None).unwrap().root_node().to_sexp()
            }
        );
        let load = &facts.imports[0];
        assert_eq!(load.specifier, literal);
        assert_eq!(load.imported_name.as_deref(), Some("*"));
        assert!(load.local_name.is_none());
    }
}

#[cfg(feature = "tree-sitter-kotlin")]
#[test]
fn script_grammars_kotlin_explicit_import_and_package_visibility() {
    let source = "package service\nimport tools.lib.leaf as action\nimport other.*\nprivate fun hidden() = 0\nfun run() = action()\n";
    let graph = extract_graph_facts_with_metadata(source, "app.kt")
        .unwrap()
        .facts;
    assert_eq!(graph.imports.len(), 1);
    let import = &graph.imports[0];
    assert_eq!(import.specifier, "tools.lib.leaf");
    assert_eq!(import.imported_name.as_deref(), Some("leaf"));
    assert_eq!(import.local_name.as_deref(), Some("action"));
    let hidden = graph
        .declarations
        .iter()
        .find(|d| d.name == "hidden")
        .unwrap();
    assert!(!hidden.exported);
    assert!(hidden.exported_as.is_empty());
    let run = graph.declarations.iter().find(|d| d.name == "run").unwrap();
    assert_eq!(run.exported_as, ["service.run"]);
}
