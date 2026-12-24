use super::{command, maintenance::Lease};
use crate::install::Context;
use crate::plans::{
    compat::compare,
    ownership::{ExternalBinding, Ownership, OwnershipChange},
    selection::{Change, Selection},
};
use crate::sources::catalog::{Catalog, Component};
use std::collections::BTreeMap;
use yog_home::Home;
use yog_home::components::Components;

struct Binding<'a> {
    component: &'a Component,
    version: String,
}

impl Binding<'_> {
    fn lifecycle(&self) -> Result<&crate::catalog::Lifecycle, String> {
        self.component
            .lifecycle
            .as_ref()
            .ok_or("Missing lifecycle contract.".into())
    }
}

/// Controls only the explicitly selected product and exact managed versions.
/// It does not roll back an already committed installation on readiness failure.
pub struct Transition<'a> {
    product: String,
    stop: Vec<Binding<'a>>,
    start: Vec<Binding<'a>>,
    lease: Option<Lease>,
}

impl<'a> Transition<'a> {
    /// Build and validate the stop/start sets before any filesystem mutation.
    /// An empty target means product uninstall.
    pub fn prepare(
        catalog: &'a Catalog,
        product: &str,
        target: &BTreeMap<String, String>,
        changes: &[Change],
        home: &Home,
    ) -> Result<Self, String> {
        Self::prepare_with_ownership(catalog, product, target, changes, None, home)
    }

    /// The target ownership records relinquished pins and explicit external
    /// bindings. External binaries are never lifecycle-controlled.
    pub fn prepare_with_ownership(
        catalog: &'a Catalog,
        product: &str,
        target: &BTreeMap<String, String>,
        changes: &[Change],
        next: Option<&OwnershipChange>,
        home: &Home,
    ) -> Result<Self, String> {
        if catalog.product(product).is_none()
            || next.is_some_and(|change| change.product != product)
        {
            return Err("Service lifecycle profile is not a catalog product.".into());
        }
        let mut transition = Self {
            product: product.into(),
            stop: Vec::new(),
            start: Vec::new(),
            lease: None,
        };
        if !catalog.components.iter().any(|c| c.lifecycle.is_some()) {
            return Ok(transition);
        }
        transition.lease = Some(Lease::acquire(home, product)?);
        let receipts = Components::read(&home.components_file())?;
        let ownership = Ownership::read(home)?;
        let prior = ownership.recorded(product);
        let prior_external = ownership.recorded_external(product);
        let next_external = next.map_or(prior_external, |change| change.external.as_slice());
        let selection = next.and_then(|change| change.selection.as_ref());
        let target_ownership = !target.is_empty();
        if (target_ownership && !target.contains_key(product))
            || target
                .keys()
                .any(|id| id != product && catalog.product(id).is_some())
            || changes
                .iter()
                .any(|change| change.id() != product && catalog.product(change.id()).is_some())
        {
            return Err("Service lifecycle target does not match its own profile.".into());
        }
        for component in catalog.components.iter().filter(|c| c.lifecycle.is_some()) {
            let Some(lifecycle) = &component.lifecycle else {
                continue;
            };
            let wanted = target.get(&component.id).filter(|v| lifecycle.applies(v));
            let pins = prior.and_then(|s| s.versions.get(&component.id));
            let active = pins.and_then(|versions| versions.iter().max_by(|a, b| compare(a, b)));
            let physical = |version: &str| {
                changes
                    .iter()
                    .any(|change| touches(change, &component.id, version))
            };
            let profile_changed = changes.iter().any(|change| change.id() == product)
                || active != wanted
                || active.is_some_and(|version| physical(version))
                || lifecycle.watches.iter().any(|id| {
                    prior_external
                        .iter()
                        .filter(|binding| &binding.id == id)
                        .ne(next_external.iter().filter(|binding| &binding.id == id))
                })
                || watched_changed(
                    &lifecycle.watches,
                    prior,
                    catalog,
                    target,
                    changes,
                    &receipts,
                );
            if receipts.installed.iter().any(|r| {
                r.id == component.id
                    && lifecycle.applies(&r.version)
                    && physical(&r.version)
                    && !pins.is_some_and(|versions| versions.contains(&r.version))
            }) {
                return Err(format!(
                    "{}: select an exact managed service version for profile {product} before replacing or removing its files",
                    component.id
                ));
            }
            if pins.is_none() {
                verify_unpinned(
                    catalog,
                    product,
                    component,
                    prior,
                    wanted.map(String::as_str),
                    !target_ownership || changes.iter().any(|c| c.id() == product),
                    &receipts,
                )?;
            }
            // Every disrupted version in this exact profile, not another
            // profile's pin or a system-discovered executable.
            if let Some(pins) = pins {
                for version in pins.iter().filter(|v| lifecycle.applies(v)) {
                    let relinquished = selection.is_some_and(|selection| {
                        !selection
                            .versions
                            .get(&component.id)
                            .is_some_and(|v| v.contains(version))
                    });
                    if physical(version)
                        || !target_ownership
                        || relinquished
                        || (active == Some(version) && profile_changed)
                    {
                        if external_only(prior_external, &component.id, version, &receipts)
                            .is_some()
                        {
                            continue;
                        }
                        command::verify(home, component, version, &receipts)?;
                        transition.stop.push(Binding {
                            component,
                            version: version.clone(),
                        });
                    }
                }
            }
            if let Some(version) = wanted
                && lifecycle.start.is_some()
                && lifecycle
                    .start_requires
                    .iter()
                    .all(|id| target.contains_key(id))
                && (profile_changed || changes.is_empty())
            {
                // A new installation will be checked against its receipt after
                // commit. An already selected executable must be managed now.
                if !changes.iter().any(|c| installs(c, &component.id, version)) {
                    if let Some(binding) =
                        external_only(next_external, &component.id, version, &receipts)
                    {
                        if !binding.path.is_file() {
                            return Err(format!(
                                "{} {version}: selected external service executable is missing",
                                component.id
                            ));
                        }
                        continue;
                    }
                    command::verify(home, component, version, &receipts)?;
                }
                transition.start.push(Binding {
                    component,
                    version: version.clone(),
                });
            }
        }
        // Refuse to alter a file used by a different product's recorded pin.
        // Ordinary planner ownership already protects shared instances.
        transition.protect_shared(catalog, changes, &ownership, &receipts)?;
        Ok(transition)
    }

    fn protect_shared(
        &self,
        catalog: &Catalog,
        changes: &[Change],
        ownership: &Ownership,
        receipts: &Components,
    ) -> Result<(), String> {
        for receipt in &receipts.installed {
            let Some(component) = catalog.component(&receipt.id) else {
                continue;
            };
            if !service_related(catalog, component, &receipt.version)
                || !changes
                    .iter()
                    .any(|c| touches(c, &receipt.id, &receipt.version))
            {
                continue;
            }
            for product in catalog.products.iter().filter(|p| p.id != self.product) {
                let selected = ownership.recorded(&product.id);
                let is_installed = receipts.installed.iter().any(|r| r.id == product.id)
                    || crate::apt::installed(product, &crate::detect::RealSystem).is_some();
                if selected
                    .and_then(|s| s.versions.get(&receipt.id))
                    .is_some_and(|v| v.contains(&receipt.version))
                    || selected.is_some_and(|s| {
                        !s.versions.contains_key(&receipt.id)
                            && s.components(catalog).contains(&receipt.id)
                    })
                    || (is_installed && selected.is_none())
                {
                    return Err(format!(
                        "{} {} may still serve profile {}; its files cannot be replaced or removed",
                        receipt.id, receipt.version, product.id
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn stop(&self, ctx: &Context) -> Result<(), String> {
        for binding in &self.stop {
            ctx.cancel.check()?;
            command::invoke(
                ctx,
                binding.component,
                &binding.version,
                &self.product,
                "stop",
                &binding.lifecycle()?.stop,
            )
            .map_err(|e| format!("Service stop failed before installation changes: {e}"))?;
        }
        ctx.cancel.check()
    }

    pub fn start(mut self, ctx: &Context) -> Result<(), String> {
        // Profile receipt is now committed. Release maintenance exclusion
        // before the provider attempts its own startup.
        drop(self.lease.take());
        for binding in &self.start {
            let contract = binding.lifecycle()?;
            let result = ctx
                .cancel
                .check()
                .and_then(|()| {
                    command::invoke(
                        ctx,
                        binding.component,
                        &binding.version,
                        &self.product,
                        "start",
                        contract.start.as_deref().unwrap_or_default(),
                    )
                })
                .and_then(|()| {
                    command::invoke(
                        ctx,
                        binding.component,
                        &binding.version,
                        &self.product,
                        "health",
                        contract.health.as_deref().unwrap_or_default(),
                    )
                });
            result.map_err(|e| {
                format!("Installation and profile selection committed; service not ready: {e}")
            })?;
        }
        Ok(())
    }

    /// Unscoped stages can install a new isolated version, not mutate a
    /// currently installed version without establishing its profile scope.
    pub(crate) fn check_unscoped(
        catalog: &Catalog,
        changes: &[Change],
        home: &Home,
    ) -> Result<(), String> {
        let receipts = Components::read(&home.components_file())?;
        for receipt in receipts.installed {
            if catalog
                .component(&receipt.id)
                .is_some_and(|c| service_related(catalog, c, &receipt.version))
                && changes
                    .iter()
                    .any(|c| touches(c, &receipt.id, &receipt.version))
            {
                return Err(format!(
                    "{} {}: service modification requires an explicit product profile",
                    receipt.id, receipt.version
                ));
            }
        }
        Ok(())
    }
}

// A managed receipt always takes precedence, including a broken receipt:
// never mask the latter with an externally detected executable.
fn external_only<'a>(
    bindings: &'a [ExternalBinding],
    id: &str,
    version: &str,
    receipts: &Components,
) -> Option<&'a ExternalBinding> {
    if receipts
        .installed
        .iter()
        .any(|r| r.id == id && r.version == version)
    {
        return None;
    }
    bindings.iter().find(|binding| {
        binding.id == id && binding.version == version && binding.path.is_absolute()
    })
}

fn touches(change: &Change, id: &str, version: &str) -> bool {
    change.id() == id
        && match change {
            Change::Update { from, to, .. } => from == version || to == version,
            _ => change.version() == version,
        }
}

fn installs(change: &Change, id: &str, version: &str) -> bool {
    change.id() == id && change.version() == version && !matches!(change, Change::Remove { .. })
}

fn watched_changed(
    watches: &[String],
    prior: Option<&crate::selection::Selection>,
    catalog: &Catalog,
    target: &BTreeMap<String, String>,
    changes: &[Change],
    receipts: &Components,
) -> bool {
    let owned = prior
        .map(|selection| selection.components(catalog))
        .unwrap_or_default();
    watches.iter().any(|id| {
        let old = if owned.contains(id) {
            prior
                .and_then(|s| s.versions.get(id))
                .and_then(|v| v.iter().max_by(|a, b| compare(a, b)))
                .or_else(|| {
                    receipts
                        .installed
                        .iter()
                        .filter(|r| r.id == *id)
                        .map(|r| &r.version)
                        .max_by(|a, b| compare(a, b))
                })
        } else {
            None
        };
        let next = target.get(id);
        old != next
            || changes.iter().any(|c| {
                old.is_some_and(|v| touches(c, id, v)) || next.is_some_and(|v| touches(c, id, v))
            })
    })
}

fn service_related(catalog: &Catalog, component: &Component, version: &str) -> bool {
    component
        .lifecycle
        .as_ref()
        .is_some_and(|lifecycle| lifecycle.applies(version))
        || catalog
            .components
            .iter()
            .filter_map(|c| c.lifecycle.as_ref())
            .any(|lifecycle| lifecycle.watches.contains(&component.id))
}

/// Old unpinned profiles predate the service contract. Do not guess which
/// installed executable to stop on their behalf. Adoption of the sole matching
/// version without replacing the product is safe; destructive transitions need
/// an explicit prior version receipt.
fn verify_unpinned(
    catalog: &Catalog,
    product: &str,
    component: &Component,
    prior: Option<&Selection>,
    wanted: Option<&str>,
    replacing_product: bool,
    receipts: &Components,
) -> Result<(), String> {
    let Some(product_entry) = catalog.product(product) else {
        return Ok(());
    };
    let installed_product = receipts
        .newest(product)
        .map(|p| p.version.clone())
        .or_else(|| {
            crate::apt::installed(product_entry, &crate::detect::RealSystem).map(|p| p.version)
        });
    let Some(product_version) = installed_product else {
        return Ok(());
    };
    if prior.is_some_and(|s| !s.components(catalog).contains(&component.id)) {
        return Ok(());
    }
    let historical = product_entry
        .historical_requirements
        .get(&product_version)
        .and_then(|needs| needs.requires.get(&component.id));
    let candidates: Vec<_> = receipts
        .installed
        .iter()
        .filter(|r| {
            r.id == component.id
                && component
                    .lifecycle
                    .as_ref()
                    .is_some_and(|l| l.applies(&r.version))
                && historical.is_none_or(|req| crate::plans::compat::meets(&r.version, req))
        })
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let switching = wanted.is_some()
        && (candidates.len() != 1 || Some(candidates[0].version.as_str()) != wanted);
    if replacing_product || switching {
        return Err(format!(
            "{}: existing profile {product} has no exact prior service version; pin its current version before changing the profile or explicitly stop it using the matching executable",
            component.id
        ));
    }
    Ok(())
}
