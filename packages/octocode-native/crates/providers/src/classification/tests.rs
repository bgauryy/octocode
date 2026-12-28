#[test]
fn the_built_in_provider_needs_no_setting() {
    assert!(
        octocode_runtime_base::config::CONFIG_FIELDS
            .iter()
            .all(|field| !field.path.starts_with("classification.type")),
        "no setting selects the provider"
    );
    assert!(!super::provider().defaults().host.is_empty());
}

/// The host and model the docs and `config list` name are the ones a call uses.
#[test]
fn the_displayed_classification_defaults_are_the_providers_own() {
    let defaults = super::provider().defaults();
    assert_eq!(
        octocode_runtime_base::config::field::CLASSIFICATION_API_HOST.display_default,
        Some(defaults.host)
    );
    assert_eq!(
        octocode_runtime_base::config::field::CLASSIFICATION_MODEL.display_default,
        Some(defaults.model)
    );
}
