//! The chat profile picker's groups: the profiles of `config.toml` first, as before, then each
//! catalog provider (tinyeditor's `models.json`, a picked file, Pi's file) with its icon and a
//! tag naming the file it came from.
use std::collections::BTreeMap;

use egui::Ui;
use tiny_core::config::{AgentProfile, CatalogSource};
use tiny_ui::design;

use crate::agent::provider_icons::profile_icon;

/// The tag of the profiles `config.toml` defines.
pub(crate) const CONFIG: &str = "config";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PickerGroup<'a> {
    /// The provider's ID in its catalog; `None` for `config.toml`'s profiles.
    pub provider: Option<&'a str>,
    /// `config`, `tinyeditor`, `file` or `pi`.
    pub source: &'static str,
    pub icon: Option<&'static str>,
    pub profiles: Vec<&'a str>,
}

/// Groups `profiles` for the picker: `config.toml`'s first, then one group per catalog
/// provider, tinyeditor's file before a picked file before Pi's.
pub(crate) fn picker_groups(profiles: &BTreeMap<String, AgentProfile>) -> Vec<PickerGroup<'_>> {
    let mut own = PickerGroup {
        provider: None,
        source: CONFIG,
        icon: None,
        profiles: Vec::new(),
    };
    let mut linked: BTreeMap<(CatalogSource, &str), PickerGroup<'_>> = BTreeMap::new();
    for (name, profile) in profiles {
        let Some(link) = &profile.catalog else {
            own.profiles.push(name);
            continue;
        };
        linked
            .entry((link.source, link.provider.as_str()))
            .or_insert_with(|| PickerGroup {
                provider: Some(link.provider.as_str()),
                source: link.source.label(),
                icon: profile_icon(profile),
                profiles: Vec::new(),
            })
            .profiles
            .push(name);
    }
    let own = (!own.profiles.is_empty()).then_some(own);
    own.into_iter().chain(linked.into_values()).collect()
}

/// A group's heading: the provider's icon and ID, and the tag of its source.
pub(super) fn heading(ui: &mut Ui, group: &PickerGroup<'_>) {
    ui.horizontal(|ui| {
        let name = group.provider.unwrap_or("Profiles");
        let text = group
            .icon
            .map_or_else(|| name.to_owned(), |icon| format!("{icon}  {name}"));
        ui.label(egui::RichText::new(text).small().weak());
        let ink = ui.visuals().weak_text_color();
        let fill = design::tag_fill(ui, ink);
        design::tag_label(ui, group.source, (fill, ink));
    });
}

#[cfg(test)]
mod tests {
    use tiny_core::config::{AgentKind, ApiPreset, CatalogLink};

    use super::*;

    fn linked(source: CatalogSource, provider: &str, url: &str) -> AgentProfile {
        AgentProfile {
            kind: AgentKind::Api,
            base_url: Some(url.into()),
            catalog: Some(CatalogLink {
                source,
                provider: provider.into(),
            }),
            ..AgentProfile::default()
        }
    }

    #[test]
    fn config_profiles_lead_and_each_catalog_provider_is_one_tagged_group() {
        let mut profiles = BTreeMap::new();
        profiles.insert("mine".to_owned(), AgentProfile::default());
        let pi = linked(CatalogSource::Pi, "zen", ApiPreset::OPENCODE.base_url);
        profiles.insert("pi-zen".to_owned(), pi.clone());
        profiles.insert("pi-zen-2".to_owned(), pi);
        let own = linked(
            CatalogSource::Tinyeditor,
            "work",
            ApiPreset::ANTHROPIC.base_url,
        );
        profiles.insert("work".to_owned(), own);
        let file = linked(CatalogSource::File, "lab", "https://lab.example.invalid/v1");
        profiles.insert("pi-lab".to_owned(), file);

        let groups = picker_groups(&profiles);
        let summary: Vec<_> = groups
            .iter()
            .map(|g| (g.provider, g.source, g.profiles.clone()))
            .collect();
        assert_eq!(
            summary,
            [
                (None, CONFIG, vec!["mine"]),
                (Some("work"), "tinyeditor", vec!["work"]),
                (Some("lab"), "file", vec!["pi-lab"]),
                (Some("zen"), "pi", vec!["pi-zen", "pi-zen-2"]),
            ]
        );
        assert_eq!(groups[1].icon, Some(tiny_ui::providers::CLAUDE));
        assert_eq!(groups[2].icon, None, "an unknown host has no icon");
        assert_eq!(groups[3].icon, Some(tiny_ui::providers::OPENCODE));
    }

    #[test]
    fn without_config_profiles_the_catalog_groups_stand_alone() {
        let mut profiles = BTreeMap::new();
        let own = linked(CatalogSource::Tinyeditor, "work", ApiPreset::XAI.base_url);
        profiles.insert("work".to_owned(), own);
        let groups = picker_groups(&profiles);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].source, "tinyeditor");
    }
}
