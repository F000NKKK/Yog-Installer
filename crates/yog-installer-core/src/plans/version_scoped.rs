//! Versioned bundles bind exact instances, not the newest version of each
//! dependency. Distinct bundles may share a single installed instance.
use super::{
    compat::{Conflict, Needs, RELEASE_MANIFEST, ReleaseManifest, compare, meets},
    engine::Plan,
    selection::{self, Selection},
    versioned::Planning,
};
use crate::sources::{
    catalog::{Catalog, Component, Source},
    releases::{Asset, Release},
};
use std::collections::{BTreeMap, BTreeSet};

type Releases = BTreeMap<(String, String), Release>;

/// Resolve all selected version-scoped bundles, parent before dependency.
pub(super) fn expand(
    planning: &Planning<'_>,
    selection: &mut Selection,
    active: &Needs,
    mut read: impl FnMut(&str, &Asset) -> Result<ReleaseManifest, String>,
) -> Result<Releases, String> {
    // Discard the previous resolution, not independently selected pins.
    // Recompute the union from every bundle still selected.
    for (id, derived) in std::mem::take(&mut selection.derived_versions) {
        if let Some(versions) = selection.versions.get_mut(&id) {
            versions.retain(|version| !derived.contains(version));
            if versions.is_empty() {
                selection.versions.remove(&id);
            }
        }
    }
    let ids = selection.components(planning.catalog);
    let mut order = selection::in_order(planning.catalog, &ids);
    order.reverse();
    let mut bound = Releases::new();
    for id in order {
        let Some(component) = planning
            .catalog
            .component(&id)
            .filter(|c| c.version_scoped_requirements)
        else {
            continue;
        };
        let versions = selection
            .versions
            .entry(id.clone())
            .or_insert_with(|| latest(planning, &id, active.selection_requirement(&id).as_deref()));
        if versions.is_empty() {
            return Err(format!("Select at least one version of {id}."));
        }
        for version in versions.clone() {
            let release = release(planning, &id, &version)?;
            let dependencies = dependencies(component, release, &mut read)?;
            for (dependency, exact) in dependencies {
                if selection
                    .versions
                    .entry(dependency.clone())
                    .or_default()
                    .insert(exact.clone())
                {
                    selection
                        .derived_versions
                        .entry(dependency)
                        .or_default()
                        .insert(exact);
                }
            }
            bound.insert((id.clone(), version), release.clone());
        }
    }
    Ok(bound)
}

fn latest(planning: &Planning<'_>, id: &str, requirement: Option<&str>) -> BTreeSet<String> {
    planning
        .parallel
        .get(id)
        .into_iter()
        .flatten()
        .map(|r| &r.version)
        .chain(planning.newest.get(id).map(|r| &r.version))
        .chain(
            planning
                .installed
                .iter()
                .filter(|f| f.id == id)
                .map(|f| &f.version),
        )
        .filter(|version| requirement.is_none_or(|required| meets(version, required)))
        .max_by(|a, b| compare(a, b))
        .cloned()
        .into_iter()
        .collect()
}

fn release<'a>(planning: &'a Planning<'_>, id: &str, version: &str) -> Result<&'a Release, String> {
    planning
        .parallel
        .get(id)
        .into_iter()
        .flatten()
        .find(|r| r.version == version)
        .or_else(|| planning.newest.get(id).filter(|r| r.version == version))
        .ok_or_else(|| format!("{id} {version}: exact release metadata is unavailable."))
}

fn dependencies(
    component: &Component,
    release: &Release,
    read: &mut impl FnMut(&str, &Asset) -> Result<ReleaseManifest, String>,
) -> Result<BTreeMap<String, String>, String> {
    let (Source::Github { repo, .. } | Source::Git { repo }) = &component.source else {
        return Err("Version-scoped component must publish release metadata.".into());
    };
    let asset = release.asset(RELEASE_MANIFEST).ok_or_else(|| {
        format!(
            "{} {}: release metadata is missing.",
            component.id, release.version
        )
    })?;
    let needs = read(repo, asset)?.needs(&component.id);
    let declared: BTreeSet<_> = component.requires.iter().cloned().collect();
    if needs.requires.keys().cloned().collect::<BTreeSet<_>>() != declared {
        return Err(format!(
            "{} {}: exact dependencies do not match its catalog.",
            component.id, release.version
        ));
    }
    needs
        .requires
        .into_iter()
        .map(|(dependency, requirement)| {
            let exact = requirement
                .strip_prefix('=')
                .ok_or("Version-scoped dependencies must be exact.")?;
            let parsed = semver::Version::parse(exact)
                .map_err(|_| "Version-scoped dependencies must be exact SemVer.")?;
            if parsed.to_string() != exact || !parsed.build.is_empty() {
                return Err("Version-scoped dependencies must be canonical exact SemVer.".into());
            }
            Ok((dependency, exact.to_owned()))
        })
        .collect()
}

/// Bind metadata for an already selected profile during APT preflight. If
/// metadata is unavailable the later compatibility check fails closed.
pub(super) fn bind_retained(
    planning: &Planning<'_>,
    plan: &mut Plan,
    instances: &BTreeMap<String, BTreeSet<String>>,
) {
    for (id, versions) in instances {
        if planning
            .catalog
            .component(id)
            .is_some_and(|c| c.version_scoped_requirements)
        {
            for version in versions {
                if let Ok(release) = release(planning, id, version) {
                    plan.compatibility_releases
                        .insert((id.clone(), version.clone()), release.clone());
                }
            }
        }
    }
}

/// Recheck every retained and new bundle against all scoped component
/// instances. A newer default component cannot shadow a required older one.
pub(super) fn conflicts(
    catalog: &Catalog,
    plan: &Plan,
    mut read: impl FnMut(&str, &Asset) -> Result<ReleaseManifest, String>,
) -> Result<Vec<Conflict>, String> {
    let Some(instances) = &plan.profile_instances else {
        if plan.profile_versions.iter().flatten().any(|(id, _)| {
            catalog
                .component(id)
                .is_some_and(|c| c.version_scoped_requirements)
        }) {
            return Err("Version-scoped component requires exact profile instances.".into());
        }
        return Ok(Vec::new());
    };
    let mut conflicts = Vec::new();
    for (id, versions) in instances {
        let Some(component) = catalog
            .component(id)
            .filter(|c| c.version_scoped_requirements)
        else {
            continue;
        };
        for version in versions {
            let release = plan
                .compatibility_releases
                .get(&(id.clone(), version.clone()))
                .ok_or_else(|| format!("{id} {version}: exact release metadata is unavailable."))?;
            for (dependency, exact) in dependencies(component, release, &mut read)? {
                let found = instances.get(&dependency);
                if found.is_none_or(|versions| !versions.contains(&exact)) {
                    conflicts.push(Conflict {
                        component: id.clone(),
                        version: version.clone(),
                        needs: dependency,
                        requirement: format!("={exact}"),
                        found: found.map(|versions| {
                            versions.iter().cloned().collect::<Vec<_>>().join(", ")
                        }),
                    });
                }
            }
        }
    }
    Ok(conflicts)
}
