//! Bind a preview to the actual catalog, installed inventory and resolved plan.

use super::{engine::Plan, ownership::OwnershipChange, selection::Selection, versioned::Planning};
use crate::machine::detect::Found;
use crate::sources::releases::Release;
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
struct Preview<'a> {
    catalog: &'a crate::catalog::Catalog,
    product: &'a str,
    selection: &'a Selection,
    installed: Vec<&'a Found>,
    ownership: &'a super::ownership::Ownership,
    changes: &'a [super::selection::Change],
    releases: Vec<(&'a (String, String), &'a Release)>,
    rust_toolchains: &'a std::collections::BTreeMap<String, String>,
    compiler_conflicts: &'a [super::compat::Conflict],
    archive_issues: &'a [String],
    profile_versions: &'a Option<std::collections::BTreeMap<String, String>>,
    profile_instances:
        &'a Option<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>>,
    supported_components: &'a Option<std::collections::BTreeMap<String, String>>,
    compatibility_releases: Vec<(&'a (String, String), &'a Release)>,
    ownership_change: &'a Option<OwnershipChange>,
}

pub fn of(
    planning: &Planning<'_>,
    product: &str,
    selection: &Selection,
    plan: &Plan,
) -> Result<String, String> {
    let mut installed: Vec<_> = planning.installed.iter().collect();
    installed.sort_by(|a, b| {
        (&a.id, &a.version, &a.path, a.managed).cmp(&(&b.id, &b.version, &b.path, b.managed))
    });
    let preview = Preview {
        catalog: planning.catalog,
        product,
        selection,
        installed,
        ownership: planning.ownership,
        changes: &plan.changes,
        releases: plan.releases.iter().collect(),
        rust_toolchains: &plan.rust_toolchains,
        compiler_conflicts: &plan.compiler_conflicts,
        archive_issues: &plan.archive_issues,
        profile_versions: &plan.profile_versions,
        profile_instances: &plan.profile_instances,
        supported_components: &plan.supported_components,
        compatibility_releases: plan.compatibility_releases.iter().collect(),
        ownership_change: &plan.ownership,
    };
    let encoded = serde_json::to_vec(&preview).map_err(|error| error.to_string())?;
    Ok(crate::sources::http::hex(&Sha256::digest(encoded)))
}

/// An outdated preview is rejected before creating a journal or changing files.
pub fn verify(expected: &str, actual: &str) -> Result<(), String> {
    if actual != expected {
        return Err("The installation plan changed. Review it and try again.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::ownership::Ownership;
    use crate::releases::Asset;
    use std::collections::BTreeMap;

    #[test]
    fn exact_plan_fingerprint_changes_with_source_asset_or_inventory() {
        let catalog = Catalog::test_catalog();
        let ownership = Ownership::default();
        let product = "yog.idle";
        let selection = Selection::default();
        let installed = [Found {
            id: product.into(),
            version: "2.8.0".into(),
            path: None,
            managed: true,
        }];
        let mut release = Release::bare("2.9.0");
        release.assets.push(Asset {
            name: "test".into(),
            url: "https://example.invalid/test".into(),
            size: 12,
            sha256: Some("a".repeat(64)),
        });
        let newest = [(product.into(), release)].into();
        let parallel = BTreeMap::new();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &ownership,
        };
        let mut plan = planning.build(product, &selection).unwrap();
        let fingerprint = of(&planning, product, &selection, &plan).unwrap();
        assert!(
            verify(
                &fingerprint,
                &of(&planning, product, &selection, &plan).unwrap()
            )
            .is_ok()
        );
        plan.releases.values_mut().next().unwrap().assets[0].sha256 = Some("b".repeat(64));
        assert!(
            verify(
                &fingerprint,
                &of(&planning, product, &selection, &plan).unwrap()
            )
            .is_err()
        );
        let inventory = [Found {
            version: "2.9.0".into(),
            ..installed[0].clone()
        }];
        let changed = Planning {
            installed: &inventory,
            ..planning
        };
        let new_plan = changed.build(product, &selection).unwrap();
        assert!(
            verify(
                &fingerprint,
                &of(&changed, product, &selection, &new_plan).unwrap()
            )
            .is_err()
        );
    }
}
