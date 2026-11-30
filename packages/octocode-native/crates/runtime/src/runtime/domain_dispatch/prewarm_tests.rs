use super::*;
use octocode_runtime_base::config::LspPrewarm;

/// Every local tool's row may name a project manifest (a structureSearch
/// listing, a search hit, a read): `targeted` and `all` warm its server,
/// `off` warms nothing. A named source file stays the read and search tools'
/// under `targeted`.
#[test]
fn manifests_warm_under_every_mode_but_off() {
    let local = [
        ToolId::StructureSearch,
        ToolId::LocalSearch,
        ToolId::LocalFetch,
        ToolId::AstSearch,
    ];
    for tool in local {
        assert!(!warms_manifests(LspPrewarm::Off, tool), "{tool:?}");
        assert!(!warms_named_file(LspPrewarm::Off, tool), "{tool:?}");
        assert!(warms_manifests(LspPrewarm::Targeted, tool), "{tool:?}");
        assert!(warms_manifests(LspPrewarm::All, tool), "{tool:?}");
    }
    assert!(!warms_named_file(
        LspPrewarm::Targeted,
        ToolId::StructureSearch
    ));
}
