//! The registry selects repository-owned manifests; only a complete validated
//! graph replaces the last-known-good catalog.

use super::catalog::{Catalog, Source};
use super::registry::{Registry, verified_asset};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use yog_home::Home;

pub const REGISTRY_ASSET: &str = "registry.toml";
const RESOLVED_CACHE: &str = "catalog-resolved.toml";

#[derive(Serialize, Deserialize)]
struct Snapshot {
    registry: Registry,
    catalog: Catalog,
}

impl Snapshot {
    fn read(path: &Path) -> Option<Self> {
        let snapshot: Self = toml::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        snapshot.registry.check().ok()?;
        snapshot.catalog.check().ok()?;
        (snapshot.catalog.revision == snapshot.registry.revision).then_some(snapshot)
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        let dir = path.parent().unwrap_or(path);
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Initial view, with no network I/O. An offline first run exposes only the
/// installer itself rather than inventing product or toolchain definitions.
pub fn cached(home: &Home) -> Catalog {
    Snapshot::read(&home.cache_dir().join(RESOLVED_CACHE))
        .map_or_else(Catalog::built_in, |s| s.catalog)
}

/// Refresh all fragments and replace the cache after validating the combined graph.
pub fn load(home: &Home) -> (Catalog, Option<String>) {
    let path = home.cache_dir().join(RESOLVED_CACHE);
    let previous = Snapshot::read(&path);
    let mut registry = Registry::built_in();
    if let Some(snapshot) = &previous
        && snapshot.registry.revision > registry.revision
    {
        registry = snapshot.registry.clone();
    }
    let mut problems = Vec::new();
    match refresh(&registry) {
        Ok(Some(newer)) => registry = newer,
        Ok(None) => {}
        Err(e) => problems.push(e),
    }
    let catalog = match registry.resolve() {
        Ok(catalog) => {
            let snapshot = Snapshot { registry, catalog };
            if let Err(e) = snapshot.write(&path) {
                problems.push(e);
            }
            snapshot.catalog
        }
        Err(e) => {
            problems.push(e);
            previous.map_or_else(|| registry.empty_catalog(), |s| s.catalog)
        }
    };
    let problem = (!problems.is_empty()).then(|| {
        format!(
            "The channel's catalog couldn't be refreshed: {}",
            problems.join("; ")
        )
    });
    (catalog, problem)
}

/// Older installer releases carry a flat catalog rather than a registry.
/// They must not replace the new registry or its repository identities.
fn refresh(current: &Registry) -> Result<Option<Registry>, String> {
    let Source::Github { repo, .. } = &current.installer.source else {
        return Ok(None);
    };
    let Some(latest) = super::releases::of(&current.installer.source)?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    let Some(asset) = latest.asset(REGISTRY_ASSET) else {
        return Ok(None);
    };
    let text = verified_asset(repo, asset)?;
    let value: toml::Value = toml::from_str(&text).map_err(|e| format!("catalog: {e}"))?;
    let revision = value
        .get("revision")
        .and_then(toml::Value::as_integer)
        .unwrap_or_default();
    if revision <= i64::from(current.revision) {
        return Ok(None);
    }
    Registry::parse(&text).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_only_accepts_a_valid_matching_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(RESOLVED_CACHE);
        let registry = Registry::built_in();
        let mut catalog = Catalog::test_catalog();
        catalog.revision = registry.revision;
        let mut snapshot = Snapshot { registry, catalog };
        snapshot.write(&path).unwrap();
        let reread = Snapshot::read(&path).unwrap();
        assert_eq!(
            serde_json::to_value(&reread.catalog).unwrap(),
            serde_json::to_value(&snapshot.catalog).unwrap()
        );
        snapshot.catalog.revision += 1;
        snapshot.write(&path).unwrap();
        assert!(Snapshot::read(&path).is_none());
    }
}
