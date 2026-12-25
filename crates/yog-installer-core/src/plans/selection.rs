//! What's chosen in the Modify window — workloads, their recommended and
//! optional parts, individual components — and what installing it changes.

use crate::machine::detect::Found;
use crate::sources::catalog::Catalog;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Update reconciles the installed product's selections against its target
/// release; Modify preserves the explicit choices made in the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, yog_data::Schema)]
#[serde(rename_all = "camelCase")]
pub enum Intent {
    #[default]
    Modify,
    Update,
}

/// The Modify window's checkboxes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, yog_data::Schema)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub workloads: BTreeSet<String>,
    /// A workload's recommended components left unchecked.
    pub unchecked: BTreeSet<String>,
    /// A workload's optional components checked, and individual components.
    pub checked: BTreeSet<String>,
    /// Independently selected archive versions, per component.
    #[serde(default)]
    #[data(default)]
    pub versions: BTreeMap<String, BTreeSet<String>>,
    /// Pins brought by selected bundles, rather than chosen independently.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[data(default)]
    pub derived_versions: BTreeMap<String, BTreeSet<String>>,
    /// Versions chosen automatically when an optional component was selected
    /// without an exact version. Old receipts lack this provenance and their
    /// pins are intentionally treated as explicit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[data(default)]
    pub automatic_versions: BTreeMap<String, BTreeSet<String>>,
    /// Components selected only because a previous product release required them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    #[data(default)]
    pub derived_components: BTreeSet<String>,
}

impl Selection {
    /// Record the initial version choice without conflating optional defaults
    /// with exact dependency pins that must remain locked in Modify.
    pub(super) fn record_automatic_versions(&mut self, id: &str) {
        if let Some(versions) = self.versions.get(id).cloned() {
            self.automatic_versions.insert(id.into(), versions);
        }
    }

    pub(super) fn record_derived_versions(&mut self, id: &str) {
        if let Some(versions) = self.versions.get(id).cloned() {
            self.derived_versions.insert(id.into(), versions);
        }
    }

    /// Keep provenance only for versions that are still present in the profile.
    pub(super) fn prune_automatic_versions(&mut self) {
        self.automatic_versions.retain(|id, versions| {
            if let Some(selected) = self.versions.get(id) {
                versions.retain(|version| selected.contains(version));
            } else {
                versions.clear();
            }
            !versions.is_empty()
        });
    }

    /// What's installed, as checkboxes: a workload is checked when all it
    /// requires is there; every other installed component is checked.
    pub fn of_installed(catalog: &Catalog, product: &str, installed: &[Found]) -> Self {
        let has = |id: &String| installed.iter().any(|f| &f.id == id);
        let mut s = Self::default();
        if let Some(p) = catalog.product(product) {
            for w in p.workloads.iter().filter_map(|w| catalog.workload(w)) {
                if w.required.iter().all(has) {
                    s.workloads.insert(w.id.clone());
                    s.unchecked
                        .extend(w.recommended.iter().filter(|c| !has(c)).cloned());
                }
            }
        }
        // Only the catalog's components: what else is installed — products,
        // the Installer itself — isn't a checkbox.
        let covered = s.components(catalog);
        s.checked.extend(
            installed
                .iter()
                .map(|f| f.id.clone())
                .filter(|id| catalog.component(id).is_some() && !covered.contains(id)),
        );
        s
    }

    /// Every component it makes: the workloads' required and still-checked
    /// recommended ones, the checked ones, and all they require.
    pub fn components(&self, catalog: &Catalog) -> BTreeSet<String> {
        self.reasons(catalog).into_keys().collect()
    }

    /// Each component it makes, and why — what decides whether its checkbox
    /// can be cleared (a workload's required one and a requirement can't).
    pub fn reasons(&self, catalog: &Catalog) -> BTreeMap<String, Why> {
        let mut out = BTreeMap::new();
        let workloads: Vec<_> = self
            .workloads
            .iter()
            .filter_map(|w| catalog.workload(w))
            .collect();
        for w in &workloads {
            for c in &w.required {
                out.entry(c.clone()).or_insert_with(|| Why::Required {
                    workload: w.id.clone(),
                });
            }
        }
        for c in &self.checked {
            out.entry(c.clone()).or_insert(Why::Chosen);
        }
        for w in &workloads {
            for c in w
                .recommended
                .iter()
                .filter(|c| !self.unchecked.contains(*c))
            {
                out.entry(c.clone()).or_insert_with(|| Why::Recommended {
                    workload: w.id.clone(),
                });
            }
        }
        let mut todo: Vec<String> = out.keys().cloned().collect();
        while let Some(id) = todo.pop() {
            for r in catalog
                .component(&id)
                .map(|c| c.requires.clone())
                .unwrap_or_default()
            {
                if !out.contains_key(&r) {
                    out.insert(
                        r.clone(),
                        Why::RequiredBy {
                            component: id.clone(),
                        },
                    );
                    todo.push(r);
                }
            }
        }
        out
    }
}

/// Why a component is in a selection.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Why {
    Required {
        workload: String,
    },
    Recommended {
        workload: String,
    },
    /// Checked by itself (an individual component, a workload's optional one).
    Chosen,
    RequiredBy {
        component: String,
    },
}

/// One thing a plan does.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Install {
        id: String,
        version: String,
    },
    Update {
        id: String,
        from: String,
        to: String,
    },
    Remove {
        id: String,
        version: String,
    },
}

impl Change {
    pub fn version(&self) -> &str {
        match self {
            Change::Install { version, .. } | Change::Remove { version, .. } => version,
            Change::Update { to, .. } => to,
        }
    }

    pub fn key(&self) -> (String, String) {
        (self.id().to_string(), self.version().to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Change::Install { id, .. } | Change::Update { id, .. } | Change::Remove { id, .. } => {
                id
            }
        }
    }
}

/// What makes `wanted` installed at `latest` (id → its newest version):
/// installs and updates, what a component requires first; then removals of
/// components the Installer put there and aren't wanted (what was there
/// before it stays, and products go only when uninstalled).
pub fn changes(
    catalog: &Catalog,
    wanted: &BTreeSet<String>,
    installed: &[Found],
    latest: &BTreeMap<String, String>,
) -> Vec<Change> {
    let mut out = Vec::new();
    for id in in_order(catalog, wanted) {
        let Some(to) = latest.get(&id) else { continue };
        let current = installed
            .iter()
            .filter(|f| f.id == id)
            .max_by(|a, b| crate::plans::compat::compare(&a.version, &b.version));
        match current {
            None => out.push(Change::Install {
                id,
                version: to.clone(),
            }),
            Some(f)
                if requires_upgrade(catalog, &id, f, to)
                    && catalog.component(&id).is_some_and(|c| c.parallel_versions) =>
            {
                out.push(Change::Install {
                    id,
                    version: to.clone(),
                })
            }
            Some(f) if requires_upgrade(catalog, &id, f, to) => out.push(Change::Update {
                id,
                from: f.version.clone(),
                to: to.clone(),
            }),
            Some(_) => {}
        }
    }
    for f in installed
        .iter()
        // Products go only when uninstalled, never as a side effect of a modify.
        .filter(|f| f.managed && !wanted.contains(&f.id) && catalog.component(&f.id).is_some())
    {
        out.push(Change::Remove {
            id: f.id.clone(),
            version: f.version.clone(),
        });
    }
    out
}

/// External installations are normally left alone. Selecting a component
/// whose declared compatibility floor isn't met is an explicit upgrade
/// request in the Modify plan, not an unconditional takeover of all tools.
fn requires_upgrade(catalog: &Catalog, id: &str, found: &Found, to: &str) -> bool {
    use crate::plans::compat::compare;
    if !compare(to, &found.version).is_gt() {
        return false;
    }
    found.managed
        || catalog
            .component(id)
            .and_then(|c| c.minimum_version.as_deref())
            .is_some_and(|minimum| {
                compare(&found.version, minimum).is_lt() && compare(to, minimum).is_ge()
            })
}

/// `ids` with every component after the ones it requires.
pub(crate) fn in_order(catalog: &Catalog, ids: &BTreeSet<String>) -> Vec<String> {
    fn visit(catalog: &Catalog, id: &str, ids: &BTreeSet<String>, out: &mut Vec<String>) {
        if out.iter().any(|o| o == id) || !ids.contains(id) {
            return;
        }
        for r in catalog
            .component(id)
            .map(|c| c.requires.clone())
            .unwrap_or_default()
        {
            visit(catalog, &r, ids, out);
        }
        out.push(id.to_string());
    }
    let mut out = Vec::new();
    for id in ids {
        visit(catalog, id, ids, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use yog_home::components::id::INSTALLER;

    fn found(id: &str, version: &str, managed: bool) -> Found {
        Found {
            id: id.into(),
            version: version.into(),
            path: None,
            managed,
        }
    }

    #[test]
    fn selections_saved_before_version_pins_can_still_be_read() {
        #[derive(yog_data::Schema)]
        struct LegacySelection {
            workloads: BTreeSet<String>,
            unchecked: BTreeSet<String>,
            checked: BTreeSet<String>,
        }
        let old = LegacySelection {
            workloads: BTreeSet::new(),
            unchecked: BTreeSet::new(),
            checked: ["yog.sdk.loader".into()].into(),
        };
        let decoded: Selection = yog_data::read_bytes(&yog_data::to_bytes(&old)).unwrap();
        assert_eq!(decoded.checked, old.checked);
        assert!(decoded.versions.is_empty());
        assert!(decoded.automatic_versions.is_empty());
        let from_toml: Selection =
            toml::from_str("workloads = []\nunchecked = []\nchecked = [\"yog.sdk.loader\"]\n")
                .unwrap();
        assert_eq!(from_toml.checked, old.checked);
        assert!(from_toml.versions.is_empty());
        assert!(from_toml.automatic_versions.is_empty());
    }

    #[test]
    fn prior_versioned_selections_preserve_exact_pins_without_inventing_automatic_provenance() {
        #[derive(yog_data::Schema)]
        struct PriorSelection {
            workloads: BTreeSet<String>,
            unchecked: BTreeSet<String>,
            checked: BTreeSet<String>,
            versions: BTreeMap<String, BTreeSet<String>>,
            derived_versions: BTreeMap<String, BTreeSet<String>>,
            derived_components: BTreeSet<String>,
        }
        let old = PriorSelection {
            workloads: BTreeSet::new(),
            unchecked: BTreeSet::new(),
            checked: ["sdk".into()].into(),
            versions: [("sdk".into(), ["0.7.0-beta.10".into()].into())].into(),
            derived_versions: [("tool".into(), ["0.1.0".into()].into())].into(),
            derived_components: ["tool".into()].into(),
        };
        let decoded: Selection = yog_data::read_bytes(&yog_data::to_bytes(&old)).unwrap();
        assert_eq!(decoded.versions, old.versions);
        assert_eq!(decoded.derived_versions, old.derived_versions);
        assert_eq!(decoded.derived_components, old.derived_components);
        assert!(decoded.automatic_versions.is_empty());
    }

    #[test]
    fn a_workload_brings_its_parts_and_what_they_require() {
        let catalog = Catalog::test_catalog();
        let mut s = Selection::default();
        s.workloads.insert("yog.workload.mods".into());
        s.unchecked.insert("yog.sdk.loader".into());
        let all = s.components(&catalog);
        assert!(
            all.contains("yog.cli")
                && all.contains("rust.targets")
                && all.contains("yog.jdk.21")
                && all.contains("rust.analyzer")
                && all.contains("rust.src")
        );
        assert!(!all.contains("yog.sdk.loader") && !all.contains("yog.jdk.17"));
    }

    #[test]
    fn changes_install_requirements_first_and_keep_the_systems() {
        let catalog = Catalog::test_catalog();
        let wanted: BTreeSet<String> = ["yog.cli".into(), "rust.toolchain".into()].into();
        let latest: BTreeMap<String, String> = [
            ("yog.cli".into(), "0.47.1".into()),
            ("rust.toolchain".into(), "1.99".into()),
        ]
        .into();
        let none = changes(&catalog, &wanted, &[], &latest);
        assert_eq!(
            none.iter().map(Change::id).collect::<Vec<_>>(),
            ["rust.toolchain", "yog.cli"]
        );

        let installed = [
            found("rust.toolchain", "1.99", false),
            found("yog.cli", "0.47.0", true),
            found("yog.jdk.17", "17.0.13", true),
            found("zig", "0.13.0", false),
        ];
        let c = changes(&catalog, &wanted, &installed, &latest);
        assert_eq!(
            c,
            [
                Change::Update {
                    id: "yog.cli".into(),
                    from: "0.47.0".into(),
                    to: "0.47.1".into()
                },
                Change::Remove {
                    id: "yog.jdk.17".into(),
                    version: "17.0.13".into()
                },
            ]
        );
    }

    #[test]
    fn parallel_archive_updates_install_without_replacing_an_existing_version() {
        let mut catalog = Catalog::test_catalog();
        let sdk = catalog
            .components
            .iter_mut()
            .find(|c| c.id == "yog.sdk.loader")
            .unwrap();
        sdk.parallel_versions = true;
        let wanted = [sdk.id.clone()].into();
        let latest = [(sdk.id.clone(), "0.7.0".into())].into();
        let installed = [found("yog.sdk.loader", "0.6.0", true)];
        assert_eq!(
            changes(&catalog, &wanted, &installed, &latest),
            [Change::Install {
                id: "yog.sdk.loader".into(),
                version: "0.7.0".into()
            }]
        );
        let installed = [
            found("yog.sdk.loader", "0.6.0", true),
            found("yog.sdk.loader", "0.7.0", true),
        ];
        assert!(changes(&catalog, &wanted, &installed, &latest).is_empty());
    }

    #[test]
    fn selected_incompatible_external_cli_is_upgraded() {
        let catalog = Catalog::test_catalog();
        let wanted = ["yog.cli".into(), "rust.toolchain".into()].into();
        let component = catalog.component("yog.cli").unwrap();
        let minimum = component.minimum_version.as_deref().unwrap();
        let latest = [
            ("yog.cli".into(), minimum.into()),
            ("rust.toolchain".into(), "1.100.0".into()),
        ]
        .into();
        for old in ["0.57.1", "0.58.1"] {
            let installed = [
                found("yog.cli", old, false),
                found("rust.toolchain", "1.100.0", false),
            ];
            assert_eq!(
                changes(&catalog, &wanted, &installed, &latest),
                [Change::Update {
                    id: "yog.cli".into(),
                    from: old.into(),
                    to: minimum.into()
                }]
            );
        }
        let installed = [
            found("yog.cli", minimum, false),
            found("rust.toolchain", "1.100.0", false),
        ];
        assert!(changes(&catalog, &wanted, &installed, &latest).is_empty());
    }

    #[test]
    fn an_external_cli_is_not_upgraded_to_an_incompatible_registry_version() {
        let catalog = Catalog::test_catalog();
        let wanted = ["yog.cli".into(), "rust.toolchain".into()].into();
        let latest = [
            ("yog.cli".into(), "0.58.1".into()),
            ("rust.toolchain".into(), "1.100.0".into()),
        ]
        .into();
        let installed = [
            found("yog.cli", "0.57.1", false),
            found("rust.toolchain", "1.100.0", false),
        ];
        assert!(changes(&catalog, &wanted, &installed, &latest).is_empty());
    }

    #[test]
    fn the_installed_read_back_as_checkboxes() {
        let catalog = Catalog::test_catalog();
        let installed = [
            found("yog.cli", "0.47.1", false),
            found("rust.toolchain", "1.100.0", false),
            found("rust.analyzer", "1.100.0", false),
            found("rust.src", "1.100.0", false),
            found("yog.jdk.17", "17", true),
        ];
        let s = Selection::of_installed(&catalog, "yog.idle", &installed);
        assert!(s.workloads.contains("yog.workload.mods"));
        assert!(s.unchecked.contains("rust.targets"));
        assert!(s.checked.contains("yog.jdk.17"));
    }

    #[test]
    fn what_isnt_a_component_isnt_a_checkbox() {
        let catalog = Catalog::test_catalog();
        let installed = [
            found(INSTALLER, "1.1.1", false),
            found("yog.idle", "2.0.2", false),
        ];
        let s = Selection::of_installed(&catalog, "yog.idle", &installed);
        assert!(!s.checked.contains(INSTALLER));
        assert!(!s.checked.contains("yog.idle"));
    }
}
