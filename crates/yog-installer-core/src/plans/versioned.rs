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
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            profile_versions: None,
            compatibility_releases: BTreeMap::new(),
            ownership: None,
        };
        for id in selection::in_order(self.catalog, &wanted) {
            if let Some(root) = self.catalog.rust_children_follow_family(&id) {
                let versions = normal
                    .versions
                    .get(&root.id)
                    .cloned()
                    .ok_or("Select a Rust toolchain version first.")?;
                normal.versions.insert(id.clone(), versions);
            }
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
        self.order_removals(&mut plan);
        self.select_build_compilers(&normal, &mut plan)?;
        let versions = crate::plans::overview::scope_versions(
            self.catalog,
            product,
            &normal,
            self.installed,
            &plan.changes,
        );
        crate::plans::overview::bind_profile(&mut plan, versions, self.newest, self.parallel);
        let external = Ownership::external_bindings(&normal, self.installed);
        if self.ownership.needs_commit(product, &normal)
            || self.ownership.external_changed(product, &external)
        {
            plan.ownership = Some(OwnershipChange {
                product: product.into(),
                selection: Some(normal),
                external,
            });
        }
        Ok(plan)
    }

    /// Compatibility preflight for an exact system-managed update. Never
    /// installs components or substitutes a newer release for this candidate.
    pub fn apt_upgrade(&self, product: &str, from: &str, to: &str) -> Plan {
        let changes = vec![Change::Update {
            id: product.into(),
            from: from.into(),
            to: to.into(),
        }];
        let selection = self
            .ownership
            .selection(self.catalog, product, self.installed);
        let mut versions = crate::plans::overview::scope_versions(
            self.catalog,
            product,
            &selection,
            self.installed,
            &changes,
        );
        versions.insert(product.into(), to.into());
        let mut plan = Plan {
            changes,
            releases: BTreeMap::new(),
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            profile_versions: None,
            compatibility_releases: BTreeMap::new(),
            ownership: None,
        };
        crate::plans::overview::bind_profile(&mut plan, versions, self.newest, self.parallel);
        plan
    }

    /// The chosen compiler is never borrowed from another product's profile.
    /// Check the published MSRV of each release that Cargo must build.
    fn select_build_compilers(&self, selection: &Selection, plan: &mut Plan) -> Result<(), String> {
        for change in &plan.changes {
            if matches!(change, Change::Remove { .. })
                || !self.catalog.component(change.id()).is_some_and(|c| {
                    matches!(c.source, crate::sources::catalog::Source::Crate { .. })
                })
            {
                continue;
            }
            let Some(root) = self.catalog.rust_family_for(change.id()) else {
                continue;
            };
            let version = if root.parallel_versions {
                selection
                    .versions
                    .get(&root.id)
                    .and_then(|versions| {
                        versions
                            .iter()
                            .max_by(|a, b| crate::plans::compat::compare(a, b))
                    })
                    .map(String::as_str)
                    .ok_or("Select a Rust toolchain version first.")?
            } else {
                let Some(version) = self.catalog.rust_toolchain_for(change.id()) else {
                    continue;
                };
                version
            };
            if let Some(minimum) = plan.release(change).and_then(|r| r.rust_version.as_deref()) {
                let required = rust_version(minimum).ok_or_else(|| {
                    format!(
                        "Cargo component {} {} has invalid Rust version metadata: {minimum}.",
                        change.id(),
                        change.version()
                    )
                })?;
                if let Some(selected) = rust_version(version)
                    && selected < required
                {
                    plan.compiler_conflicts
                        .push(crate::plans::compat::Conflict {
                            component: change.id().into(),
                            version: change.version().into(),
                            needs: root.id.clone(),
                            requirement: format!(">={minimum}"),
                            found: Some(version.into()),
                        });
                }
            }
            plan.rust_toolchains
                .insert(change.id().to_owned(), version.into());
        }
        Ok(())
    }

    fn order_removals(&self, plan: &mut Plan) {
        let ids = plan
            .changes
            .iter()
            .filter_map(|change| match change {
                Change::Remove { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect();
        let mut order = selection::in_order(self.catalog, &ids);
        order.reverse();
        // Installs stay in dependency order; removes run in reverse order.
        let first = plan
            .changes
            .iter()
            .position(|c| matches!(c, Change::Remove { .. }));
        if let Some(first) = first {
            plan.changes[first..].sort_by_key(|c| {
                order
                    .iter()
                    .position(|id| id == c.id())
                    .unwrap_or(usize::MAX)
            });
        }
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

/// Cargo's rust-version may be written as major.minor or a full version.
fn rust_version(value: &str) -> Option<semver::Version> {
    let v = semver::Version::parse(value)
        .or_else(|_| semver::Version::parse(&format!("{value}.0")))
        .ok()?;
    (v.pre.is_empty() && v.build.is_empty()).then_some(v)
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
            rust_version: None,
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
    fn rust_family_versions_drive_extras_and_cargo_build_channel() {
        use crate::sources::catalog::Source;
        let mut catalog = Catalog::test_catalog();
        for component in &mut catalog.components {
            if matches!(
                component.source,
                Source::Rustup { .. } | Source::RustComponent { .. } | Source::RustTargets { .. }
            ) {
                component.parallel_versions = true;
            }
            if matches!(component.source, Source::Rustup { .. }) {
                component.supported_toolchains = vec!["1.99.0".into()];
            }
        }
        catalog.check().unwrap();
        let root = "rust.toolchain".to_owned();
        let extras = ["rust.targets", "rust.analyzer"];
        let installed = [found("yog.idle", "2.8.0")];
        let newest = [("yog.cli".into(), release("0.59.0"))].into();
        let parallel: BTreeMap<_, _> = [root.as_str(), extras[0], extras[1]]
            .into_iter()
            .map(|id| {
                (
                    id.to_owned(),
                    catalog
                        .rust_versions_for(id)
                        .iter()
                        .map(|version| release(version))
                        .collect(),
                )
            })
            .collect();
        let selected = Selection {
            checked: [
                "rust.targets".into(),
                "rust.analyzer".into(),
                "yog.cli".into(),
            ]
            .into(),
            versions: [(root.clone(), ["1.99.0".into()].into())].into(),
            ..Default::default()
        };
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &Ownership::default(),
        };
        let plan = planning.build("yog.idle", &selected).unwrap();
        assert_eq!(plan.changes[0].key(), (root.clone(), "1.99.0".into()));
        let normal = plan.ownership.unwrap().selection.unwrap();
        assert_eq!(normal.versions[extras[0]], normal.versions[&root]);
        assert_eq!(normal.versions[extras[1]], normal.versions[&root]);
        assert_eq!(plan.rust_toolchains["yog.cli"], "1.99.0");
        for change in plan.changes.iter().filter(|c| c.id().starts_with("rust.")) {
            assert_eq!(change.version(), "1.99.0");
        }
        let mut broken = catalog.clone();
        broken
            .components
            .iter_mut()
            .find(|c| c.id == extras[0])
            .unwrap()
            .parallel_versions = false;
        assert!(broken.check().is_err());
        let mut unsafe_channel = catalog;
        unsafe_channel
            .components
            .iter_mut()
            .find(|c| c.id == root)
            .unwrap()
            .supported_toolchains
            .push("--help".into());
        assert!(unsafe_channel.check().is_err());
    }

    #[test]
    fn published_msrv_blocks_an_incompatible_profile_before_installing() {
        let catalog = Catalog::parse(r#"
[[group]]
id = "dev"
name = "Development"
[[product]]
id = "editor"
name = "Editor"
description = ""
program = "editor"
workloads = []
source = { kind = "github", repo = "owner/editor", assets = {} }
[[component]]
id = "compiler"
name = "Compiler"
description = ""
group = "dev"
parallel_versions = true
supported_toolchains = ["1.99.0"]
source = { kind = "rustup", toolchain = "1.100.0" }
[[component]]
id = "tool"
name = "Tool"
description = ""
group = "dev"
requires = ["compiler"]
parallel_versions = true
source = { kind = "crate", name = "tool-crate", executable = { name = "tool", version_prefix = "tool " } }
"#).unwrap();
        let old = Release {
            rust_version: Some("1.99".into()),
            ..release("1.0.0")
        };
        let latest = Release {
            rust_version: Some("1.100".into()),
            ..release("2.0.0")
        };
        let installed = [found("editor", "1.0.0"), found("compiler", "1.100.0")];
        let newest = [("tool".into(), latest.clone())].into();
        let parallel = [
            (
                "compiler".into(),
                vec![release("1.99.0"), release("1.100.0")],
            ),
            ("tool".into(), vec![old, latest]),
        ]
        .into();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &Ownership::default(),
        };
        let mut selection = Selection {
            checked: ["tool".into()].into(),
            versions: [
                ("compiler".into(), ["1.99.0".into()].into()),
                ("tool".into(), ["2.0.0".into()].into()),
            ]
            .into(),
            ..Default::default()
        };
        // A compiler installed for another channel does not satisfy this profile.
        let incompatible = planning.build("editor", &selection).unwrap();
        assert_eq!(incompatible.compiler_conflicts.len(), 1);
        assert_eq!(incompatible.compiler_conflicts[0].requirement, ">=1.100");
        assert_eq!(
            incompatible.compiler_conflicts[0].found.as_deref(),
            Some("1.99.0")
        );
        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        let cancel = crate::plans::progress::Cancel::default();
        let sink = |_: crate::plans::progress::Event| {};
        let ctx = crate::install::Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: temp.path().join("bin"),
        };
        let error = crate::plans::engine::apply(
            &catalog,
            &incompatible,
            crate::plans::engine::Mode::default(),
            false,
            &ctx,
        )
        .unwrap_err();
        assert_eq!(
            error,
            "Cargo component tool 2.0.0 requires Rust 1.100 or newer; selected Rust 1.99.0."
        );
        assert!(!home.components_file().exists());
        selection
            .versions
            .insert("tool".into(), ["1.0.0".into()].into());
        assert_eq!(
            planning
                .build("editor", &selection)
                .unwrap()
                .rust_toolchains["tool"],
            "1.99.0"
        );
        selection
            .versions
            .insert("tool".into(), ["1.0.0".into(), "2.0.0".into()].into());
        selection.versions.insert(
            "compiler".into(),
            ["1.99.0".into(), "1.100.0".into()].into(),
        );
        let approved = planning.build("editor", &selection).unwrap();
        assert_eq!(approved.rust_toolchains["tool"], "1.100.0");
        assert!(approved.compiler_conflicts.is_empty());
        assert_eq!(
            approved.changes.iter().filter(|c| c.id() == "tool").count(),
            2
        );
    }

    #[test]
    fn removing_rust_family_versions_removes_extras_before_compilers() {
        let mut catalog = Catalog::test_catalog();
        for component in &mut catalog.components {
            if component.id.starts_with("rust.") {
                component.parallel_versions = true;
            }
        }
        let installed = [
            found("yog.idle", "2.8.0"),
            found("rust.toolchain", "1.100.0"),
            found("rust.targets", "1.100.0"),
        ];
        let ownership = Ownership::default();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &BTreeMap::new(),
            parallel: &BTreeMap::new(),
            ownership: &ownership,
        };
        let plan = planning.build("yog.idle", &Selection::default()).unwrap();
        assert_eq!(
            plan.changes.iter().map(Change::id).collect::<Vec<_>>(),
            ["rust.targets", "rust.toolchain"]
        );
    }

    #[test]
    fn selected_external_path_is_saved_without_taking_installation_ownership() {
        let home_dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(home_dir.path().to_path_buf());
        let mut catalog = Catalog::test_catalog();
        catalog
            .components
            .iter_mut()
            .find(|c| c.id == "yog.cli")
            .unwrap()
            .parallel_versions = true;
        let mut external = found("yog.cli", "0.59.0");
        external.managed = false;
        external.path = Some(home.root().join("external-yog"));
        let installed = [
            found("yog.idle", "2.8.0"),
            external.clone(),
            found("rust.toolchain", "1.100.0"),
        ];
        let selected = Selection {
            checked: ["yog.cli".into()].into(),
            versions: [("yog.cli".into(), ["0.59.0".into()].into())].into(),
            ..Default::default()
        };
        let empty = Ownership::default();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &BTreeMap::new(),
            parallel: &BTreeMap::new(),
            ownership: &empty,
        };
        let plan = planning.build("yog.idle", &selected).unwrap();
        assert!(plan.changes.is_empty());
        let change = plan.ownership.unwrap();
        assert_eq!(change.external.len(), 1);
        assert_eq!(change.external[0].path, external.path.unwrap());
        Ownership::commit(&home, &change).unwrap();
        let actual = Ownership::read(&home).unwrap();
        assert!(!actual.external_changed("yog.idle", &change.external));
        assert!(actual.external_changed("yog.idle.nightly", &change.external));
        assert!(home.components().unwrap().installed.is_empty());
        // External versions are never removed by modifying a product.
        let planning = Planning {
            ownership: &actual,
            ..planning
        };
        let plan = planning.build("yog.idle", &Selection::default()).unwrap();
        assert!(plan.changes.iter().all(|change| change.id() != "yog.cli"));
        assert!(plan.ownership.unwrap().external.is_empty());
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
                    external: Vec::new(),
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
