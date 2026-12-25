//! What the window shows: the products and their state, and for the Modify
//! window every workload and component with what's installed and newest.

use crate::install;
use crate::machine::apt;
use crate::machine::detect::{Found, System};
use crate::plans::compat::{Conflict, Needs, RELEASE_MANIFEST, ReleaseManifest};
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
    pub archive_issue: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_issue: Option<String>,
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
                archive_required_files: &c.archive_required_files,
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
                    version_views(c, installed, parallel)
                } else {
                    Vec::new()
                },
                installed: have.map(|f| f.version.clone()),
                managed: have.is_some_and(|f| f.managed),
                archive_issue: have.and_then(|f| c.archive_issue(f)),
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
    component: &crate::catalog::Component,
    installed: &[Found],
    parallel: &BTreeMap<String, Vec<Release>>,
) -> Vec<VersionView> {
    let id = &component.id;
    let mut versions: BTreeMap<String, VersionView> = BTreeMap::new();
    let empty = |version: &str| VersionView {
        version: version.into(),
        installed: false,
        published: false,
        minimum_rust: None,
        archive_issue: None,
    };
    for found in installed.iter().filter(|f| &f.id == id) {
        let entry = versions
            .entry(found.version.clone())
            .or_insert_with(|| empty(&found.version));
        entry.installed = true;
        entry.archive_issue = component.archive_issue(found);
    }
    for release in parallel.get(id).into_iter().flatten() {
        let entry = versions
            .entry(release.version.clone())
            .or_insert_with(|| empty(&release.version));
        entry.published = true;
        entry.minimum_rust = release.rust_version.clone();
    }
    let mut out: Vec<_> = versions.into_values().collect();
    out.sort_by(|a, b| crate::plans::compat::compare(&b.version, &a.version));
    out
}

/// What the bound releases require of the selected product's runtime profile.
/// Published metadata that cannot be read is not permission to proceed.
pub fn conflicts(
    catalog: &Catalog,
    plan: &crate::plans::engine::Plan,
    installed: &[Found],
) -> Result<Vec<Conflict>, String> {
    conflicts_with(catalog, plan, installed, read_release_manifest)
}

pub(crate) fn read_release_manifest(
    repo: &str,
    asset: &crate::sources::releases::Asset,
) -> Result<ReleaseManifest, String> {
    let text = crate::sources::registry::verified_asset(repo, asset)
        .map_err(|e| format!("Could not read release compatibility metadata: {e}"))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("Could not read release compatibility metadata: {e}"))
}

pub(crate) fn conflicts_with(
    catalog: &Catalog,
    plan: &crate::plans::engine::Plan,
    installed: &[Found],
    mut read: impl FnMut(&str, &crate::sources::releases::Asset) -> Result<ReleaseManifest, String>,
) -> Result<Vec<Conflict>, String> {
    if let Some(issue) = plan.archive_issues.first() {
        return Err(issue.clone());
    }
    let legacy;
    let (versions, releases) = if let Some(versions) = &plan.profile_versions {
        (versions, &plan.compatibility_releases)
    } else {
        legacy = effective_versions(installed, &plan.changes);
        (&legacy, &plan.releases)
    };
    let mut chosen: BTreeMap<(String, String), Needs> = BTreeMap::new();
    // Historical owner constraints still apply if a retained release predates
    // manifests or its metadata is no longer listed by the provider.
    for (id, version) in versions {
        if let Some(needs) = catalog
            .product(id)
            .and_then(|p| p.historical_requirements.get(version))
        {
            chosen.insert((id.clone(), version.clone()), needs.clone());
        }
    }
    for ((id, _), release) in releases {
        let Some(item) = crate::plans::engine::item(catalog, id) else {
            continue;
        };
        if versions.get(id) != Some(&release.version)
            || catalog
                .component(id)
                .is_some_and(|component| component.version_scoped_requirements)
        {
            continue;
        }
        if let Some(manifest) = release.asset(RELEASE_MANIFEST) {
            let (crate::sources::catalog::Source::Github { repo, .. }
            | crate::sources::catalog::Source::Git { repo }) = item.source()
            else {
                return Err("Release compatibility metadata has no repository origin.".into());
            };
            chosen
                .entry((id.clone(), release.version.clone()))
                .or_default()
                .refine(&read(repo, manifest)?.needs(id));
        }
    }
    let mut conflicts = plan.compiler_conflicts.clone();
    let chosen: Vec<_> = chosen
        .into_iter()
        .map(|((id, version), needs)| (id, version, needs))
        .collect();
    conflicts.extend(crate::plans::compat::check(&chosen, versions));
    conflicts.extend(super::compat::check_support(
        catalog,
        &chosen,
        versions,
        plan.profile_instances.as_ref(),
    ));
    conflicts.extend(super::version_scoped::conflicts(catalog, plan, read)?);
    Ok(conflicts)
}

/// Predict physical instances after the actual version-scoped changes.
fn effective_instances(
    installed: &[Found],
    changes: &[Change],
) -> BTreeMap<String, std::collections::BTreeSet<String>> {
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
}

fn newest_instances(
    instances: BTreeMap<String, std::collections::BTreeSet<String>>,
) -> BTreeMap<String, String> {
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

/// Legacy callers without a product profile use the actual global inventory.
fn effective_versions(installed: &[Found], changes: &[Change]) -> BTreeMap<String, String> {
    newest_instances(effective_instances(installed, changes))
}

/// Attach known metadata for the exact active version of every scoped entry.
pub fn bind_profile(
    plan: &mut crate::plans::engine::Plan,
    versions: BTreeMap<String, String>,
    newest: &BTreeMap<String, Release>,
    available: &BTreeMap<String, Vec<Release>>,
) {
    for (id, version) in &versions {
        let key = (id.clone(), version.clone());
        let release = plan
            .releases
            .get(&key)
            .or_else(|| newest.get(id).filter(|r| r.version == *version))
            .or_else(|| {
                available
                    .get(id)
                    .and_then(|list| list.iter().find(|r| r.version == *version))
            });
        if let Some(release) = release {
            plan.compatibility_releases.insert(key, release.clone());
        }
    }
    plan.profile_versions = Some(versions);
}

/// Resolve the same selected newest instance that the runtime profile will use.
pub fn scope_versions(
    catalog: &Catalog,
    product: &str,
    selection: &crate::plans::selection::Selection,
    installed: &[Found],
    changes: &[Change],
) -> BTreeMap<String, String> {
    newest_instances(scope_instances(
        catalog, product, selection, installed, changes,
    ))
}

pub(crate) fn scope_instances(
    catalog: &Catalog,
    product: &str,
    selection: &crate::plans::selection::Selection,
    installed: &[Found],
    changes: &[Change],
) -> BTreeMap<String, std::collections::BTreeSet<String>> {
    let wanted = selection.components(catalog);
    let mut instances = effective_instances(installed, changes);
    instances.retain(|id, versions| {
        if id != product && !wanted.contains(id) {
            return false;
        }
        if let Some(pins) = selection.versions.get(id) {
            versions.retain(|v| pins.contains(v));
        }
        !versions.is_empty()
    });
    instances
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
    fn compatibility_follows_the_selected_runtime_not_another_channels_installation() {
        use crate::plans::ownership::{Ownership, OwnershipChange};
        use crate::plans::selection::Selection;
        use crate::plans::versioned::Planning;
        use crate::sources::releases::Asset;
        let catalog = Catalog::test_catalog();
        let found = |id: &str, version: &str| Found {
            id: id.into(),
            version: version.into(),
            path: None,
            managed: true,
        };
        let installed = [
            Found {
                managed: false,
                ..found("yog.idle", "2.8.0")
            },
            found("yog.idle.nightly", "nightly-20261223-000000"),
            found("yog.sdk.loader", "0.7.0"),
            found("yog.sdk.loader", "0.8.0"),
            found("rust.toolchain", "1.100.0"),
            found("yog.cli", "0.59.0"),
        ];
        let mut editor = Release::bare("2.8.0");
        editor.assets.push(Asset {
            name: RELEASE_MANIFEST.into(),
            url: "offline://manifest".into(),
            size: 0,
            sha256: None,
        });
        let newest = [("yog.idle".into(), Release::bare("2.9.0"))].into();
        let parallel = [
            ("yog.idle".into(), vec![editor]),
            (
                "yog.sdk.loader".into(),
                vec![Release::bare("0.7.0"), Release::bare("0.8.0")],
            ),
        ]
        .into();
        let mut old = Selection {
            checked: ["yog.sdk.loader".into()].into(),
            versions: [("yog.sdk.loader".into(), ["0.7.0".into()].into())].into(),
            ..Default::default()
        };
        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        Ownership::commit(
            &home,
            &OwnershipChange {
                product: "yog.idle".into(),
                selection: Some(old.clone()),
                external: Vec::new(),
            },
        )
        .unwrap();
        let ownership = Ownership::read(&home).unwrap();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &ownership,
        };
        let plan = planning.build("yog.idle", &old).unwrap();
        assert!(plan.ownership.is_none()); // even a selection with unchanged receipt must be checked
        assert!(plan.changes.is_empty());
        let versions = plan.profile_versions.as_ref().unwrap();
        assert_eq!(versions["yog.sdk.loader"], "0.7.0");
        assert!(!versions.contains_key("yog.idle.nightly"));
        assert!(!versions.contains_key("yog.cli")); // not selected, even though installed
        let needs = ReleaseManifest {
            requires: [("yog.sdk.loader".into(), ">=0.8.0".into())].into(),
            ..Default::default()
        };
        let conflicts =
            conflicts_with(&catalog, &plan, &installed, |_, _| Ok(needs.clone())).unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].found.as_deref(), Some("0.7.0"));
        let err = conflicts_with(&catalog, &plan, &installed, |_, _| {
            Err("invalid metadata".into())
        })
        .unwrap_err();
        assert_eq!(err, "invalid metadata");
        let ctx = crate::install::Context {
            home: &home,
            cancel: &crate::plans::progress::Cancel::default(),
            sink: &|_: crate::plans::progress::Event| {},
            cargo_bin: temp.path().join("bin"),
        };
        // A direct apply cannot silently ignore the unreadable manifest.
        assert!(
            crate::plans::engine::apply(
                &catalog,
                &plan,
                crate::plans::engine::Mode::default(),
                false,
                &ctx
            )
            .is_err()
        );
        assert_eq!(Ownership::read(&home).unwrap(), ownership);
        assert!(!home.components_file().exists());
        old.versions.insert(
            "yog.sdk.loader".into(),
            ["0.7.0".into(), "0.8.0".into()].into(),
        );
        let updated = planning.build("yog.idle", &old).unwrap();
        assert!(
            conflicts_with(&catalog, &updated, &installed, |_, _| Ok(needs.clone()))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn apt_update_checks_exact_candidate_with_own_profile() {
        use crate::plans::ownership::{Ownership, OwnershipChange};
        use crate::plans::selection::Selection;
        use crate::plans::versioned::Planning;
        use crate::sources::releases::Asset;
        let catalog = Catalog::test_catalog();
        let found = |id: &str, version: &str| Found {
            id: id.into(),
            version: version.into(),
            path: None,
            managed: false,
        };
        let installed = [
            found("yog.idle", "2.8.0"),
            found("yog.sdk.loader", "0.7.0"),
            found("yog.sdk.loader", "0.8.0"),
        ];
        let mut candidate = Release::bare("2.9.0");
        candidate.assets.push(Asset {
            name: RELEASE_MANIFEST.into(),
            url: "offline://manifest".into(),
            size: 0,
            sha256: None,
        });
        let newest = [("yog.idle".into(), Release::bare("3.0.0"))].into();
        let parallel = [("yog.idle".into(), vec![candidate])].into();
        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        Ownership::commit(
            &home,
            &OwnershipChange {
                product: "yog.idle".into(),
                selection: Some(Selection {
                    checked: ["yog.sdk.loader".into()].into(),
                    versions: [("yog.sdk.loader".into(), ["0.7.0".into()].into())].into(),
                    ..Default::default()
                }),
                external: Vec::new(),
            },
        )
        .unwrap();
        let ownership = Ownership::read(&home).unwrap();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &ownership,
        };
        let plan = planning.apt_upgrade("yog.idle", "2.8.0", "2.9.0");
        assert_eq!(plan.profile_versions.as_ref().unwrap()["yog.idle"], "2.9.0");
        assert_eq!(
            plan.profile_versions.as_ref().unwrap()["yog.sdk.loader"],
            "0.7.0"
        );
        assert!(plan.ownership.is_none());
        let needs = ReleaseManifest {
            requires: [("yog.sdk.loader".into(), ">=0.8.0".into())].into(),
            ..Default::default()
        };
        let conflicts =
            conflicts_with(&catalog, &plan, &installed, |_, _| Ok(needs.clone())).unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].found.as_deref(), Some("0.7.0"));
        // External Debian revisions are not a GitHub version.
        let external = planning.apt_upgrade("yog.idle", "2.8.0", "2.9.0-1");
        assert!(external.compatibility_releases.is_empty());
        assert!(
            conflicts_with(&catalog, &external, &installed, |_, _| panic!(
                "unrelated metadata"
            ))
            .unwrap()
            .is_empty()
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
