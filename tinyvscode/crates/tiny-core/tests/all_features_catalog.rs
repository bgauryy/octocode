//! A declaration accepted by the plugin parser must also load in its owning catalog.
use tiny_core::{lsp::catalog::Catalog, plugin::manifest::PluginManifest};

#[test]
fn all_features_lsp_recipe_is_accepted_by_the_real_catalog() {
    let text = include_str!("../../../examples/plugin-all-features/plugin.toml");
    let manifest = PluginManifest::parse_v1(text).unwrap();
    let (catalog, problems) = Catalog::embedded().with_extra(
        manifest
            .servers
            .iter()
            .map(|server| (manifest.id.clone(), server.table.clone())),
    );
    assert!(problems.is_empty(), "{problems:?}");
    for declared in manifest.servers {
        assert!(
            catalog
                .servers
                .iter()
                .any(|server| server.name == declared.name)
        );
    }
}
