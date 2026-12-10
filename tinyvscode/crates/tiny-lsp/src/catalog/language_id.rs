//! The protocol's identifier of a file's language: the `languageId` a client sends when it opens
//! a document. It is not the file's key (the key picks a server: `.ts` and `.tsx` may share
//! one) and not its extension (`.tsx` is `typescriptreact`, `.mts` is `typescript`).

use std::path::Path;

use super::Catalog;

/// Identifiers of files named exactly, before any extension is looked at.
const BY_NAME: &[(&str, &str)] = &[
    ("Dockerfile", "dockerfile"),
    ("Containerfile", "dockerfile"),
    ("Makefile", "makefile"),
    ("makefile", "makefile"),
    ("GNUmakefile", "makefile"),
    ("CMakeLists.txt", "cmake"),
    ("Gemfile", "ruby"),
    ("Rakefile", "ruby"),
];

/// Identifiers by lowercase extension: the protocol's table of known identifiers
/// (`textDocument/didOpen`), and the names servers use for the languages it leaves out.
const BY_EXTENSION: &[(&[&str], &str)] = &[
    (&["rs"], "rust"),
    (&["ts", "mts", "cts"], "typescript"),
    (&["tsx"], "typescriptreact"),
    (&["js", "mjs", "cjs"], "javascript"),
    (&["jsx"], "javascriptreact"),
    (&["py", "pyi"], "python"),
    (&["rb", "rake", "gemspec"], "ruby"),
    (&["go"], "go"),
    (&["c", "h"], "c"),
    (
        &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "ipp"],
        "cpp",
    ),
    (&["m"], "objective-c"),
    (&["mm"], "objective-cpp"),
    (&["java"], "java"),
    (&["kt", "kts"], "kotlin"),
    (&["cs"], "csharp"),
    (&["fs", "fsi", "fsx"], "fsharp"),
    (&["vb"], "vb"),
    (&["swift"], "swift"),
    (&["dart"], "dart"),
    (&["scala", "sc", "sbt"], "scala"),
    (&["ex", "exs"], "elixir"),
    (&["erl", "hrl"], "erlang"),
    (&["hs", "lhs"], "haskell"),
    (&["clj", "cljs", "cljc", "edn"], "clojure"),
    (&["lua"], "lua"),
    (&["php"], "php"),
    (&["pl", "pm"], "perl"),
    (&["r"], "r"),
    (&["sh", "bash", "zsh", "ksh"], "shellscript"),
    (&["ps1", "psm1"], "powershell"),
    (&["bat", "cmd"], "bat"),
    (&["html", "htm"], "html"),
    (&["css"], "css"),
    (&["scss"], "scss"),
    (&["sass"], "sass"),
    (&["less"], "less"),
    (&["json"], "json"),
    (&["jsonc"], "jsonc"),
    (&["yaml", "yml"], "yaml"),
    (&["toml"], "toml"),
    (&["xml"], "xml"),
    (&["xsl", "xslt"], "xsl"),
    (&["md", "markdown"], "markdown"),
    (&["tex", "sty", "cls"], "latex"),
    (&["bib"], "bibtex"),
    (&["sql"], "sql"),
    (&["vue"], "vue"),
    (&["svelte"], "svelte"),
    (&["astro"], "astro"),
    (&["zig", "zon"], "zig"),
    (&["tf", "tfvars"], "terraform"),
    (&["cmake"], "cmake"),
    (&["typ"], "typst"),
    (&["dockerfile"], "dockerfile"),
    (&["diff", "patch"], "diff"),
    (&["ini"], "ini"),
    (&["hbs", "handlebars"], "handlebars"),
    (&["coffee"], "coffeescript"),
    (&["groovy", "gradle"], "groovy"),
    (&["graphql", "gql"], "graphql"),
    (&["proto"], "proto"),
    (&["nix"], "nix"),
    (&["ml", "mli"], "ocaml"),
    (&["jl"], "julia"),
    (&["gleam"], "gleam"),
    (&["elm"], "elm"),
];

/// The known identifier of a file, by its exact name or its lowercase extension.
fn known(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    if let Some((_, id)) = BY_NAME.iter().find(|(known, _)| *known == name) {
        return Some(id);
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    BY_EXTENSION
        .iter()
        .find(|(extensions, _)| extensions.contains(&extension.as_str()))
        .map(|(_, id)| *id)
}

impl Catalog {
    /// The `languageId` to open `path` with: the protocol's identifier when one is known,
    /// else the name of the catalog language its key belongs to (a plugin's language), else
    /// its key (the lowercase extension), else empty.
    pub fn language_id(&self, path: &Path) -> String {
        if let Some(id) = known(path) {
            return id.to_owned();
        }
        let Some(key) = self.key_of(path) else {
            return String::new();
        };
        self.language_of_key(&key)
            .map_or(key, |language| language.name.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{BY_EXTENSION, Catalog, known};

    #[test]
    fn typescript_files_open_with_the_protocol_ids() {
        let catalog = Catalog::embedded();
        let id = |name: &str| catalog.language_id(Path::new(name));
        assert_eq!(id("a.ts"), "typescript");
        assert_eq!(id("a.tsx"), "typescriptreact");
        assert_eq!(id("a.mts"), "typescript");
        assert_eq!(id("a.cts"), "typescript");
        assert_eq!(id("A.TSX"), "typescriptreact");
        assert_eq!(id("a.jsx"), "javascriptreact");
        assert_eq!(id("a.mjs"), "javascript");
        assert_eq!(id("Dockerfile"), "dockerfile");
        assert_eq!(id("a.sh"), "shellscript");
        assert_eq!(id("a.yml"), "yaml");
        // Unknown to the protocol and to the catalog: the key is all there is.
        assert_eq!(id("a.weird"), "weird");
        assert_eq!(id("README"), "");
    }

    #[test]
    fn every_catalog_file_has_a_known_id() {
        let catalog = Catalog::embedded();
        for language in &catalog.languages {
            for extension in &language.extensions {
                let path = format!("file.{extension}");
                assert!(
                    known(Path::new(&path)).is_some(),
                    "{}: .{extension} has no protocol id",
                    language.name
                );
            }
            for name in &language.filenames {
                assert!(
                    known(Path::new(name)).is_some(),
                    "{name} has no protocol id"
                );
            }
        }
        // One id per extension.
        let mut seen = std::collections::HashSet::new();
        for extension in BY_EXTENSION.iter().flat_map(|(extensions, _)| *extensions) {
            assert!(seen.insert(*extension), ".{extension} is listed twice");
        }
    }
}
