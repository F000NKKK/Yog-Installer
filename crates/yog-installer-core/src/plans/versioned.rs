//! Resolve a product's selected component instances against actual release data.

use crate::machine::detect::Found;
use crate::plans::engine::Plan;
use crate::plans::ownership::{Ownership, OwnershipChange};
use crate::plans::selection::{self, Change, Selection};
use crate::sources::catalog::Catalog;
use crate::sources::releases::Release;
use std::collections::BTreeMap;

pub struct Planning<'a> {
    pub catalog: &'a Catalog,
    pub installed: &'a [Found],
    pub newest: &'a BTreeMap<String, Release>,
    pub parallel: &'a BTreeMap<String, Vec<Release>>,
    pub ownership: &'a Ownership,
}

impl Planning<'_> {
    fn parallel_component(&self, id: &str) -> bool {
        self.catalog
            .component(id)
            .is_some_and(|c| c.parallel_versions)
    }

    pub fn build(&self, product: &str, selection: &Selection) -> Result<Plan, String> {
        if self.catalog.product(product).is_none() {
            return Err("Product is not in the catalog.".into());
        }
        if !self.installed.iter().any(|f| f.id == product) && !self.newest.contains_key(product) {
            return Err("No compatible product release is available.".into());
        }
        let mut wanted = selection.components(self.catalog);
        wanted.insert(product.to_owned());
        let newest = self
            .newest
            .iter()
            .map(|(id, r)| (id.clone(), r.version.clone()))
            .collect();
        let mut ordinary = selection::changes(self.catalog, &wanted, self.installed, &newest);
        ordinary.retain(|c| !self.parallel_component(c.id()));
        Ownership::protect(
            &mut ordinary,
            &self
                .ownership
                .removable(self.catalog, product, self.installed),
        );
        let mut normal = selection.clone();
        normal
            .versions
            .retain(|id, _| wanted.contains(id) && self.parallel_component(id));
        let mut plan = Plan {
            changes: Vec::new(),
            releases: BTreeMap::new(),
            ownership: None,
        };
        for id in selection::in_order(self.catalog, &wanted) {
            if self.parallel_component(&id) {
                self.add_instances(&id, &mut normal, &mut plan)?;
            } else if let Some(change) = ordinary
                .iter()
                .find(|c| c.id() == id && !matches!(c, Change::Remove { .. }))
            {
                if let Some(release) = self.newest.get(&id) {
                    plan.releases.insert(change.key(), release.clone());
                }
                plan.changes.push(change.clone());
            }
        }
        plan.changes.extend(
            ordinary
                .into_iter()
                .filter(|c| matches!(c, Change::Remove { .. })),
        );
        self.add_removals(product, &normal, &mut plan);
        if self.ownership.needs_commit(product, &normal) {
            plan.ownership = Some(OwnershipChange {
                product: product.into(),
                selection: Some(normal),
            });
        }
        Ok(plan)
    }

    fn add_instances(
        &self,
        id: &str,
        selection: &mut Selection,
        plan: &mut Plan,
    ) -> Result<(), String> {
        let versions = selection.versions.entry(id.to_owned()).or_insert_with(|| {
            self.newest
                .get(id)
                .map(|r| r.version.clone())
                .or_else(|| {
                    self.installed
                        .iter()
                        .filter(|f| f.id == id)
                        .max_by(|a, b| crate::plans::compat::compare(&a.version, &b.version))
                        .map(|f| f.version.clone())
                })
                .into_iter()
                .collect()
        });
        if versions.is_empty() {
            return Err("Select at least one available component version.".into());
        }
        if let Some(minimum) = self
            .catalog
            .component(id)
            .and_then(|c| c.minimum_version.as_deref())
            && !versions
                .iter()
                .any(|version| crate::plans::compat::compare(version, minimum).is_ge())
        {
            return Err(
                "Select a component version that meets the compatibility requirement.".into(),
            );
        }
        for version in versions.iter() {
            if !valid_version(version) {
                return Err("Invalid component version.".into());
            }
            if self
                .installed
                .iter()
                .any(|f| f.id == id && &f.version == version)
            {
                continue;
            }
            let release = self
                .parallel
                .get(id)
                .and_then(|list| list.iter().find(|r| &r.version == version))
                .ok_or("Selected component version is not available.")?;
            let change = Change::Install {
                id: id.into(),
                version: version.clone(),
            };
            plan.releases.insert(change.key(), release.clone());
            plan.changes.push(change);
        }
        Ok(())
    }

    fn add_removals(&self, product: &str, selection: &Selection, plan: &mut Plan) {
        let removable = self
            .ownership
            .removable_instances(self.catalog, product, self.installed);
        for f in self
            .installed
            .iter()
            .filter(|f| f.managed && self.parallel_component(&f.id))
        {
            if removable.contains(&(f.id.clone(), f.version.clone()))
                && !selection
                    .versions
                    .get(&f.id)
                    .is_some_and(|versions| versions.contains(&f.version))
            {
                plan.changes.push(Change::Remove {
                    id: f.id.clone(),
                    version: f.version.clone(),
                });
            }
        }
    }
}

fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version != "."
        && version != ".."
        && version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, version: &str) -> Found {
        Found {
            id: id.into(),
            version: version.into(),
            path: None,
            managed: true,
        }
    }

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            assets: Vec::new(),
            prerelease: false,
            notes_url: None,
            title: None,
            published: None,
        }
    }

    #[test]
    fn can_install_two_exact_archive_versions_but_not_unpublished_or_unsafe_versions() {
        let catalog = Catalog::test_catalog();
        let installed = [found("yog.idle", "2.8.0")];
        let sdk = "yog.sdk.loader".to_owned();
        let newest = [(sdk.clone(), release("0.8.0"))].into();
        let parallel = [(
            sdk.clone(),
            vec![release("0.8.0"), release("0.7.0"), release("0.6.0")],
        )]
        .into();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &Ownership::default(),
        };
        let mut selected = Selection {
            checked: [sdk.clone()].into(),
            versions: [(sdk.clone(), ["0.6.0".into(), "0.7.0".into()].into())].into(),
            ..Default::default()
        };
        let plan = planning.build("yog.idle", &selected).unwrap();
        assert_eq!(
            plan.changes,
            [
                Change::Install {
                    id: sdk.clone(),
                    version: "0.6.0".into()
                },
                Change::Install {
                    id: sdk.clone(),
                    version: "0.7.0".into()
                }
            ]
        );
        assert_eq!(plan.releases.len(), 2);
        for version in ["1.0.0", "../../outside"] {
            selected
                .versions
                .insert(sdk.clone(), [version.into()].into());
            assert!(planning.build("yog.idle", &selected).is_err());
        }
    }

    #[test]
    fn removing_one_version_keeps_the_other_products_instance() {
        let catalog = Catalog::test_catalog();
        let dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(dir.path().to_path_buf());
        let sdk = "yog.sdk.loader".to_owned();
        let installed = [
            found("yog.idle", "2.8.0"),
            found("yog.idle.nightly", "nightly-20261223-000001"),
            found(&sdk, "0.6.0"),
            found(&sdk, "0.7.0"),
            found(&sdk, "0.8.0"),
        ];
        let select = |versions: &[&str]| Selection {
            checked: [sdk.clone()].into(),
            versions: [(
                sdk.clone(),
                versions.iter().map(|v| (*v).to_string()).collect(),
            )]
            .into(),
            ..Default::default()
        };
        for (product, selection) in [
            ("yog.idle", select(&["0.6.0", "0.7.0", "0.8.0"])),
            ("yog.idle.nightly", select(&["0.6.0"])),
        ] {
            Ownership::commit(
                &home,
                &OwnershipChange {
                    product: product.into(),
                    selection: Some(selection),
                },
            )
            .unwrap();
        }
        let ownership = Ownership::read(&home).unwrap();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &BTreeMap::new(),
            parallel: &BTreeMap::new(),
            ownership: &ownership,
        };
        let plan = planning.build("yog.idle", &select(&["0.8.0"])).unwrap();
        assert_eq!(
            plan.changes,
            [Change::Remove {
                id: sdk,
                version: "0.7.0".into()
            }]
        );
    }
}
