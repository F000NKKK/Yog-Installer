//! What the window shows: the products and their state, and for the Modify
//! window every workload and component with what's installed and newest.

use crate::install;
use crate::machine::apt;
use crate::machine::detect::{Found, System};
use crate::plans::compat::{Conflict, Needs, RELEASE_MANIFEST};
use crate::plans::selection::Change;
use crate::sources::catalog::{Catalog, LocalizedTexts};
use crate::sources::releases::Release;
use serde::Serialize;
use std::collections::BTreeMap;

/// A product card.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductView {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub update_available: bool,
    /// The system package manager owns this installation.
    pub apt_managed: bool,
    /// The APT-owned upgrade downloads an official GitHub asset.
    pub apt_from_github: bool,
    pub notes_url: Option<String>,
    /// What starts it, when installed.
    pub program: Option<String>,
    /// Its download for this platform (bytes), when known.
    pub size: Option<u64>,
    /// Its icon's URL.
    pub icon: Option<String>,
}

pub fn products(
    catalog: &Catalog,
    installed: &[Found],
    latest: &BTreeMap<String, Release>,
    system: &dyn System,
    apt_releases: &BTreeMap<String, Release>,
) -> Vec<ProductView> {
    catalog
        .products
        .iter()
        .map(|p| {
            let have = installed.iter().find(|f| f.id == p.id);
            let newest = latest.get(&p.id);
            let item = install::Item::Product(p);
            let external = have.filter(|f| apt::declared(p) && !f.managed);
            let apt_release = apt_releases.get(&p.id);
            let (latest, update_available, apt_from_github) = if let Some(record) = external {
                match apt::available(p, &record.version, apt_release, system) {
                    Some(apt::Upgrade::Apt(version)) => (Some(version), true, false),
                    Some(apt::Upgrade::Github(version)) => (Some(version), true, true),
                    None => (None, false, false),
                }
            } else {
                let update_available = matches!((have, newest), (Some(f), Some(r)) if crate::plans::compat::compare(&r.version, &f.version).is_gt());
                (newest.map(|r| r.version.clone()), update_available, false)
            };
            ProductView {
                id: p.id.clone(),
                name: p.name.clone(),
                description: p.description.clone(),
                localized: p.localized.clone(),
                installed: have.map(|f| f.version.clone()),
                latest,
                update_available,
                apt_managed: external.is_some(),
                apt_from_github,
                notes_url: if apt_from_github { apt_release } else { newest }
                    .and_then(|r| r.notes_url.clone()),
                program: have.and_then(|f| f.path.as_ref()).map(|p| p.display().to_string()),
                size: newest.and_then(|r| install::asset(&item, r)).map(|a| a.size),
                icon: p.icon.clone(),
            }
        })
        .collect()
}

/// One selectable or already installed development archive instance.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionView {
    pub version: String,
    pub installed: bool,
    pub published: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_rust: Option<String>,
}

/// A component's line in the Modify window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentView {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
    pub group: String,
    pub installed: Option<String>,
    /// Installed by the Installer (it can update and remove it).
    pub managed: bool,
    pub latest: Option<String>,
    /// A compatibility floor the installed version does not meet, if any.
    pub required_version: Option<String>,
    pub size: Option<u64>,
    pub versions: Vec<VersionView>,
}

pub fn components(
    catalog: &Catalog,
    installed: &[Found],
    latest: &BTreeMap<String, Release>,
    parallel: &BTreeMap<String, Vec<Release>>,
) -> Vec<ComponentView> {
    catalog
        .components
        .iter()
        .map(|c| {
            let have = installed
                .iter()
                .filter(|f| f.id == c.id)
                .max_by(|a, b| crate::plans::compat::compare(&a.version, &b.version));
            let newest = latest.get(&c.id);
            let item = install::Item::Component {
                id: &c.id,
                source: &c.source,
                parallel_versions: c.parallel_versions,
            };
            ComponentView {
                id: c.id.clone(),
                name: c.name.clone(),
                description: c.description.clone(),
                localized: c.localized.clone(),
                group: c.group.clone(),
                versions: if c.parallel_versions
                    && catalog.rust_children_follow_family(&c.id).is_none()
                {
                    version_views(&c.id, installed, parallel)
                } else {
                    Vec::new()
                },
                installed: have.map(|f| f.version.clone()),
                managed: have.is_some_and(|f| f.managed),
                latest: newest.map(|r| r.version.clone()),
                required_version: c
                    .minimum_version
                    .as_ref()
                    .filter(|minimum| {
                        have.is_some_and(|f| {
                            crate::plans::compat::compare(&f.version, minimum).is_lt()
                        })
                    })
                    .cloned(),
                size: newest
                    .and_then(|r| install::asset(&item, r))
                    .map(|a| a.size),
            }
        })
        .collect()
}

fn version_views(
    id: &str,
    installed: &[Found],
    parallel: &BTreeMap<String, Vec<Release>>,
) -> Vec<VersionView> {
    let mut versions: BTreeMap<String, (bool, bool, Option<String>)> = BTreeMap::new();
    for found in installed.iter().filter(|f| f.id == id) {
        versions.entry(found.version.clone()).or_default().0 = true;
    }
    for release in parallel.get(id).into_iter().flatten() {
        let entry = versions.entry(release.version.clone()).or_default();
        entry.1 = true;
        entry.2 = release.rust_version.clone();
    }
    let mut out: Vec<_> = versions
        .into_iter()
        .map(
            |(version, (installed, published, minimum_rust))| VersionView {
                version,
                installed,
                published,
                minimum_rust,
            },
        )
        .collect();
    out.sort_by(|a, b| crate::plans::compat::compare(&b.version, &a.version));
    out
}

/// What the plan's releases need of each other that the outcome won't have:
/// each release's `yog-release.json`, against the versions there'll be.
pub fn conflicts(
    catalog: &Catalog,
    plan: &crate::plans::engine::Plan,
    installed: &[Found],
) -> Vec<Conflict> {
    let versions = effective_versions(installed, &plan.changes);
    let chosen: Vec<(String, String, Needs)> = plan
        .releases
        .iter()
        .filter(|((id, _), _)| {
            crate::plans::engine::item(catalog, id).is_some() && versions.contains_key(id)
        })
        .filter_map(|((id, _), r)| {
            let manifest = r.asset(RELEASE_MANIFEST)?;
            let needs: Needs = crate::sources::http::get_json(&manifest.url).ok()?;
            Some((id.clone(), r.version.clone(), needs))
        })
        .collect();
    let mut conflicts = plan.compiler_conflicts.clone();
    conflicts.extend(crate::plans::compat::check(&chosen, &versions));
    conflicts
}

/// The newest version remaining after the actual version-scoped changes.
/// Earlier receipts must neither shadow newer ones nor vanish when one is removed.
fn effective_versions(installed: &[Found], changes: &[Change]) -> BTreeMap<String, String> {
    let mut instances: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for found in installed {
        instances
            .entry(found.id.clone())
            .or_default()
            .insert(found.version.clone());
    }
    for change in changes {
        match change {
            Change::Install { id, version } => {
                instances
                    .entry(id.clone())
                    .or_default()
                    .insert(version.clone());
            }
            Change::Update { id, from, to } => {
                let versions = instances.entry(id.clone()).or_default();
                versions.remove(from);
                versions.insert(to.clone());
            }
            Change::Remove { id, version } => {
                if let Some(versions) = instances.get_mut(id) {
                    versions.remove(version);
                }
            }
        }
    }
    instances
        .into_iter()
        .filter_map(|(id, versions)| {
            versions
                .into_iter()
                .max_by(|a, b| crate::plans::compat::compare(a, b))
                .map(|version| (id, version))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incompatible_cli_is_visible_in_component_view() {
        let catalog = Catalog::test_catalog();
        let have = [Found {
            id: "yog.cli".into(),
            version: "0.57.1".into(),
            path: None,
            managed: false,
        }];
        let views = components(&catalog, &have, &BTreeMap::new(), &BTreeMap::new());
        let cli = views.iter().find(|c| c.id == "yog.cli").unwrap();
        assert_eq!(cli.installed.as_deref(), Some("0.57.1"));
        let component = catalog.component("yog.cli").unwrap();
        let required = component.minimum_version.as_deref();
        assert_eq!(cli.required_version.as_deref(), required);
    }

    #[test]
    fn effective_versions_keep_an_older_instance_after_removing_the_newer_one() {
        let installed = [
            Found {
                id: "sdk".into(),
                version: "2.0.0".into(),
                path: None,
                managed: true,
            },
            Found {
                id: "sdk".into(),
                version: "1.0.0".into(),
                path: None,
                managed: true,
            },
        ];
        assert_eq!(
            effective_versions(&installed, &[])
                .get("sdk")
                .map(String::as_str),
            Some("2.0.0")
        );
        let removed = [Change::Remove {
            id: "sdk".into(),
            version: "2.0.0".into(),
        }];
        assert_eq!(
            effective_versions(&installed, &removed)
                .get("sdk")
                .map(String::as_str),
            Some("1.0.0")
        );
    }

    #[test]
    fn the_editor_channels_have_independent_installation_state() {
        let catalog = Catalog::test_catalog();
        let normal = catalog.product("yog.idle").unwrap();
        let preview = catalog.product("yog.idle.nightly").unwrap();
        assert_ne!(normal.program, preview.program);
        assert_eq!(normal.workloads, preview.workloads);
        let crate::sources::catalog::Source::Github {
            channel: Some(policy),
            ..
        } = &preview.source
        else {
            panic!("missing preview channel");
        };
        assert!(!policy.accepts("2.8.0", false));
        assert!(policy.accepts("nightly-20261223-031020", true));
        let installed = [Found {
            id: normal.id.clone(),
            version: "2.8.0".into(),
            path: None,
            managed: true,
        }];
        let cards = products(
            &catalog,
            &installed,
            &BTreeMap::new(),
            &crate::detect::RealSystem,
            &BTreeMap::new(),
        );
        assert_eq!(
            cards
                .iter()
                .find(|p| p.id == normal.id)
                .unwrap()
                .installed
                .as_deref(),
            Some("2.8.0")
        );
        let preview_card = cards.iter().find(|p| p.id == preview.id).unwrap();
        assert!(preview_card.installed.is_none() && preview_card.latest.is_none());
    }

    /// Asks every source of the built-in catalog (network: `cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn every_source_answers() {
        let catalog = Catalog::test_catalog();
        let crate::sources::latest::Latest {
            newest: latest,
            problems,
            news,
            ..
        } = crate::sources::latest::fetch(&catalog);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!news.is_empty());
        for c in &catalog.components {
            assert!(latest.contains_key(&c.id), "{} has no release", c.id);
        }
        let idle = &products(
            &catalog,
            &[],
            &latest,
            &crate::detect::RealSystem,
            &BTreeMap::new(),
        )[0];
        assert!(idle.latest.is_some() && idle.size.is_some(), "{idle:?}");
    }
}
