//! Resolve a product's selected component instances against actual release data.

use crate::machine::detect::Found;
use crate::plans::compat::{Needs, RELEASE_MANIFEST, ReleaseManifest, meets};
use crate::plans::engine::Plan;
use crate::plans::ownership::{Ownership, OwnershipChange};
use crate::plans::selection::{self, Change, Intent, Selection, Why};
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

/// A system-managed upgrade stages dependencies but not the new active
/// profile. The profile may change only after the package manager succeeds.
pub struct AptTransition {
    pub stage: Plan,
    product: String,
    from: String,
    to: String,
    previous: Ownership,
    target: Selection,
    retirements: Vec<Change>,
}

impl AptTransition {
    /// Exact profile selection activated only after the package manager succeeds.
    pub fn target_selection(&self) -> &Selection {
        &self.target
    }

    /// Only exclusively owned, obsolete managed instances may be retired.
    pub fn retirements(&self) -> &[Change] {
        &self.retirements
    }

    /// The package is installed and the maintenance lease has stopped the
    /// exact previous services. Publish the new profile before retiring its
    /// old files; a cleanup failure must not invalidate the new bindings.
    pub fn complete(
        &self,
        catalog: &Catalog,
        installed: &[Found],
        ownership: &Ownership,
        context: &crate::install::Context,
        hooks: crate::plans::lifecycle::Transition<'_>,
    ) -> Result<(), String> {
        let changed = self.finish(installed, ownership)?;
        Ownership::commit(context.home, &changed)?;
        hooks.start(context)?;
        crate::plans::retirement::retire(
            catalog,
            &self.retirements,
            context,
            0,
            self.retirements.len(),
        )
        .map_err(|error| {
            format!("Product and new profile updated; old component cleanup failed: {error}")
        })
    }

    /// Check actual inventory again after staging and after the package
    /// manager. A concurrent modification may never be silently overwritten.
    pub fn verify(
        &self,
        installed: &[Found],
        ownership: &Ownership,
        upgraded: bool,
    ) -> Result<(), String> {
        let version = if upgraded { &self.to } else { &self.from };
        if ownership != &self.previous
            || !installed
                .iter()
                .any(|f| f.id == self.product && &f.version == version && !f.managed)
        {
            return Err("The installation plan changed. Review it and try again.".into());
        }
        for (id, version) in self.stage.profile_versions.iter().flatten() {
            if id != &self.product
                && !installed
                    .iter()
                    .any(|f| &f.id == id && &f.version == version)
            {
                return Err("A required component changed during the system-managed upgrade. Review the installed components and try again.".into());
            }
        }
        for (id, versions) in self.stage.profile_instances.iter().flatten() {
            if id != &self.product
                && versions.iter().any(|version| {
                    !installed
                        .iter()
                        .any(|f| &f.id == id && &f.version == version)
                })
            {
                return Err("A required component changed during the system-managed upgrade. Review the installed components and try again.".into());
            }
        }
        Ok(())
    }

    /// The caller can commit this only after verifying the installed target.
    pub fn finish(
        &self,
        installed: &[Found],
        ownership: &Ownership,
    ) -> Result<OwnershipChange, String> {
        self.verify(installed, ownership, true)?;
        Ok(OwnershipChange {
            product: self.product.clone(),
            selection: Some(self.target.clone()),
            external: Ownership::external_bindings(&self.target, installed),
        })
    }
}

/// A preview combines the executable plan and its component presentation.
pub type PreviewPlan = (
    Plan,
    BTreeMap<String, Why>,
    BTreeMap<String, super::version_choices::VersionChoices>,
);

impl Planning<'_> {
    fn parallel_component(&self, id: &str) -> bool {
        self.catalog
            .component(id)
            .is_some_and(|c| c.parallel_versions)
    }

    /// The version which would be running after this plan. A system-owned
    /// installation stays on its actual version until an explicit APT upgrade.
    fn target_version(&self, product: &str) -> Option<&str> {
        let installed = self.installed.iter().find(|f| f.id == product);
        let newest = self.newest.get(product);
        match (installed, newest) {
            (Some(f), Some(r))
                if f.managed && crate::plans::compat::compare(&r.version, &f.version).is_gt() =>
            {
                Some(&r.version)
            }
            (Some(f), _) => Some(&f.version),
            (None, Some(r)) => Some(&r.version),
            _ => None,
        }
    }

    fn historical(&self, product: &str) -> Needs {
        self.catalog
            .product(product)
            .and_then(|p| p.historical_requirements.get(self.target_version(product)?))
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn release_needs(
        &self,
        product: &str,
        read: impl FnOnce(&str, &crate::sources::releases::Asset) -> Result<ReleaseManifest, String>,
    ) -> Result<Needs, String> {
        let mut needs = self.historical(product);
        let version = self
            .target_version(product)
            .ok_or("No compatible product release is available.")?;
        let release = self
            .newest
            .get(product)
            .filter(|r| r.version == version)
            .or_else(|| {
                self.parallel
                    .get(product)?
                    .iter()
                    .find(|r| r.version == version)
            });
        if let Some(asset) = release.and_then(|r| r.asset(RELEASE_MANIFEST)) {
            let item = crate::plans::engine::item(self.catalog, product)
                .ok_or("Product is not in the catalog.")?;
            let (crate::sources::catalog::Source::Github { repo, .. }
            | crate::sources::catalog::Source::Git { repo }) = item.source()
            else {
                return Err("Release compatibility metadata has no repository origin.".into());
            };
            needs.refine(&read(repo, asset)?.needs(product));
        }
        Ok(needs)
    }

    /// Build a live product plan from its verified release manifest and owner
    /// constraints. The normal preview and apply compatibility checks still run.
    pub fn build_for_release(
        &self,
        product: &str,
        selection: &Selection,
    ) -> Result<(Plan, BTreeMap<String, Why>), String> {
        let needs = self.release_needs(product, crate::plans::overview::read_release_manifest)?;
        self.build_with_needs(product, selection, &needs)
    }

    pub fn build_for_intent(
        &self,
        product: &str,
        selection: &Selection,
        intent: Intent,
    ) -> Result<(Plan, BTreeMap<String, Why>), String> {
        self.build_for_intent_with_choices(product, selection, intent)
            .map(|(plan, reasons, _)| (plan, reasons))
    }

    /// The display projection uses the same verified requirements as the plan.
    pub fn build_for_intent_with_choices(
        &self,
        product: &str,
        selection: &Selection,
        intent: Intent,
    ) -> Result<PreviewPlan, String> {
        let needs = self.release_needs(product, crate::plans::overview::read_release_manifest)?;
        let (plan, reasons) = if intent == Intent::Modify {
            self.build_with_needs(product, selection, &needs)?
        } else {
            self.build_upgrade_with_needs(
                product,
                &needs,
                crate::plans::overview::read_release_manifest,
            )?
        };
        let choices = self.version_choices(&needs, &plan);
        Ok((plan, reasons, choices))
    }

    pub(crate) fn build_upgrade_with_needs(
        &self,
        product: &str,
        needs: &Needs,
        read: impl FnMut(&str, &crate::sources::releases::Asset) -> Result<ReleaseManifest, String>,
    ) -> Result<(Plan, BTreeMap<String, Why>), String> {
        let selection = self.upgrade_selection(product, needs);
        let (mut plan, reasons) =
            self.build_with_release_metadata(product, &selection, needs, read)?;
        // A release upgrade may retire only instances actually recorded in
        // this profile. Inferred legacy selections are not deletion authority.
        let prior = self.ownership.recorded(product);
        plan.changes.retain(|change| {
            let Change::Remove { id, version } = change else {
                return true;
            };
            prior.is_some_and(|prior| {
                if self.parallel_component(id) {
                    prior
                        .versions
                        .get(id)
                        .is_some_and(|pins| pins.contains(version))
                } else {
                    prior.components(self.catalog).contains(id)
                }
            })
        });
        Ok((plan, reasons))
    }

    pub fn build(&self, product: &str, selection: &Selection) -> Result<Plan, String> {
        self.build_with_needs(product, selection, &self.historical(product))
            .map(|(plan, _)| plan)
    }

    pub(crate) fn build_with_needs(
        &self,
        product: &str,
        selection: &Selection,
        needs: &Needs,
    ) -> Result<(Plan, BTreeMap<String, Why>), String> {
        self.build_with_release_metadata(
            product,
            selection,
            needs,
            crate::plans::overview::read_release_manifest,
        )
    }

    pub(crate) fn build_with_release_metadata(
        &self,
        product: &str,
        selection: &Selection,
        needs: &Needs,
        read: impl FnMut(&str, &crate::sources::releases::Asset) -> Result<ReleaseManifest, String>,
    ) -> Result<(Plan, BTreeMap<String, Why>), String> {
        if self.catalog.product(product).is_none() {
            return Err("Product is not in the catalog.".into());
        }
        if self.target_version(product).is_none() {
            return Err("No compatible product release is available.".into());
        }

        // Manifest-declared component dependencies are mandatory for this
        // exact release, not for all releases sharing a workload.
        let mut effective = selection.clone();
        for id in std::mem::take(&mut effective.derived_components) {
            effective.checked.remove(&id);
        }
        let mut reasons = effective.reasons(self.catalog);
        for id in needs.requires.keys() {
            if self.catalog.component(id).is_some() && !reasons.contains_key(id) {
                effective.checked.insert(id.clone());
                effective.derived_components.insert(id.clone());
            }
        }
        let supported = needs.supported_components();
        if let Some(supported) = &supported {
            for (id, requirement) in supported {
                if self.catalog.component(id).is_none()
                    || semver::VersionReq::parse(requirement).is_err()
                {
                    return Err(format!("Invalid supported component {id}: {requirement}."));
                }
            }
        }
        let scoped_releases = super::version_scoped::expand(self, &mut effective, needs, read)?;
        let required = effective.reasons(self.catalog);
        reasons.extend(required);
        for id in needs.requires.keys() {
            if self.catalog.component(id).is_some() {
                reasons.insert(
                    id.clone(),
                    Why::RequiredBy {
                        component: product.into(),
                    },
                );
            }
        }
        let selection = &effective;
        let mut wanted = selection.components(self.catalog);
        wanted.insert(product.to_owned());
        let newest = self
            .newest
            .iter()
            .map(|(id, r)| (id.clone(), r.version.clone()))
            .collect();
        let mut ordinary = selection::changes(self.catalog, &wanted, self.installed, &newest);
        ordinary.retain(|c| !self.parallel_component(c.id()));
        // Retaining a receipt is not a successful installation if its declared files are absent.
        let mut archive_issues = Vec::new();
        for found in self
            .installed
            .iter()
            .filter(|f| wanted.contains(&f.id) && !self.parallel_component(&f.id))
        {
            if ordinary.iter().any(|change| change.id() == found.id) {
                continue;
            }
            if let Some(issue) = self.archive_issue(found) {
                if self.newest.get(&found.id).is_some_and(|release| {
                    release.version == found.version && !release.assets.is_empty()
                }) {
                    ordinary.push(Change::Install {
                        id: found.id.clone(),
                        version: found.version.clone(),
                    });
                } else {
                    archive_issues.push(format!(
                        "{} {}: {issue}. Repair or choose an available version.",
                        found.id, found.version
                    ));
                }
            }
        }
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
        normal.prune_automatic_versions();
        let mut plan = Plan {
            changes: Vec::new(),
            releases: BTreeMap::new(),
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            archive_issues,
            profile_versions: None,
            profile_instances: None,
            supported_components: supported,
            compatibility_releases: BTreeMap::new(),
            ownership: None,
        };
        let mut order = selection::in_order(self.catalog, &wanted);
        // Keep a working old editor until its replacement's dependencies
        // were installed successfully.
        if !needs.requires.is_empty() {
            order.retain(|id| id != product);
            order.push(product.into());
        }
        for id in order {
            if let Some(root) = self.catalog.rust_children_follow_family(&id) {
                let versions = normal
                    .versions
                    .get(&root.id)
                    .cloned()
                    .ok_or("Select a Rust toolchain version first.")?;
                normal.versions.insert(id.clone(), versions);
            }
            if self.parallel_component(&id) {
                self.add_release_instances(&id, &mut normal, &mut plan, needs)?;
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
        plan.profile_instances = Some(crate::plans::overview::scope_instances(
            self.catalog,
            product,
            &normal,
            self.installed,
            &plan.changes,
        ));
        plan.compatibility_releases.extend(scoped_releases);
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
        Ok((plan, reasons))
    }

    /// Prepare a target-specific APT transition. Existing components remain
    /// physically installed and the old product's ownership is not written.
    pub fn stage_apt_upgrade(
        &self,
        product: &str,
        from: &str,
        to: &str,
    ) -> Result<Option<AptTransition>, String> {
        self.stage_apt_upgrade_with(
            product,
            from,
            to,
            crate::plans::overview::read_release_manifest,
        )
    }

    pub(crate) fn stage_apt_upgrade_with(
        &self,
        product: &str,
        from: &str,
        to: &str,
        read: impl FnOnce(&str, &crate::sources::releases::Asset) -> Result<ReleaseManifest, String>,
    ) -> Result<Option<AptTransition>, String> {
        let mut future_inventory = self.installed.to_vec();
        let package = future_inventory
            .iter_mut()
            .find(|f| f.id == product && f.version == from && !f.managed)
            .ok_or("The installation plan changed. Review it and try again.")?;
        package.version = to.into();
        let future = Planning {
            catalog: self.catalog,
            installed: &future_inventory,
            newest: self.newest,
            parallel: self.parallel,
            ownership: self.ownership,
        };
        let needs = future.release_needs(product, read)?;
        if needs.requires.is_empty() && needs.supports.is_none() {
            return Ok(None);
        }
        // A system package update reconciles the complete existing
        // profile, including new workload dependencies. Keep compatible
        // ordinary tools in place during this stage: only a missing tool
        // or a new isolated version can safely be installed beforehand.
        let mut stage_newest = self.newest.clone();
        for found in self.installed.iter().filter(|found| {
            self.catalog.component(&found.id).is_some()
                && !self.parallel_component(&found.id)
                && self.compatible_pin(&found.id, &found.version, &needs)
        }) {
            if stage_newest
                .get(&found.id)
                .is_none_or(|r| r.version != found.version)
            {
                stage_newest.insert(found.id.clone(), Release::bare(&found.version));
            }
        }
        let future = Planning {
            newest: &stage_newest,
            ..future
        };
        let selection = future.upgrade_selection(product, &needs);
        let (mut stage, _) = future.build_upgrade_with_needs(
            product,
            &needs,
            crate::plans::overview::read_release_manifest,
        )?;
        if stage
            .changes
            .iter()
            .any(|change| matches!(change, Change::Update { .. }))
        {
            return Err("The system-managed upgrade requires replacing a non-isolated component before the package manager can succeed.".into());
        }
        let target = stage
            .ownership
            .take()
            .and_then(|own| own.selection)
            .unwrap_or(selection);
        let retirements = stage
            .changes
            .iter()
            .filter(|c| matches!(c, Change::Remove { .. }))
            .cloned()
            .collect();
        stage
            .changes
            .retain(|change| matches!(change, Change::Install { .. }));
        Ok(Some(AptTransition {
            stage,
            product: product.into(),
            from: from.into(),
            to: to.into(),
            previous: self.ownership.clone(),
            target,
            retirements,
        }))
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
            archive_issues: Vec::new(),
            profile_versions: None,
            profile_instances: None,
            supported_components: None,
            compatibility_releases: BTreeMap::new(),
            ownership: None,
        };
        crate::plans::overview::bind_profile(&mut plan, versions, self.newest, self.parallel);
        let instances = crate::plans::overview::scope_instances(
            self.catalog,
            product,
            &selection,
            self.installed,
            &plan.changes,
        );
        super::version_scoped::bind_retained(self, &mut plan, &instances);
        plan.profile_instances = Some(instances);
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

    pub(super) fn best_version(&self, id: &str, requirement: Option<&str>) -> Option<String> {
        let published = self
            .parallel
            .get(id)
            .into_iter()
            .flatten()
            .map(|r| &r.version)
            .chain(self.newest.get(id).map(|r| &r.version));
        let installed = self
            .installed
            .iter()
            .filter(|f| f.id == id && self.archive_issue(f).is_none())
            .map(|f| &f.version);
        published
            .chain(installed)
            .filter(|v| requirement.is_none_or(|req| meets(v, req)))
            .max_by(|a, b| crate::plans::compat::compare(a, b))
            .cloned()
    }

    fn add_release_instances(
        &self,
        id: &str,
        selection: &mut Selection,
        plan: &mut Plan,
        needs: &Needs,
    ) -> Result<(), String> {
        let requirement = needs.selection_requirement(id);
        let defaulted = !selection.versions.contains_key(id);
        if needs.requires.contains_key(id) && !defaulted {
            // SDK dependency versions alone must not replace the required
            // default tool of the editor. Independently pinned versions retain
            // the existing explicit-conflict behavior.
            let derived = selection.derived_versions.get(id);
            let versions = &selection.versions[id];
            if versions
                .iter()
                .all(|version| derived.is_some_and(|pins| pins.contains(version)))
                && !versions.iter().any(|version| {
                    requirement
                        .as_deref()
                        .is_none_or(|required| meets(version, required))
                })
            {
                let version = self
                    .best_version(id, requirement.as_deref())
                    .ok_or("Select at least one available component version.")?;
                selection
                    .versions
                    .entry(id.into())
                    .or_default()
                    .insert(version.clone());
                selection
                    .derived_versions
                    .entry(id.into())
                    .or_default()
                    .insert(version);
            }
        }
        self.add_instances(id, selection, plan, requirement.as_deref())?;
        if defaulted {
            if needs.requires.contains_key(id) {
                selection.record_derived_versions(id);
            } else {
                selection.record_automatic_versions(id);
            }
        }
        Ok(())
    }

    fn archive_issue(&self, found: &Found) -> Option<String> {
        self.catalog.component(&found.id)?.archive_issue(found)
    }

    fn add_instances(
        &self,
        id: &str,
        selection: &mut Selection,
        plan: &mut Plan,
        requirement: Option<&str>,
    ) -> Result<(), String> {
        // Explicit pins are never changed. For a fresh selection, use the
        // newest compatible installed/published version, not the global latest.
        let versions = selection
            .versions
            .entry(id.to_owned())
            .or_insert_with(|| self.best_version(id, requirement).into_iter().collect());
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
            let found = self
                .installed
                .iter()
                .find(|f| f.id == id && &f.version == version);
            let issue = found.and_then(|f| self.archive_issue(f));
            if found.is_some() && issue.is_none() {
                continue;
            }
            let release = self
                .parallel
                .get(id)
                .and_then(|list| list.iter().find(|r| &r.version == version));
            let Some(release) = release else {
                if let Some(issue) = issue {
                    plan.archive_issues.push(format!(
                        "{id} {version}: {issue}. Repair or choose an available version."
                    ));
                    continue;
                }
                return Err("Selected component version is not available.".into());
            };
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

    #[test]
    fn exact_release_needs_select_compatible_defaults_without_replacing_pins() {
        let catalog = Catalog::parse(r#"
[[group]]
id = "tools"
name = "Tools"
[[product]]
id = "editor"
name = "Editor"
description = ""
program = "editor"
workloads = ["work"]
historical_requirements = { "2.9.0" = { requires = { cli = ">=0.60, <0.61" } } }
source = { kind = "github", repo = "owner/editor", assets = {} }
[[product]]
id = "preview"
name = "Preview"
description = ""
program = "preview"
workloads = ["work"]
source = { kind = "github", repo = "owner/editor", assets = {} }
[[workload]]
id = "work"
name = "Work"
description = ""
required = ["cli"]
optional = ["analyzer"]
[[component]]
id = "cli"
name = "CLI"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "cli", executable = { name = "cli", version_prefix = "cli " } }
[[component]]
id = "analyzer"
name = "Analyzer"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "analyzer", executable = { name = "analyzer", version_prefix = "analyzer " } }
"#).unwrap();
        let mut old = found("editor", "2.9.0");
        old.managed = false; // APT-owned stable doesn't silently upgrade.
        let installed = [old, found("cli", "0.60.1"), found("cli", "0.61.0")];
        let mut new_release = Release::bare("3.0.0");
        new_release.assets.push(crate::sources::releases::Asset {
            name: RELEASE_MANIFEST.into(),
            url: "https://github.com/owner/editor/releases/download/v3.0.0/yog-release.json".into(),
            size: 1,
            sha256: Some("a".repeat(64)),
        });
        let newest = [
            ("editor".into(), new_release.clone()),
            ("preview".into(), new_release),
            ("cli".into(), Release::bare("0.61.0")),
            ("analyzer".into(), Release::bare("0.1.0")),
        ]
        .into();
        let parallel = [
            (
                "cli".into(),
                vec![Release::bare("0.61.0"), Release::bare("0.60.1")],
            ),
            ("analyzer".into(), vec![Release::bare("0.1.0")]),
        ]
        .into();
        let ownership = Ownership::default();
        let planning = Planning {
            catalog: &catalog,
            installed: &installed,
            newest: &newest,
            parallel: &parallel,
            ownership: &ownership,
        };
        // Old release has no descriptor in release inventory, but its owner
        // cap still applies even with the new CLI installed globally.
        let old = planning
            .build_for_release("editor", &Selection::default())
            .unwrap()
            .0;
        assert_eq!(old.profile_versions.as_ref().unwrap()["cli"], "0.60.1");
        assert!(
            !old.profile_versions
                .as_ref()
                .unwrap()
                .contains_key("analyzer")
        );
        assert!(
            crate::plans::overview::conflicts(&catalog, &old, &installed)
                .unwrap()
                .is_empty()
        );

        let descriptor: ReleaseManifest =
            serde_json::from_str(r#"{"requires":{"cli":">=0.61.0","analyzer":">=0.1.0"}}"#)
                .unwrap();
        let needs = planning
            .release_needs("preview", |repo, asset| {
                assert_eq!(repo, "owner/editor");
                assert_eq!(asset.name, RELEASE_MANIFEST);
                Ok(descriptor)
            })
            .unwrap();
        let (new, reasons) = planning
            .build_with_needs("preview", &Selection::default(), &needs)
            .unwrap();
        assert_eq!(new.profile_versions.as_ref().unwrap()["cli"], "0.61.0");
        assert_eq!(new.profile_versions.as_ref().unwrap()["analyzer"], "0.1.0");
        assert_eq!(
            new.changes.iter().map(Change::id).collect::<Vec<_>>(),
            ["analyzer", "preview"]
        );
        assert_eq!(
            reasons["analyzer"],
            Why::RequiredBy {
                component: "preview".into()
            }
        );

        // An explicitly pinned old profile may not be changed behind the UI.
        let explicit = Selection {
            versions: [("cli".into(), ["0.60.1".into()].into())].into(),
            ..Default::default()
        };
        let pinned = planning
            .build_with_needs("preview", &explicit, &needs)
            .unwrap()
            .0;
        assert_eq!(pinned.profile_versions.as_ref().unwrap()["cli"], "0.60.1");
        let transition = planning
            .stage_apt_upgrade_with("editor", "2.9.0", "3.0.0", |_, _| {
                serde_json::from_str(r#"{"requires":{"cli":">=0.61.0","analyzer":">=0.1.0"}}"#)
                    .map_err(|e| e.to_string())
            })
            .unwrap()
            .unwrap();
        assert!(transition.stage.ownership.is_none());
        assert_eq!(
            transition
                .stage
                .changes
                .iter()
                .map(Change::id)
                .collect::<Vec<_>>(),
            ["analyzer"]
        );
        let mut staged = installed.to_vec();
        staged.push(found("analyzer", "0.1.0"));
        // Simulates stage success, package failure: no ownership commit is available.
        assert!(transition.verify(&staged, &ownership, false).is_ok());
        assert!(transition.finish(&staged, &ownership).is_err());
        staged[0].version = "3.0.0".into();
        let committed = transition.finish(&staged, &ownership).unwrap();
        let target = committed.selection.unwrap();
        assert_eq!(target.versions["cli"], ["0.61.0".to_owned()].into());
        assert_eq!(target.versions["analyzer"], ["0.1.0".to_owned()].into());

        let explicit_new = Selection {
            versions: [("cli".into(), ["0.61.0".into()].into())].into(),
            ..Default::default()
        };
        let rejected = planning.build("editor", &explicit_new).unwrap();
        assert_eq!(
            crate::plans::overview::conflicts(&catalog, &rejected, &installed).unwrap()[0]
                .found
                .as_deref(),
            Some("0.61.0")
        );
    }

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
