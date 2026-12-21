use super::*;

/// A manifest states only what it writes as text: a computed version, a
/// property, a workspace's field or another section's is none.
#[test]
fn a_manifest_states_only_literal_text() {
    use ArtifactType::{Crates, Maven, Npm, Nuget, Pypi, Rubygems};
    for (ecosystem, path, text, name, version) in [
        (Npm, "a/package.json", r#"{"name": "a"}"#, Some("a"), None),
        (Npm, "a/package.json", "not json", None, None),
        (
            Crates,
            "a/Cargo.toml",
            "[dependencies]\nname = \"x\"\n[package]\nname = 'a'\nversion.workspace = true\n",
            Some("a"),
            None,
        ),
        (
            Crates,
            "a/Cargo.toml",
            "[package]\nname = \"a\"\nversion = { workspace = true }\n",
            Some("a"),
            None,
        ),
        (
            Pypi,
            "pyproject.toml",
            "[project]\nname = \"a\"\ndynamic = [\"version\"]\n[tool.x]\nversion = \"9\"\n",
            Some("a"),
            None,
        ),
        (
            Pypi,
            "pyproject.toml",
            "[build-system]\nrequires = []\n",
            None,
            None,
        ),
        (
            Pypi,
            "setup.cfg",
            "[metadata]\nname = a\nversion = attr: a.__version__\n",
            Some("a"),
            None,
        ),
        (
            Pypi,
            "setup.py",
            "name='no'\nsetup(name=NAME, version=read('v'), x=f(name='other'))",
            None,
            None,
        ),
        (
            Maven,
            "a/pom.xml",
            "<project><artifactId>a</artifactId><version>${revision}</version></project>",
            Some("a"),
            None,
        ),
        (
            Rubygems,
            "a/a.gemspec",
            "s.name = NAME\ns.version = A::VERSION\n",
            Some("a"),
            None,
        ),
        (
            Nuget,
            "a/A.B.csproj",
            "<Project><Version>$(V)</Version></Project>",
            Some("A.B"),
            None,
        ),
    ] {
        assert_eq!(
            declared(ecosystem, path, text),
            Declared {
                name: name.map(str::to_owned),
                version: version.map(str::to_owned)
            },
            "{path}: {text}"
        );
    }
}
