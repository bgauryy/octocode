//! Whose release a tag is that names no package: the package's own manifest
//! at the tag's commit says.
use super::super::test_http::{KnownTags, RouteHttp, test_budget};
use super::super::{ArtifactItem, TagAbsence};
use super::{CheckFailure, RegistryClient, pin_release_tag};
use octocode_contract_types::ArtifactType;

/// A release the registry names no commit for.
struct Release {
    ecosystem: ArtifactType,
    name: &'static str,
    version: &'static str,
    repository: &'static str,
    directory: Option<&'static str>,
}

impl Release {
    const fn new(
        ecosystem: ArtifactType,
        name: &'static str,
        version: &'static str,
        repository: &'static str,
    ) -> Self {
        Self {
            ecosystem,
            name,
            version,
            repository,
            directory: None,
        }
    }

    const fn under(mut self, directory: &'static str) -> Self {
        self.directory = Some(directory);
        self
    }

    /// The row after its release tag was looked up.
    async fn pinned(&self, tags: &KnownTags) -> ArtifactItem {
        self.declaring(None, tags).await
    }

    /// [`Self::pinned`] of a package whose metadata names `tag`.
    async fn declaring(&self, tag: Option<&str>, tags: &KnownTags) -> ArtifactItem {
        let (http, budget) = (RouteHttp::new(), test_budget());
        let client = RegistryClient {
            tags: Some(tags),
            ..RegistryClient::new(&http, &budget)
        };
        let mut row = ArtifactItem::new(self.ecosystem, self.name.into(), String::new());
        row.repository = Some(format!("https://github.com/{}", self.repository));
        row.repository_directory = self.directory.map(str::to_owned);
        row.version = Some(self.version.into());
        let name = self.name.rsplit(':').next().unwrap_or(self.name);
        pin_release_tag(&mut row, name, self.version, tag, &client).await;
        row
    }
}

/// The reads of files and trees among `tags`' checks.
fn manifest_reads(tags: &KnownTags) -> Vec<String> {
    tags.seen()
        .into_iter()
        .filter(|seen| seen.contains("^tree@") || seen.contains("^file@"))
        .collect()
}

const LANGCHAIN_CORE: Release = Release::new(
    ArtifactType::Pypi,
    "langchain-core",
    "0.1.0",
    "langchain-ai/langchain",
);

/// A repository's plain tag is another package's release as easily as this
/// one's: the manifest at its commit that names another package, or this one
/// at another version, leaves the row with no release ref, and the row names
/// the tag it passed over.
#[tokio::test]
async fn a_plain_tag_whose_manifest_names_another_release_is_not_pinned() {
    let isequal = Release::new(
        ArtifactType::Npm,
        "lodash.isequal",
        "4.5.0",
        "lodash/lodash",
    );
    let openai = Release::new(
        ArtifactType::Pypi,
        "langchain-openai",
        "0.0.2",
        "langchain-ai/langchain",
    );
    for (release, tags, passed_over) in [
        (
            isequal,
            KnownTags::new(vec!["lodash/lodash@HEAD", "lodash/lodash@4.5.0=abc"]).with_file(
                "abc",
                "package.json",
                r#"{"name": "lodash", "version": "4.5.0"}"#,
            ),
            "4.5.0",
        ),
        (
            LANGCHAIN_CORE,
            KnownTags::new(vec![
                "langchain-ai/langchain@HEAD",
                "langchain-ai/langchain@v0.1.0=abc",
            ])
            .with_file(
                "abc",
                "libs/core/pyproject.toml",
                "[tool.poetry]\nname = \"langchain-core\"\nversion = \"0.1.7\"\n",
            )
            .with_file(
                "abc",
                "pyproject.toml",
                "[tool.poetry]\nname = \"langchain-monorepo\"\nversion = \"0.0.1\"\n",
            ),
            "v0.1.0",
        ),
        (
            openai,
            KnownTags::new(vec![
                "langchain-ai/langchain@HEAD",
                "langchain-ai/langchain@v0.0.2=abc",
            ])
            .with_file(
                "abc",
                "pyproject.toml",
                "[tool.poetry]\nname = \"langchain\"\nversion = \"0.0.2\"\n",
            ),
            "v0.0.2",
        ),
    ] {
        let row = release.pinned(&tags).await;
        assert_eq!(
            row.source_ref,
            None,
            "{}: {:?}",
            row.package_name,
            tags.seen()
        );
        assert!(!row.source_tag && row.release_tag.is_none());
        let Some(TagAbsence::Unproven(said)) = &row.tag_absence else {
            panic!("{}: {:?}", row.package_name, row.tag_absence);
        };
        assert!(said.contains(passed_over), "{said}");
    }
}

/// The manifest that names this package at this version makes a plain tag
/// its release: a monorepo released in lockstep, in each ecosystem's own
/// manifest, wherever the registry places the package.
#[tokio::test]
async fn a_plain_tag_whose_manifest_names_the_release_is_pinned() {
    for (release, path, text) in [
        (
            Release::new(ArtifactType::Npm, "@babel/core", "7.24.0", "babel/babel")
                .under("packages/babel-core"),
            "packages/babel-core/package.json",
            r#"{"name": "@babel/core", "version": "7.24.0"}"#,
        ),
        (
            Release::new(
                ArtifactType::Crates,
                "rand_core",
                "0.3.0",
                "rust-random/rand",
            ),
            "rand_core/Cargo.toml",
            "[package]\nname = \"rand_core\"\nversion = \"0.3.0\" # kept in step\n",
        ),
        (
            Release::new(ArtifactType::Pypi, "Acme.Widget_Core", "1.0", "acme/mono"),
            "libs/acme-widget-core/setup.cfg",
            "[metadata]\nname = acme-widget-core\nversion = 1.0.0\n",
        ),
        (
            Release::new(ArtifactType::Pypi, "acme-old", "1.0.0", "acme/mono"),
            "setup.py",
            "from setuptools import setup\nsetup(\n  name='acme-old',\n  version='1.0.0',\n)\n",
        ),
        (
            Release::new(
                ArtifactType::Maven,
                "org.apache.logging.log4j:log4j-core",
                "2.14.1",
                "apache/logging-log4j2",
            ),
            "log4j-core/pom.xml",
            "<project><!-- <artifactId>x</artifactId> --><parent><groupId>g</groupId>\
             <artifactId>log4j</artifactId><version>2.14.1</version></parent>\
             <artifactId>log4j-core</artifactId></project>",
        ),
        (
            Release::new(ArtifactType::Rubygems, "acme-rails", "2.0.0", "acme/mono"),
            "gems/rails/acme-rails.gemspec",
            "Gem::Specification.new do |s|\n  s.name = \"acme-rails\"\n  s.version = \"2.0.0\"\nend\n",
        ),
        (
            Release::new(ArtifactType::Nuget, "Acme.Json", "3.1.0", "acme/mono"),
            "src/Acme.Json/Acme.Json.csproj",
            "<Project><PropertyGroup><Version>3.1.0</Version></PropertyGroup></Project>",
        ),
    ] {
        let tag = octocode_test_support::kept::<str>(format!(
            "{}@v{}=abc",
            release.repository, release.version
        ));
        let tags = KnownTags::new(vec![tag])
            .with_file("abc", path, text)
            .with_tree(
                "abc",
                vec!["README.md", "other/sub/package.json", "x/pom.xml"],
            );
        let row = release.pinned(&tags).await;
        assert_eq!(
            row.source_ref.as_deref(),
            Some("abc"),
            "{}: {:?} {:?}",
            row.package_name,
            row.tag_absence,
            tags.seen()
        );
        assert!(row.source_tag, "{}", row.package_name);
        assert_eq!(row.tag_absence, None);
    }
}

/// What could not be read proves nothing either way: the tag is not pinned,
/// and the row says it was not checked, and why.
#[tokio::test]
async fn an_unread_manifest_is_no_proof_either_way() {
    let refused = CheckFailure::Refused("Bad credentials".into());
    let known = || KnownTags::new(vec!["acme/mono@HEAD", "acme/mono@v1.0.0=abc"]);
    let npm =
        Release::new(ArtifactType::Npm, "@acme/core", "1.0.0", "acme/mono").under("packages/core");
    for (tags, why) in [
        (
            known()
                .with_tree("abc", vec!["packages/core/package.json"])
                .with_text_failure(refused.clone()),
            refused.describe(),
        ),
        // Listed, and GitHub gives no text for it.
        (
            known().with_tree("abc", vec!["packages/core/package.json"]),
            "packages/core/package.json".to_owned(),
        ),
        // The build names the package in a file no reader knows.
        (
            known().with_tree("abc", vec!["packages/core/build.gradle"]),
            "package.json".to_owned(),
        ),
        // A version the build fills in, beside other packages.
        (
            known()
                .with_file(
                    "abc",
                    "packages/core/package.json",
                    r#"{"name": "@acme/core", "version": "0.0.0-PLACEHOLDER"}"#,
                )
                .with_tree("abc", vec!["packages/other/package.json"]),
            "packages/core/package.json".to_owned(),
        ),
    ] {
        let row = npm.pinned(&tags).await;
        assert_eq!(row.source_ref, None, "{why}: {:?}", tags.seen());
        let Some(TagAbsence::Unproven(said)) = &row.tag_absence else {
            panic!("{why}: {:?}", row.tag_absence);
        };
        assert!(said.contains("not checked"), "{said}");
        assert!(said.contains(&why), "{why}: {said}");
        assert!(!said.contains("PLACEHOLDER"), "the file's text: {said}");
    }
}

/// A package that names itself in the repository's only manifest, at a
/// version its build fills in, is what the repository releases.
#[tokio::test]
async fn the_only_package_of_a_repository_owns_its_plain_tags() {
    let dateutil = Release::new(
        ArtifactType::Pypi,
        "python-dateutil",
        "2.8.2",
        "dateutil/dateutil",
    );
    let text = "setup(name=\"python-dateutil\",\n  use_scm_version=True)\n";
    let tags =
        KnownTags::new(vec!["dateutil/dateutil@2.8.2=abc"]).with_file("abc", "setup.py", text);
    let row = dateutil.pinned(&tags).await;
    assert_eq!(
        row.release_tag.as_deref(),
        Some("2.8.2"),
        "{:?}",
        row.tag_absence
    );
}

/// Evidence costs a tree and the manifest, and only where it decides: a
/// package that is its repository, one whose own tag or metadata names the
/// release, and a repeated question ask for none.
#[tokio::test]
async fn a_manifest_is_read_only_where_it_decides() {
    let npm = |name, repository| Release::new(ArtifactType::Npm, name, "1.0.0", repository);
    let single = KnownTags::new(vec!["acme/widget@v1.0.0"]);
    let row = npm("widget", "acme/widget").pinned(&single).await;
    assert_eq!(row.release_tag.as_deref(), Some("v1.0.0"));
    assert!(
        single
            .seen()
            .iter()
            .all(|seen| ["acme/widget@v1.0.0", "acme/widget@1.0.0"].contains(&seen.as_str())),
        "only the plain tags are asked: {:?}",
        single.seen()
    );
    let own = KnownTags::new(vec!["vitejs/vite@create-vite@1.0.0", "vitejs/vite@v1.0.0"]);
    let row = npm("create-vite", "vitejs/vite")
        .under("packages/create-vite")
        .pinned(&own)
        .await;
    assert_eq!(row.release_tag.as_deref(), Some("create-vite@1.0.0"));
    assert!(manifest_reads(&own).is_empty());
    let activerecord = Release::new(
        ArtifactType::Rubygems,
        "activerecord",
        "7.1.0",
        "rails/rails",
    )
    .under("activerecord");
    let declared = KnownTags::new(vec!["rails/rails@v7.1.0"]);
    let row = activerecord.declaring(Some("v7.1.0"), &declared).await;
    assert_eq!(row.release_tag.as_deref(), Some("v7.1.0"));
    assert!(manifest_reads(&declared).is_empty());
    let shared = KnownTags::new(vec!["acme/mono@HEAD", "acme/mono@v1.0.0=abc"])
        .with_file(
            "abc",
            "packages/core/package.json",
            r#"{"name": "@acme/core", "version": "1.0.1"}"#,
        )
        .with_tree("abc", vec!["package.json", "packages/a/package.json"]);
    npm("@acme/core", "acme/mono")
        .under("packages/core")
        .pinned(&shared)
        .await;
    assert_eq!(
        manifest_reads(&shared),
        [
            "acme/mono^tree@abc",
            "acme/mono^file@abc:packages/core/package.json"
        ]
    );
}

/// The tag list gives a package's own tag however it spells the name: the
/// owner's and the repository's name left out, a lone directory before `/`,
/// `==`. Another package's name before `==` is that package's.
#[tokio::test]
async fn a_listed_tag_is_scoped_by_the_name_it_spells() {
    let sqlite = Release::new(
        ArtifactType::Pypi,
        "apache-airflow-providers-sqlite",
        "2.1.0",
        "apache/airflow",
    );
    let tags = KnownTags::new(vec![
        "apache/airflow@2.1.0=airflow",
        "apache/airflow@providers-sqlite/2.1.0=own",
    ])
    .with_file(
        "airflow",
        "setup.cfg",
        "[metadata]\nname = apache-airflow\n",
    );
    let row = sqlite.pinned(&tags).await;
    assert_eq!(row.release_tag.as_deref(), Some("providers-sqlite/2.1.0"));
    assert_eq!(row.source_ref.as_deref(), Some("own"));
    let own = KnownTags::new(vec!["langchain-ai/langchain@langchain-core==0.1.0=own"]);
    let row = LANGCHAIN_CORE.pinned(&own).await;
    assert_eq!(row.release_tag.as_deref(), Some("langchain-core==0.1.0"));
    let other = KnownTags::new(vec![
        "langchain-ai/langchain@HEAD",
        "langchain-ai/langchain@langchain-robocorp==0.1.0=abc",
    ]);
    let row = LANGCHAIN_CORE.pinned(&other).await;
    assert_eq!(row.source_ref, None);
    assert_eq!(
        row.tag_absence,
        Some(TagAbsence::OtherPackagesOnly(vec![
            "langchain-robocorp==0.1.0".into()
        ]))
    );
}
