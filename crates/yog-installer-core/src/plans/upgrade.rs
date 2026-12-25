//! Automatic product-upgrade selection, distinct from editing explicit pins.

use super::{
    compat::{Needs, compare, supported_version},
    selection::Selection,
    versioned::Planning,
};
use crate::sources::catalog::Catalog;
use std::collections::{BTreeMap, BTreeSet};

impl Planning<'_> {
    /// An Upgrade authorizes reconciling obsolete and incompatible pins,
    /// while Modify retains the user's manually selected pins.
    pub(super) fn upgrade_selection(&self, product: &str, needs: &Needs) -> Selection {
        let mut selection = self
            .ownership
            .selection(self.catalog, product, self.installed);
        for id in std::mem::take(&mut selection.derived_components) {
            selection.checked.remove(&id);
        }
        // Only known automatically selected versions follow newer compatible
        // releases. Legacy and explicitly selected exact pins remain pinned.
        let automatic = std::mem::take(&mut selection.automatic_versions);
        let derived = std::mem::take(&mut selection.derived_versions);
        for (id, derived) in automatic.into_iter().chain(derived) {
            if let Some(versions) = selection.versions.get_mut(&id) {
                versions.retain(|v| !derived.contains(v));
            }
        }
        if let Some(supported) = needs.supported_components() {
            restrict_selection(self.catalog, &mut selection, &supported);
        }
        selection.versions.retain(|id, versions| {
            versions.retain(|version| self.compatible_pin(id, version, needs));
            !versions.is_empty()
        });
        selection
    }

    pub(super) fn compatible_pin(&self, id: &str, version: &str, needs: &Needs) -> bool {
        needs
            .selection_requirement(id)
            .is_none_or(|req| supported_version(version, &req))
            && self.catalog.component(id).is_none_or(|component| {
                component
                    .minimum_version
                    .as_deref()
                    .is_none_or(|min| compare(version, min).is_ge())
            })
    }
}

/// A selected optional root is usable only if the release supports its
/// entire catalog dependency closure. Keep mandated release requirements
/// separate; the ordinary planner diagnoses an invalid mandatory contract.
fn allowed(catalog: &Catalog, supported: &BTreeMap<String, String>, id: &str) -> bool {
    let mut pending = vec![id.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if !supported.contains_key(&id) {
            return false;
        }
        let Some(component) = catalog.component(&id) else {
            return false;
        };
        pending.extend(component.requires.iter().cloned());
    }
    true
}

fn restrict_selection(
    catalog: &Catalog,
    selection: &mut Selection,
    supported: &BTreeMap<String, String>,
) {
    let permits = |id: &str| allowed(catalog, supported, id);
    for id in selection.workloads.clone() {
        let Some(workload) = catalog.workload(&id) else {
            selection.workloads.remove(&id);
            continue;
        };
        // If a former workload cannot exist in this release, retain only
        // its supported chosen roots as individual components.
        if workload.required.iter().any(|id| !permits(id)) {
            selection.workloads.remove(&id);
            selection
                .checked
                .extend(workload.required.iter().filter(|id| permits(id)).cloned());
            selection.checked.extend(
                workload
                    .recommended
                    .iter()
                    .filter(|id| !selection.unchecked.contains(*id) && permits(id))
                    .cloned(),
            );
        } else {
            selection.unchecked.extend(
                workload
                    .recommended
                    .iter()
                    .filter(|id| !permits(id))
                    .cloned(),
            );
        }
    }
    selection.checked.retain(|id| permits(id));
    selection.versions.retain(|id, _| permits(id));
}
