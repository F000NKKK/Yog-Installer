//! Per-product component selections, committed only after a successful plan.

use crate::machine::detect::Found;
use crate::plans::selection::{Change, Selection};
use crate::sources::catalog::Catalog;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use yog_home::Home;

const FILE: &str = "component-ownership.toml";

/// The selections of installed products. Old installations have no receipt;
/// infer their ownership conservatively rather than removing shared tools.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ownership {
    selections: BTreeMap<String, Selection>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    external: BTreeMap<String, Vec<ExternalBinding>>,
}

/// A detected installed instance the product uses but the Installer does not own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalBinding {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
}

/// A change to record only after the corresponding plan succeeds.
#[derive(Serialize)]
pub struct OwnershipChange {
    pub product: String,
    pub selection: Option<Selection>,
    pub external: Vec<ExternalBinding>,
}

impl Ownership {
    pub fn read(home: &Home) -> Result<Self, String> {
        let path = home.root().join(FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn selection(&self, catalog: &Catalog, product: &str, installed: &[Found]) -> Selection {
        let mut selection = self
            .selections
            .get(product)
            .cloned()
            .unwrap_or_else(|| Selection::of_installed(catalog, product, installed));
        let historical = installed.iter().find(|f| f.id == product).and_then(|f| {
            catalog
                .product(product)?
                .historical_requirements
                .get(&f.version)
        });
        // Legacy selections predate pins: conservatively claim every compatible installed
        // instance of a selected parallel component until the user chooses.
        for id in selection.components(catalog) {
            if catalog.component(&id).is_some_and(|c| c.parallel_versions)
                && !selection.versions.contains_key(&id)
            {
                let versions: BTreeSet<_> = installed
                    .iter()
                    .filter(|f| {
                        f.id == id
                            && historical.and_then(|n| n.requires.get(&id)).is_none_or(
                                |requirement| crate::plans::compat::meets(&f.version, requirement),
                            )
                    })
                    .map(|f| f.version.clone())
                    .collect();
                if !versions.is_empty() {
                    selection.versions.insert(id, versions);
                }
            }
        }
        selection
    }

    /// Components the selected product may give up: it must own them, and no
    /// other installed product may still own them. Unknown legacy selections
    /// conservatively protect every component already present.
    pub fn removable(
        &self,
        catalog: &Catalog,
        product: &str,
        installed: &[Found],
    ) -> BTreeSet<String> {
        if !installed.iter().any(|f| f.id == product) {
            return BTreeSet::new();
        }
        let mut own = self
            .selection(catalog, product, installed)
            .components(catalog);
        for other in installed
            .iter()
            .filter(|f| f.id != product && catalog.product(&f.id).is_some())
        {
            let needed = self
                .selection(catalog, &other.id, installed)
                .components(catalog);
            own.retain(|id| !needed.contains(id));
        }
        own
    }

    /// Previously owned parallel instances not needed by any other product.
    pub fn removable_instances(
        &self,
        catalog: &Catalog,
        product: &str,
        installed: &[Found],
    ) -> BTreeSet<(String, String)> {
        if !installed.iter().any(|f| f.id == product) {
            return BTreeSet::new();
        }
        let own = self.selection(catalog, product, installed);
        let mut instances: BTreeSet<_> = own
            .versions
            .into_iter()
            .flat_map(|(id, versions)| versions.into_iter().map(move |v| (id.clone(), v)))
            .collect();
        instances.retain(|(id, version)| {
            !self.claimed_by(catalog, installed, id, version, Some(product))
        });
        instances
    }

    /// Recheck claims after profile commit, including recorded offline products.
    pub(crate) fn claimed(
        &self,
        catalog: &Catalog,
        installed: &[Found],
        id: &str,
        version: &str,
    ) -> bool {
        self.claimed_by(catalog, installed, id, version, None)
    }

    fn claimed_by(
        &self,
        catalog: &Catalog,
        installed: &[Found],
        id: &str,
        version: &str,
        except: Option<&str>,
    ) -> bool {
        let profiles: BTreeSet<&str> = self
            .selections
            .keys()
            .map(String::as_str)
            .chain(
                installed
                    .iter()
                    .filter(|found| catalog.product(&found.id).is_some())
                    .map(|found| found.id.as_str()),
            )
            .collect();
        profiles.into_iter().any(|product| {
            if Some(product) == except {
                return false;
            }
            let selection = self.selection(catalog, product, installed);
            selection
                .versions
                .get(id)
                .is_some_and(|pins| pins.contains(version))
                || (!selection.versions.contains_key(id)
                    && selection.components(catalog).contains(id))
                || self
                    .recorded_external(product)
                    .iter()
                    .any(|binding| binding.id == id && binding.version == version)
        })
    }

    /// Recorded selections only: lifecycle control must not guess ownership.
    pub(crate) fn recorded(&self, product: &str) -> Option<&Selection> {
        self.selections.get(product)
    }

    pub(crate) fn recorded_external(&self, product: &str) -> &[ExternalBinding] {
        self.external
            .get(product)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn needs_commit(&self, product: &str, selection: &Selection) -> bool {
        self.selections.get(product) != Some(selection)
    }

    pub fn external_changed(&self, product: &str, external: &[ExternalBinding]) -> bool {
        self.external
            .get(product)
            .map(Vec::as_slice)
            .unwrap_or_default()
            != external
    }

    /// The physical locations discovered on the machine, never paths provided
    /// by the UI. A pin without an external path is resolved from managed
    /// receipts or, in the case of Rustup, the exact channel.
    pub fn external_bindings(selection: &Selection, installed: &[Found]) -> Vec<ExternalBinding> {
        let mut bindings = BTreeMap::new();
        for found in installed.iter().filter(|f| !f.managed) {
            if !selection
                .versions
                .get(&found.id)
                .is_some_and(|versions| versions.contains(&found.version))
            {
                continue;
            }
            if let Some(path) = found.path.as_ref().filter(|p| p.is_absolute()) {
                let key = (found.id.clone(), found.version.clone());
                let binding = ExternalBinding {
                    id: found.id.clone(),
                    version: found.version.clone(),
                    path: path.clone(),
                };
                bindings.entry(key).or_insert(binding);
            }
        }
        bindings.into_values().collect()
    }

    /// Never remove a component solely because another product is modified.
    pub fn protect(changes: &mut Vec<Change>, removable: &BTreeSet<String>) {
        changes.retain(
            |change| !matches!(change, Change::Remove { id, .. } if !removable.contains(id)),
        );
    }

    /// Persist a selection atomically, retaining other products' selections.
    pub fn commit(home: &Home, change: &OwnershipChange) -> Result<(), String> {
        let mut current = Self::read(home)?;
        match &change.selection {
            Some(selection) => {
                current
                    .selections
                    .insert(change.product.clone(), selection.clone());
            }
            None => {
                current.selections.remove(&change.product);
            }
        }
        if change.selection.is_some() && !change.external.is_empty() {
            current
                .external
                .insert(change.product.clone(), change.external.clone());
        } else {
            current.external.remove(&change.product);
        }
        std::fs::create_dir_all(home.root()).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(home.root()).map_err(|e| e.to_string())?;
        let text = toml::to_string(&current).map_err(|e| e.to_string())?;
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist(home.root().join(FILE))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str) -> Found {
        Found {
            id: id.into(),
            version: "1.0.0".into(),
            path: None,
            managed: true,
        }
    }

    #[test]
    fn legacy_products_protect_shared_components_until_their_selections_are_known() {
        let mut catalog = Catalog::test_catalog();
        let mut other = catalog.products[0].clone();
        other.id = "another.editor".into();
        catalog.products.push(other);
        let installed = [
            found("yog.idle"),
            found("another.editor"),
            found("rust.toolchain"),
            found("zig"),
        ];
        let ownership = Ownership::default();
        assert!(
            ownership
                .removable(&catalog, "yog.idle", &installed)
                .is_empty()
        );
        assert!(
            ownership
                .removable(&catalog, "not.installed", &installed)
                .is_empty()
        );
    }

    #[test]
    fn only_the_last_owner_can_release_a_component_and_receipts_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().to_path_buf());
        let mut catalog = Catalog::test_catalog();
        let mut other = catalog.products[0].clone();
        other.id = "another.editor".into();
        catalog.products.push(other);
        let installed = [
            found("yog.idle"),
            found("another.editor"),
            found("rust.toolchain"),
            found("zig"),
        ];
        let first = Selection {
            checked: ["rust.toolchain".into(), "zig".into()].into(),
            ..Default::default()
        };
        let second = Selection {
            checked: ["rust.toolchain".into()].into(),
            ..Default::default()
        };
        for (product, selection) in [("yog.idle", first.clone()), ("another.editor", second)] {
            Ownership::commit(
                &home,
                &OwnershipChange {
                    product: product.into(),
                    selection: Some(selection),
                    external: Vec::new(),
                },
            )
            .unwrap();
        }
        let read = Ownership::read(&home).unwrap();
        assert_eq!(read.selection(&catalog, "yog.idle", &installed), first);
        let removable = read.removable(&catalog, "yog.idle", &installed);
        assert_eq!(removable, ["zig".into()].into());
        let mut changes = vec![
            Change::Remove {
                id: "rust.toolchain".into(),
                version: "1.0.0".into(),
            },
            Change::Remove {
                id: "zig".into(),
                version: "1.0.0".into(),
            },
        ];
        Ownership::protect(&mut changes, &removable);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].id(), "zig");
        Ownership::commit(
            &home,
            &OwnershipChange {
                product: "another.editor".into(),
                selection: None,
                external: Vec::new(),
            },
        )
        .unwrap();
        let remaining = [found("yog.idle"), found("rust.toolchain"), found("zig")];
        assert!(
            Ownership::read(&home)
                .unwrap()
                .removable(&catalog, "yog.idle", &remaining)
                .contains("rust.toolchain")
        );
        std::fs::write(home.root().join(FILE), "invalid").unwrap();
        assert!(Ownership::read(&home).is_err());
    }
}
