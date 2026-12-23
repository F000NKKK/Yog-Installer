//! Repository-owned catalog composition. The registry does not contain component definitions.

use super::catalog::{
    Catalog, Component, Group, Installer, Product, ReleaseChannel, Source, Workload,
};
use super::releases::{self, Asset};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const BUILT_IN: &str = include_str!("../../../../catalog/registry.toml");
const SCHEMA: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registry {
    schema: u32,
    pub revision: u32,
    pub installer: Installer,
    #[serde(rename = "repository")]
    repositories: Vec<Repository>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Repository {
    repo: String,
    asset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<ReleaseChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bootstrap: Option<Bootstrap>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bootstrap {
    commit: String,
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fragment {
    schema: u32,
    #[serde(default, rename = "group")]
    groups: Vec<Group>,
    #[serde(default, rename = "product")]
    products: Vec<Product>,
    #[serde(default, rename = "workload")]
    workloads: Vec<Workload>,
    #[serde(default, rename = "component")]
    components: Vec<Component>,
}

fn segment(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl Repository {
    fn valid(&self) -> bool {
        let repo = self.repo.split('/').collect::<Vec<_>>();
        repo.len() == 2
            && repo.into_iter().all(segment)
            && segment(&self.asset)
            && self.bootstrap.as_ref().is_none_or(|b| {
                b.commit.len() == 40
                    && b.commit.bytes().all(|c| c.is_ascii_hexdigit())
                    && b.path.split('/').all(segment)
            })
    }

    fn fetch(&self) -> Result<String, String> {
        let source = Source::Github {
            repo: self.repo.clone(),
            assets: BTreeMap::new(),
            channel: self.channel.clone(),
            system: None,
        };
        let latest = releases::of(&source);
        if let Ok(list) = &latest
            && let Some(asset) = list.first().and_then(|r| r.asset(&self.asset))
        {
            return verified_asset(&self.repo, asset);
        }
        if let Some(b) = &self.bootstrap {
            let url = format!(
                "https://raw.githubusercontent.com/{}/{}/{}",
                self.repo, b.commit, b.path
            );
            return read_manifest(&url);
        }
        latest?;
        Err(format!(
            "catalog: {} has no manifest asset {}",
            self.repo, self.asset
        ))
    }
}

fn read_manifest(url: &str) -> Result<String, String> {
    use std::io::Read;
    let response = super::http::ok(
        url,
        super::http::agent()
            .get(url)
            .call()
            .map_err(|e| format!("{url}: {e}"))?,
    )?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(format!("catalog: manifest exceeds size limit: {url}"));
    }
    String::from_utf8(bytes).map_err(|e| format!("{url}: {e}"))
}

/// Only the approved repository's release asset, with GitHub's published digest.
pub(crate) fn verified_asset(repo: &str, asset: &Asset) -> Result<String, String> {
    let prefix = format!("https://github.com/{repo}/releases/download/");
    if !asset.url.starts_with(&prefix) || asset.size > MAX_MANIFEST_BYTES as u64 {
        return Err(format!(
            "catalog: invalid asset origin or size: {}",
            asset.name
        ));
    }
    let text = read_manifest(&asset.url)?;
    verify_asset_text(asset, &text)?;
    Ok(text)
}

fn verify_asset_text(asset: &Asset, text: &str) -> Result<(), String> {
    let digest = super::http::hex(&Sha256::digest(text.as_bytes()));
    if !asset
        .sha256
        .as_deref()
        .is_some_and(|expected| expected.eq_ignore_ascii_case(&digest))
    {
        return Err(format!("catalog: digest mismatch: {}", asset.name));
    }
    Ok(())
}

impl Registry {
    pub fn parse(text: &str) -> Result<Self, String> {
        let registry: Self = toml::from_str(text).map_err(|e| format!("catalog: {e}"))?;
        registry.check()?;
        Ok(registry)
    }

    pub fn built_in() -> Self {
        Self::parse(BUILT_IN).expect("invalid bundled catalog registry")
    }

    pub fn check(&self) -> Result<(), String> {
        if self.schema != SCHEMA || self.repositories.is_empty() {
            return Err(format!(
                "catalog: unsupported registry schema {}",
                self.schema
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for entry in &self.repositories {
            if !entry.valid() || !seen.insert((&entry.repo, &entry.asset)) {
                return Err(format!(
                    "catalog: invalid or duplicate repository {}",
                    entry.repo
                ));
            }
        }
        Ok(())
    }

    pub fn empty_catalog(&self) -> Catalog {
        Catalog {
            revision: self.revision,
            installer: Some(self.installer.clone()),
            ..Default::default()
        }
    }

    pub fn resolve(&self) -> Result<Catalog, String> {
        self.assemble(Repository::fetch)
    }

    /// Compose once, then validate the entire graph, including cross-repository edges.
    fn assemble(
        &self,
        mut fetch: impl FnMut(&Repository) -> Result<String, String>,
    ) -> Result<Catalog, String> {
        let mut result = self.empty_catalog();
        for entry in &self.repositories {
            let text = fetch(entry)?;
            let fragment: Fragment =
                toml::from_str(&text).map_err(|e| format!("catalog: {}: {e}", entry.repo))?;
            if fragment.schema != SCHEMA {
                return Err(format!(
                    "catalog: unsupported fragment schema in {}",
                    entry.repo
                ));
            }
            result.groups.extend(fragment.groups);
            result.products.extend(fragment.products);
            result.workloads.extend(fragment.workloads);
            result.components.extend(fragment.components);
        }
        result.check()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GROUP: &str = r#"
schema = 1
[[group]]
id = "tooling"
name = "Tools"
[[component]]
id = "compiler"
name = "Compiler"
localized = { ru = { name = "Компилятор" }, "zh-CN" = { name = "编译器" } }
description = ""
group = "tooling"
source = { kind = "rustup", toolchain = "1.99.0" }
"#;
    const PRODUCT: &str = r#"
schema = 1
[[workload]]
id = "custom-workload"
name = "Custom workload"
description = ""
required = ["compiler"]
[[product]]
id = "custom-product"
name = "Custom product"
description = ""
workloads = ["custom-workload"]
program = "tool"
source = { kind = "crate", name = "tool" }
"#;
    #[test]
    fn verified_metadata_must_match_published_digest() {
        let text = r#"{"requires":{}}"#;
        let mut asset = Asset {
            name: "yog-release.json".into(),
            url: "https://github.com/owner/repo/releases/download/v1/yog-release.json".into(),
            size: text.len() as u64,
            sha256: Some(super::super::http::hex(&Sha256::digest(text.as_bytes()))),
        };
        assert!(verify_asset_text(&asset, text).is_ok());
        assert!(verify_asset_text(&asset, "{}").is_err());
        asset.sha256 = None;
        assert!(verify_asset_text(&asset, text).is_err());
    }

    #[test]
    fn owner_localized_text_survives_composition_cache_and_views() {
        let mut fragments = [PRODUCT, GROUP].into_iter();
        let catalog = Registry::built_in()
            .assemble(|_| Ok(fragments.next().unwrap().into()))
            .unwrap();
        let component = catalog.component("compiler").unwrap();
        assert_eq!(
            component.localized["ru"].name.as_deref(),
            Some("Компилятор")
        );
        let cache = toml::to_string(&catalog).unwrap();
        let restored = Catalog::parse(&cache).unwrap();
        let views =
            crate::plans::overview::components(&restored, &[], &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(views[0].localized["zh-CN"].name.as_deref(), Some("编译器"));
    }

    #[test]
    fn registry_composes_repository_owned_cross_references() {
        let registry = Registry::built_in();
        assert!(registry.empty_catalog().products.is_empty());
        let mut fragments = [PRODUCT, GROUP].into_iter();
        let catalog = registry
            .assemble(|_| Ok(fragments.next().unwrap().into()))
            .unwrap();
        assert!(catalog.product("custom-product").is_some());
        assert_eq!(catalog.rust_toolchain_for("compiler"), Some("1.99.0"));
        let mut duplicate = [GROUP, GROUP].into_iter();
        assert!(
            registry
                .assemble(|_| Ok(duplicate.next().unwrap().into()))
                .is_err()
        );
        let mut missing = [PRODUCT, "schema = 1"].into_iter();
        assert!(
            registry
                .assemble(|_| Ok(missing.next().unwrap().into()))
                .is_err()
        );
    }

    #[test]
    fn registry_rejects_cyclic_dependencies_across_fragments() {
        let registry = Registry::built_in();
        let first = GROUP.replace("source = { kind", "requires = [\"other\"]\nsource = { kind");
        let second = r#"
schema = 1
[[component]]
id = "other"
name = "Other"
description = ""
group = "tooling"
requires = ["compiler"]
source = { kind = "crate", name = "other" }
"#;
        let mut fragments = [first.as_str(), second].into_iter();
        assert!(
            registry
                .assemble(|_| Ok(fragments.next().unwrap().into()))
                .unwrap_err()
                .contains("cyclic")
        );
    }

    #[test]
    #[ignore = "requires public repository access"]
    fn real_repository_fragments_form_a_valid_catalog() {
        let catalog = Registry::built_in().resolve().unwrap();
        assert!(!catalog.products.is_empty());
        assert!(!catalog.components.is_empty());
        catalog.check().unwrap();
    }

    #[test]
    #[ignore = "requires downloaded pinned repository fragments"]
    fn downloaded_repository_fragments_reconstruct_the_current_product_catalog() {
        let registry = Registry::built_in();
        let directory =
            std::path::PathBuf::from(std::env::var("YOG_CATALOG_TEST_FRAGMENT_DIR").unwrap());
        let actual = registry
            .assemble(|entry| {
                let name = format!("{}.toml", entry.repo.replace('/', "_"));
                std::fs::read_to_string(directory.join(name)).map_err(|e| e.to_string())
            })
            .unwrap();
        // The common test fixture deliberately exercises pre-parallel
        // receipts; this snapshot tracks the current owner graph instead.
        let mut expected = Catalog::parse(include_str!(
            "../../../../catalog/test-current-fixture.toml"
        ))
        .unwrap();
        expected.revision = registry.revision;
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    #[test]
    fn registry_rejects_path_escape_and_unpinned_bootstrap() {
        assert!(
            Registry::parse(&BUILT_IN.replace("installer/catalog.toml", "../catalog.toml"))
                .is_err()
        );
        let mut registry = Registry::built_in();
        registry.repositories[0].bootstrap.as_mut().unwrap().commit = "master".into();
        assert!(registry.check().is_err());
        registry.repositories[0].repo = "https://example.com/o/r".into();
        assert!(registry.check().is_err());
    }
}
