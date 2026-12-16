//! The version a package row checks is the one the registry resolves the
//! request to: a dist-tag spelled like a version, a Cargo version listed with
//! build metadata.
use super::*;

/// A version the request names that the registry answers is checked, and
/// OSV is asked about the registry's version.
async fn checked(http: &RouteHttp, ecosystem: &str, name: &str, version: &str) -> Value {
    let data = answer(
        http,
        json!({"operation": "package", "ecosystem": ecosystem, "packageName": name,
            "version": version}),
    )
    .await
    .unwrap_or_else(|error| panic!("{name} {version}: {}", error.message));
    assert!(data.get("errorCode").is_none(), "{data}");
    assert!(data.get("versionEvaluated").is_none(), "{data}");
    data
}

/// npm `v12-lts` is a dist-tag: the row checks the version it names.
#[tokio::test]
async fn a_dist_tag_spelled_like_a_version_checks_the_version_it_names() {
    let packument = json_fixture(
        r#"{
            "dist-tags": {"latest": "17.0.0", "v12-lts": "12.2.17"},
            "versions": {"12.2.17": {}, "17.0.0": {}}
        }"#,
    );
    let http = RouteHttp::new()
        .json("/pkg", packument)
        .json("/pkg/v12-lts", json!({"name": "pkg", "version": "12.2.17"}))
        .osv_pages(vec![(200, json!({}))]);
    checked(&http, "npm", "pkg", "v12-lts").await;
    assert_eq!(http.osv_queries()[0]["version"], "12.2.17");
}

/// The pin a Cargo lockfile holds without build metadata (`wasi 0.10.0`)
/// names the release crates.io lists with it.
#[tokio::test]
async fn a_cargo_pin_without_build_metadata_checks_the_listed_release() {
    let http = RouteHttp::new()
        .json(
            "/api/v1/crates/wasi",
            json_fixture(
                r#"{
                    "crate": {"name": "wasi", "max_stable_version": "0.11.0+wasi-snapshot-preview1"},
                    "versions": [
                        {"num": "0.11.0+wasi-snapshot-preview1"},
                        {"num": "0.10.0+wasi-snapshot-preview1"}
                    ]
                }"#,
            ),
        )
        .osv_pages(vec![(200, json!({}))]);
    checked(&http, "crates", "wasi", "0.10.0").await;
    assert_eq!(
        http.osv_queries()[0]["version"],
        "0.10.0+wasi-snapshot-preview1"
    );
}

/// A registry holding `pkg` at `versions`, the last its latest: npm, PyPI and
/// crates.io answer alike.
fn holding(versions: &[&str]) -> RouteHttp {
    let latest = versions.last().expect("a version");
    let pypi = |version: &str| {
        json!({"info": {"name": "pkg", "version": version, "yanked": false},
            "urls": [{"upload_time_iso_8601": "2023-05-22T15:12:42Z"}]})
    };
    let each = |entry: Value| {
        versions
            .iter()
            .map(|version| ((*version).to_owned(), entry.clone()))
            .collect::<serde_json::Map<_, _>>()
    };
    let mut project = pypi(latest);
    project["releases"] = Value::Object(each(json!([{"yanked": false}])));
    let mut http = RouteHttp::new()
        .json("/pypi/pkg/json", project)
        .json(
            "/pkg",
            json!({"name": "pkg", "dist-tags": {"latest": latest}, "versions": each(json!({}))}),
        )
        .json("/pkg/latest", json!({"name": "pkg", "version": latest}))
        .json(
            "/api/v1/crates/pkg",
            json!({"crate": {"name": "pkg", "max_stable_version": latest},
                "versions": versions.iter().map(|num| json!({"num": num})).collect::<Vec<_>>()}),
        );
    for version in versions {
        http = http
            .json(&format!("/pypi/pkg/{version}/json"), pypi(version))
            .json(
                &format!("/pkg/{version}"),
                json!({"name": "pkg", "version": version}),
            );
    }
    http
}

/// The versions OSV was asked about.
fn asked_of_osv(http: &RouteHttp) -> Vec<String> {
    http.osv_queries()
        .iter()
        .filter_map(|query| Some(query.get("version")?.as_str()?.to_owned()))
        .collect()
}

/// A range is checked at the one version it resolves to, and the verdict says
/// so in both views, however the range is written: with an operator, a
/// wildcard, or as a bare number its ecosystem reads as a range. No
/// advisories there is no word on the rest of the range.
#[tokio::test]
async fn a_ranges_verdict_names_the_one_version_checked() {
    for (ecosystem, range) in [
        ("pypi", "2.31.*"),
        ("pypi", "2.31.x"),
        ("pypi", "==2.31.*"),
        ("pypi", ">=2,<2.32"),
        ("pypi", "!=2.34.2"),
        ("npm", "2.31.x"),
        ("npm", "2.31"),
        ("npm", "=2.31"),
        ("npm", "~2.31.0"),
        ("crates", "2.31.*"),
        ("crates", "~2.31"),
        ("crates", "=2.31"),
        ("crates", ">=2, <2.32"),
    ] {
        for view in ["summary", "details"] {
            let http = holding(&["2.30.0", "2.31.0", "2.34.2"]).osv_pages(vec![(200, json!({}))]);
            let data = answer(
                &http,
                json!({"operation": "package", "ecosystem": ecosystem, "packageName": "pkg",
                    "version": range, "view": view}),
            )
            .await
            .unwrap_or_else(|error| panic!("{ecosystem} {range}: {}", error.message));
            assert_eq!(asked_of_osv(&http)[0], "2.31.0", "{ecosystem} {range}");
            assert_eq!(data["affected"], false, "{ecosystem} {range}: {data}");
            let said = data["answer"].as_str().unwrap_or_default();
            assert!(
                said.contains("Only pkg@2.31.0 was checked")
                    && said.contains(&format!("range {range}")),
                "{ecosystem} {range} {view}: {data}"
            );
        }
    }
    // One version, or a tag, names what was checked itself.
    for (ecosystem, version) in [
        ("pypi", "2.31.0"),
        ("pypi", "==2.31.0"),
        ("npm", "v2.31.0"),
        ("npm", "latest"),
        ("crates", "2.31.0"),
    ] {
        let http = holding(&["2.30.0", "2.31.0"]).osv_pages(vec![(200, json!({}))]);
        let data = checked(&http, ecosystem, "pkg", version).await;
        assert!(
            !data["answer"].to_string().contains("range"),
            "{ecosystem} {version}: {data}"
        );
    }
}

/// A version read as another form than written says so, in this tool as in
/// `artifactSearch`; a form the ecosystem defines is not a reading.
#[tokio::test]
async fn a_reading_of_the_version_is_warned_about() {
    for (version, read) in [("2.31.x", true), ("2.31.*", true), ("==2.31.*", false)] {
        let http = holding(&["2.31.0", "2.34.2"]).osv_pages(vec![(200, json!({}))]);
        let data = checked(&http, "pypi", "pkg", version).await;
        assert_eq!(
            data["warnings"].to_string().contains("read as ==2.31.*"),
            read,
            "{version}: {data}"
        );
    }
}

/// A range no release matches is a failed lookup: OSV is never asked about a
/// version spelled as the range, which it matches with the package's whole
/// history. A pinned version is asked as the version it names.
#[tokio::test]
async fn osv_is_asked_about_one_version_never_about_a_range() {
    let advisory = || json!({"vulns": [{"id": "GHSA-aaaa-bbbb-cccc"}]});
    for (ecosystem, version, asked) in [
        ("pypi", ">=99", None),
        ("pypi", "4.*", None),
        ("pypi", "4.x", None),
        ("pypi", "===2.31.x", None),
        ("pypi", "==99.0", Some("99.0")),
        ("npm", "^99.0.0", None),
        ("npm", "no-such-tag", None),
        ("npm", "=99.0.0", Some("99.0.0")),
        ("crates", "99", None),
        ("crates", "99.0.0", Some("99.0.0")),
    ] {
        let http = holding(&["2.31.0"]).osv_pages(vec![(200, advisory()), (200, advisory())]);
        let data = answer(
            &http,
            json!({"operation": "package", "ecosystem": ecosystem, "packageName": "pkg",
                "version": version}),
        )
        .await
        .unwrap_or_else(|error| panic!("{ecosystem} {version}: {}", error.message));
        let sent = asked_of_osv(&http);
        assert_eq!(
            sent,
            asked.into_iter().collect::<Vec<_>>(),
            "{ecosystem} {version}: {data}"
        );
        if asked.is_none() {
            assert!(
                data.get("affected").is_none(),
                "{ecosystem} {version}: {data}"
            );
            assert_eq!(
                data["errorCode"], "notFound",
                "{ecosystem} {version}: {data}"
            );
        }
    }
}

/// A name the registry does not hold (removed, as for malware) has no release
/// to resolve a range to: OSV is asked by name, and no version is called
/// affected. One version is still asked about.
#[tokio::test]
async fn a_range_of_an_unregistered_name_is_no_version() {
    let advisory = || json!({"vulns": [{"id": "MAL-2024-1"}]});
    for (ecosystem, version, asked) in [
        ("npm", "^1.0.0", None),
        ("npm", "1.x", None),
        ("pypi", "1.*", None),
        ("crates", "1", None),
        ("npm", "1.0.0", Some("1.0.0")),
        ("pypi", "==1.0.0", Some("1.0.0")),
    ] {
        let http = RouteHttp::new().osv_pages(vec![(200, advisory()), (200, advisory())]);
        let data = answer(
            &http,
            json!({"operation": "package", "ecosystem": ecosystem, "packageName": "gone",
                "version": version}),
        )
        .await
        .unwrap_or_else(|error| panic!("{ecosystem} {version}: {}", error.message));
        assert_eq!(
            asked_of_osv(&http),
            asked.into_iter().collect::<Vec<_>>(),
            "{ecosystem} {version}: {data}"
        );
        let said = data["answer"].as_str().unwrap_or_default();
        assert!(
            !said.contains("resolves to"),
            "{ecosystem} {version}: {data}"
        );
        assert_eq!(
            data.get("affected").is_some(),
            asked.is_some(),
            "{ecosystem} {version}: {data}"
        );
        assert!(
            !said.contains("no version was given"),
            "{ecosystem} {version}: {data}"
        );
        // The malware report holds whatever version was meant.
        assert!(
            data["cautions"].to_string().contains("malware"),
            "{ecosystem} {version}: {data}"
        );
    }
}

/// A package name and one exact version as `ecosystem` writes them.
fn one_exact(ecosystem: &str) -> (&'static str, &'static str) {
    match ecosystem {
        "maven" => ("org.example:pkg", "1.7.0"),
        "go" => ("github.com/o/pkg", "v1.7.0"),
        "packagist" => ("o/pkg", "v1.7.0"),
        "SwiftURL" => ("github.com/o/pkg", "1.7.0"),
        "GitHub Actions" => ("o/pkg", "v1.7.0"),
        "CRAN" => ("pkg", "1.7-2"),
        "Debian" | "Ubuntu" => ("pkg", "1:3.0.11-1~deb12u2"),
        "Alpine" | "Wolfi" | "Chainguard" | "Alpaquita" => ("pkg", "1.1.1t_p2-r0"),
        "Rocky Linux" | "AlmaLinux" | "Red Hat" | "SUSE" | "openSUSE" | "Mageia" | "openEuler"
        | "Azure Linux" => ("pkg", "1:3.0.7^git1-18.el9_2"),
        _ => ("pkg", "1.7.0"),
    }
}

/// OSV answers any text sent as a version, a range or a tag too, and that
/// answer is about no release. In every ecosystem of the contract, whether a
/// registry resolves it or none is read, OSV is asked at one exact version or
/// by name: a range, a wildcard or a tag has no verdict and the reply says
/// what to send; an exact version keeps its verdict.
#[tokio::test]
async fn no_ecosystem_asks_osv_at_a_version_that_is_not_one() {
    const NO_ONE_VERSION: [&str; 28] = [
        "^1.7.0",
        "~1.7",
        "~> 1.7",
        "~=1.7",
        ">=1.7.0 <2.0.0",
        ">= 1.7",
        "<2",
        ">1.0,<2.0",
        "[1.0,2.0)",
        "1.0 - 2.0",
        "1 || 2",
        "1.7.*",
        "1.7.x",
        "1.X",
        "3.x.0",
        "3.1.x-r0",
        "v1.x",
        "=1.7.*",
        "1.0..2.0",
        "1.0...2.0",
        "7.0.0..7.0.8",
        "1:^1.2.3",
        "*",
        "x",
        "latest",
        "stable",
        "any",
        "main",
    ];
    let mut wrong = Vec::new();
    let mut check = |right: bool, what: String| {
        if !right {
            wrong.push(what);
        }
    };
    for ecosystem in super::ecosystem::tests::every_ecosystem() {
        let spelled = ecosystem.to_string();
        let (name, exact) = one_exact(&spelled);
        let record = json!({"vulns": [{"id": "GHSA-aaaa-bbbb-cccc", "affected": [{
            "package": {"name": name, "ecosystem": super::ecosystem::osv(ecosystem)},
            "ranges": [{"type": "ECOSYSTEM", "events": [{"introduced": "0"}]}]}]}]});
        let releases = match super::ecosystem::takes_release(ecosystem).expect("the contract") {
            true => [None, Some("9")].as_slice(),
            false => [None].as_slice(),
        };
        for release in releases {
            for version in NO_ONE_VERSION.into_iter().chain([exact]) {
                let http =
                    RouteHttp::new().osv_pages(vec![(200, record.clone()), (200, record.clone())]);
                let mut query = json!({"operation": "package", "ecosystem": spelled,
                    "packageName": name, "version": version, "view": "summary"});
                if let Some(release) = release {
                    query["release"] = json!(release);
                }
                let answered = answer(&http, query).await;
                let sent = asked_of_osv(&http);
                let at = format!("{spelled} {version:?} {release:?}: sent {sent:?}");
                if version == exact {
                    let data = match answered {
                        Ok(data) => data,
                        // Its registry could not be read here: nothing was asked.
                        Err(error) => {
                            check(
                                sent.is_empty()
                                    && super::ecosystem::registry(ecosystem)
                                        .expect("the contract")
                                        .is_some(),
                                format!("{at}: {}", error.message),
                            );
                            continue;
                        }
                    };
                    let by_name = !super::ecosystem::osv_orders_versions(ecosystem).expect("known");
                    check(
                        sent.first().is_none_or(|first| first == exact)
                            && sent.is_empty() == by_name
                            && data["affected"] == true,
                        format!("{at} {data}"),
                    );
                    continue;
                }
                check(sent.is_empty(), at.clone());
                // Refused before OSV was asked, or answered by name.
                let Ok(data) = answered else { continue };
                check(
                    data.get("affected").is_none()
                        && data["advisoryCount"] == 1
                        && data["answer"].as_str().is_some_and(|said| {
                            said.contains("send one exact version")
                                && said.contains(&format!("\"{version}\""))
                        }),
                    format!("{at} {data}"),
                );
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong, such as:\n{}",
        wrong.len(),
        wrong
            .iter()
            .step_by(wrong.len().div_ceil(40))
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Whether `ecosystem` itself writes a version after `prefix`, so that form is
/// no reading to warn about: node-semver skips a `v` and an `=`, PEP 440 a `v`
/// and pins with `==`, Cargo pins with `=`, the tags of Go and GitHub Actions
/// carry the `v`, and Packagist lists both.
fn writes_prefix(ecosystem: &str, prefix: &str) -> bool {
    let own: &[&str] = match ecosystem {
        "npm" => &["v", "="],
        "pypi" => &["v", "=="],
        "crates" => &["="],
        "go" | "GitHub Actions" | "packagist" => &["v"],
        _ => &[],
    };
    own.contains(&prefix.trim())
}

/// A version written with a `v` or an `=` names the release without it. OSV is
/// asked at the ecosystem's own spelling, as it reads `v7.0.4` as no RubyGems
/// version it knows and answers with other advisories; the row says how the
/// version was read, unless the ecosystem writes it so.
#[tokio::test]
async fn osv_is_asked_at_the_ecosystems_own_spelling() {
    let mut wrong = Vec::new();
    for ecosystem in super::ecosystem::tests::every_ecosystem() {
        let spelled = ecosystem.to_string();
        let (name, exact) = one_exact(&spelled);
        let bare = exact.trim_start_matches('v');
        for prefix in ["v", "=", "==", "= "] {
            let written = format!("{prefix}{bare}");
            let http = RouteHttp::new().osv_pages(vec![
                (
                    200,
                    json!({"vulns": [{"id": "GHSA-aaaa-bbbb-cccc"}]})
                );
                2
            ]);
            let answered = answer(
                &http,
                json!({"operation": "package", "ecosystem": spelled, "packageName": name,
                    "version": written, "view": "summary"}),
            )
            .await;
            let sent = asked_of_osv(&http);
            let at = format!("{spelled} {written:?}: sent {sent:?}");
            let Ok(data) = answered else {
                // Refused, or its registry is unread here: nothing was asked.
                if !sent.is_empty()
                    || super::ecosystem::registry(ecosystem)
                        .expect("known")
                        .is_none()
                {
                    wrong.push(at);
                }
                continue;
            };
            let own = if spelled == "go" { exact } else { bare };
            let by_name = !super::ecosystem::osv_orders_versions(ecosystem).expect("known");
            let asked = match sent.first() {
                Some(first) => first == own || (spelled == "packagist" && first == exact),
                None => by_name,
            };
            let warned = data["warnings"]
                .to_string()
                .contains(&format!("version {written} read as "));
            if !asked || warned == writes_prefix(&spelled, prefix) {
                wrong.push(format!("{at} {data}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A calendar tag of an action is one version: its zeros pad the month and
/// the day, in the tag asked and in the record.
#[tokio::test]
async fn a_calendar_tag_is_compared_with_the_records_ranges() {
    for (version, affected) in [
        ("2024.01.15", true),
        ("v2024.01.15", true),
        ("2024.1.15", true),
        ("2024.02.01", false),
        ("v2024.03.01", false),
    ] {
        let http = RouteHttp::new().osv_pages(vec![(
            200,
            json!({"vulns": [{"id": "GHSA-aaaa-bbbb-cccc", "affected": [{
                "package": {"name": "o/pkg", "ecosystem": "GitHub Actions"},
                "ranges": [{"type": "ECOSYSTEM",
                    "events": [{"introduced": "0"}, {"fixed": "2024.02.01"}]}]}]}]}),
        )]);
        let data = checked(&http, "GitHub Actions", "o/pkg", version).await;
        assert_eq!(data["affected"], affected, "{version}: {data}");
    }
}

/// Packagist lists branches among its versions. The lookup finds one, and it
/// gets no verdict, on the first page and on the next: OSV orders `7.1.x-dev`
/// before 7.1.0, so it would report what the branch has fixed.
#[tokio::test]
async fn a_branch_is_found_and_gets_no_verdict() {
    for version in ["7.1.x-dev", "7.x-dev", "dev-main", "dev-feature-x"] {
        let http = RouteHttp::new()
            .json(
                "/p2/o/pkg.json",
                json!({"packages": {"o/pkg": [{"name": "o/pkg", "version": "v7.1.0"}]}}),
            )
            .json(
                "/p2/o/pkg~dev.json",
                json!({"packages": {"o/pkg": [{"name": "o/pkg", "version": version}]}}),
            )
            .osv_pages(vec![
                (
                    200,
                    json!({"vulns": [{"id": "GHSA-aaaa-bbbb-cccc"}], "next_page_token": "t1"}),
                ),
                (503, json!({})),
            ]);
        let stopped = checked(&http, "packagist", "o/pkg", version).await;
        let next = stopped["next"]["nextPage"]["input"]["queries"][0].clone();
        let last = RouteHttp::new().osv_pages(vec![(200, json!({}))]);
        let resumed = answer(&last, next).await.expect("a row");
        for (http, data) in [(&http, &stopped), (&last, &resumed)] {
            assert!(asked_of_osv(http).is_empty(), "{version}: {data}");
            for verdict in ["affected", "version", "versionEvaluated", "versionListed"] {
                assert!(data.get(verdict).is_none(), "{version} {verdict}: {data}");
            }
        }
        assert_eq!(
            resumed["advisories"][0]["id"], "GHSA-aaaa-bbbb-cccc",
            "{resumed}"
        );
        let said = resumed["answer"].to_string();
        assert!(
            said.contains("across all versions, which is no verdict on one")
                && said.contains("is a branch, whose code moves, not one release"),
            "{version}: {said}"
        );
    }
}

/// A registry that lists the release under another spelling answers for it:
/// the row and OSV take the registry's spelling, the warning says so, and a
/// release published with its `v` keeps it.
#[tokio::test]
async fn a_release_the_registry_spells_otherwise_is_that_release() {
    let gem = |number: &str| json!({"name": "pkg", "version": number, "number": number});
    for (asked, reads) in [
        ("v7.0.4", "7.0.4"),
        ("=7.0.4", "7.0.4"),
        ("7.1", "7.1.0"),
        ("7.0.4", "7.0.4"),
    ] {
        let http = RouteHttp::new()
            .json(
                "/api/v1/versions/pkg.json",
                json!([{"number": "7.1.0"}, {"number": "7.0.4"}]),
            )
            .json("/api/v2/rubygems/pkg/versions/7.0.4.json", gem("7.0.4"))
            .json("/api/v2/rubygems/pkg/versions/7.1.0.json", gem("7.1.0"))
            .osv_pages(vec![(200, json!({}))]);
        let data = checked(&http, "rubygems", "pkg", asked).await;
        assert_eq!(asked_of_osv(&http)[0], reads, "{asked}: {data}");
        assert!(data.get("versionListed").is_none(), "{asked}: {data}");
        assert_eq!(
            data["warnings"]
                .to_string()
                .contains(&format!("version {asked} read as {reads}.")),
            asked != reads,
            "{asked}: {data}"
        );
    }
}
