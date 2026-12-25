//! Presentation-only version choices for one product profile.
//! Complete release histories remain available to exact SDK resolution.

use super::{
    compat::{Needs, compare},
    engine::Plan,
    versioned::Planning,
};
use crate::sources::{
    catalog::{Component, Source},
    releases::Release,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// New installations are offered only one version per supported major and
/// release channel. Existing and exact pinned rows are retained separately.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VersionChoices {
    pub offered: Vec<String>,
    pub compatible: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    Stable(u64),
    Preview(u64, String),
    Exact(String),
}

fn family(source: &Source, release: &Release) -> Family {
    // Each supported Rust compiler is an independently selectable toolchain
    // family, not a patch of the same installed compiler.
    if matches!(
        source,
        Source::Rustup { .. } | Source::RustComponent { .. } | Source::RustTargets { .. }
    ) {
        return Family::Exact(release.version.clone());
    }
    let Ok(version) = semver::Version::parse(&release.version) else {
        return Family::Exact(release.version.clone());
    };
    if version.pre.is_empty() && !release.prerelease {
        Family::Stable(version.major)
    } else {
        let channel = version.pre.as_str().split('.').next().unwrap_or_default();
        if channel.is_empty() || channel.bytes().all(|c| c.is_ascii_digit()) {
            Family::Exact(release.version.clone())
        } else {
            Family::Preview(version.major, channel.into())
        }
    }
}

fn offered<'a>(source: &Source, releases: impl Iterator<Item = &'a Release>) -> Vec<String> {
    let mut best = BTreeMap::<Family, &'a Release>::new();
    for release in releases {
        // Provider order is newest first; keep its first release for equal
        // precedence, e.g. distinct JDK build metadata.
        let group = family(source, release);
        if best
            .get(&group)
            .is_none_or(|previous| compare(&release.version, &previous.version).is_gt())
        {
            best.insert(group, release);
        }
    }
    let mut versions = best
        .into_values()
        .map(|release| release.version.clone())
        .collect::<Vec<_>>();
    versions.sort_by(|a, b| compare(b, a));
    versions
}

impl Planning<'_> {
    /// Build a small display projection from the same verified product Needs
    /// that built this plan. Do not truncate the planner's available releases.
    pub(super) fn version_choices(
        &self,
        needs: &Needs,
        plan: &Plan,
    ) -> BTreeMap<String, VersionChoices> {
        let support = needs.supported_components();
        self.catalog
            .components
            .iter()
            .filter(|component| {
                component.parallel_versions
                    && self
                        .catalog
                        .rust_children_follow_family(&component.id)
                        .is_none()
            })
            .map(|component| {
                let allowed = support
                    .as_ref()
                    .is_none_or(|ids| ids.contains_key(&component.id));
                let choices = if allowed {
                    self.component_choices(component, needs, plan)
                } else {
                    VersionChoices::default()
                };
                (component.id.clone(), choices)
            })
            .collect()
    }

    fn component_choices(
        &self,
        component: &Component,
        needs: &Needs,
        plan: &Plan,
    ) -> VersionChoices {
        let id = &component.id;
        let compatible = |version: &str| self.compatible_pin(id, version, needs);
        let offered = offered(
            &component.source,
            self.parallel
                .get(id)
                .into_iter()
                .flatten()
                .filter(|release| compatible(&release.version)),
        );
        let mut compatible_versions = offered.iter().cloned().collect::<BTreeSet<_>>();
        compatible_versions.extend(
            self.installed
                .iter()
                .filter(|found| found.id == *id && compatible(&found.version))
                .map(|found| found.version.clone()),
        );
        compatible_versions.extend(
            plan.profile_instances
                .iter()
                .filter_map(|instances| instances.get(id))
                .flatten()
                .filter(|version| compatible(version))
                .cloned(),
        );
        VersionChoices {
            offered,
            compatible: compatible_versions,
        }
    }
}

#[cfg(test)]
#[path = "version_choices_tests.rs"]
mod tests;
