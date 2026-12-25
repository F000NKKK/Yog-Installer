//! The catalog (the channel): products, workloads, components and their
//! groups, and where each component is published. See `catalog/registry.toml`.

pub use super::lifecycle::Lifecycle;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The catalog this Installer was built with.
#[cfg(test)]
pub const TEST_CATALOG: &str = include_str!("../../../../catalog/test-fixture.toml");

/// Where a component's versions are published, and so how it's installed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Source {
    /// A GitHub repo's releases; per platform tag, the asset whose name ends so.
    Github {
        repo: String,
        assets: BTreeMap<String, String>,
        /// A product's delivery channel; unfiltered components may use previews.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<ReleaseChannel>,
        /// A package running on the system's own libraries, taken instead
        /// where the system has them (see [`SystemPackage`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        system: Option<SystemPackage>,
    },
    /// A GitHub repo's release tags, installed from the tag's source.
    Git { repo: String },
    /// A crates.io crate, `cargo install`ed.
    Crate {
        name: String,
        /// Optional executable identity declared by the publishing repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        executable: Option<CrateExecutable>,
    },
    /// A Rust toolchain, through rustup.
    Rustup { toolchain: String },
    /// An independently installable Rust toolchain component, through rustup.
    RustComponent {
        toolchain: String,
        component: String,
        /// Optional read-only verification beyond the rustup receipt.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        probe: Option<RustComponentProbe>,
    },
    /// Rust targets of a toolchain, through rustup.
    RustTargets {
        toolchain: String,
        targets: Vec<String>,
    },
    /// A Temurin JDK of a Java major version, from Adoptium.
    Adoptium { major: u32 },
    /// The newest stable zig, from ziglang.org.
    Zig,
}

/// A repository-declared distribution channel, independent of product identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ReleaseChannel {
    Stable,
    PrereleasePrefix { prefix: String },
}

impl ReleaseChannel {
    pub fn accepts(&self, version: &str, prerelease: bool) -> bool {
        match self {
            Self::Stable => {
                !prerelease && semver::Version::parse(version).is_ok_and(|v| v.pre.is_empty())
            }
            Self::PrereleasePrefix { prefix } => {
                prerelease && !prefix.is_empty() && version.starts_with(prefix)
            }
        }
    }
}

/// Read-only rustup verification, defined by the component's catalog entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RustComponentProbe {
    Version { binary: String, prefix: String },
    SysrootFile { path: String },
}

impl RustComponentProbe {
    fn valid(&self) -> bool {
        match self {
            Self::Version { binary, prefix } => {
                valid_binary(binary) && !prefix.trim().is_empty() && !prefix.contains(['\r', '\n'])
            }
            Self::SysrootFile { path } => path.split('/').all(|segment| {
                !segment.is_empty()
                    && segment != "."
                    && segment != ".."
                    && segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            }),
        }
    }
}

fn valid_binary(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// The executable and version output contract of a Cargo package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrateExecutable {
    pub name: String,
    pub version_prefix: String,
}

impl CrateExecutable {
    fn valid(&self) -> bool {
        valid_binary(&self.name)
            && !self.version_prefix.trim().is_empty()
            && !self.version_prefix.contains(['\r', '\n'])
    }

    pub fn version(&self, output: &str) -> Option<String> {
        let version = output.trim().strip_prefix(&self.version_prefix)?;
        semver::Version::parse(version).ok()?;
        Some(version.to_owned())
    }
}

/// A package of a product built against the system's libraries (a Linux
/// `.deb`'s program): the system's WebKit and GStreamer, not the older
/// ones an AppImage carries, which break against the system's plugins
/// (sound dying on Bluetooth outputs, no GPU compositing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemPackage {
    /// Per platform tag, the asset whose name ends so.
    pub assets: BTreeMap<String, String>,
    /// The libraries (sonames) the system must have for it.
    pub needs: Vec<String>,
    /// Optional system-owned Debian package identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debian: Option<DebianPackage>,
}

/// Data that identifies a package and its release asset, not a command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebianPackage {
    pub package: String,
    pub asset_prefix: String,
    pub tag_prefix: String,
}

impl DebianPackage {
    pub fn valid(&self) -> bool {
        self.package
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && self.package.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.')
            })
            && self
                .asset_prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            && self
                .tag_prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    }
}

impl Source {
    /// How the name of the asset this platform installs ends, if any: the
    /// system package's where it fits.
    pub fn asset_suffix(&self) -> Option<&str> {
        let Source::Github { assets, system, .. } = self else {
            return None;
        };
        let host = yog_ids::platform::host_tag();
        system
            .as_ref()
            .filter(|s| crate::machine::platform::has_libraries(&s.needs))
            .and_then(|s| s.assets.get(&host))
            .or_else(|| assets.get(&host))
            .map(String::as_str)
    }
}

/// Optional display text owned by the repository defining an entry.
/// It never changes component identity or participates in dependency resolution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizedText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

pub type LocalizedTexts = BTreeMap<String, LocalizedText>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
    pub description: String,
    pub workloads: Vec<String>,
    /// The program that starts it (on macOS, the `.app` inside its package).
    pub program: String,
    /// Its icon (a PNG's URL), for its card and its desktop entry.
    #[serde(default)]
    pub icon: Option<String>,
    /// Additional requirements for exact previously published release versions.
    /// A repository may tighten historical contracts without replacing their assets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub historical_requirements: BTreeMap<String, crate::plans::compat::Needs>,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workload {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
    pub description: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// Always installed with the workload.
    pub required: Vec<String>,
    /// Checked by default, can be unchecked.
    #[serde(default)]
    pub recommended: Vec<String>,
    /// Unchecked by default.
    #[serde(default)]
    pub optional: Vec<String>,
}

impl Workload {
    /// Its components: required, then recommended, then optional.
    pub fn components(&self) -> impl Iterator<Item = &String> {
        self.required
            .iter()
            .chain(&self.recommended)
            .chain(&self.optional)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub localized: LocalizedTexts,
    pub description: String,
    pub group: String,
    /// Components it can't work without.
    #[serde(default)]
    pub requires: Vec<String>,
    /// A selected component below this compatibility floor must be upgraded,
    /// even if it was installed before Yog Installer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_version: Option<String>,
    /// Keep independently installed versions side by side rather than replacing them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parallel_versions: bool,
    /// Each selected instance supplies exact independent dependency versions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub version_scoped_requirements: bool,
    /// Additional exact Rustup channels supported by this toolchain family.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_toolchains: Vec<String>,
    /// Relative regular files expected in an unpacked GitHub release archive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_required_files: Vec<String>,
    /// Optional control protocol for this component’s exact isolated versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Lifecycle>,
    pub source: Source,
}

impl Component {
    /// A managed receipt is retained even when its archive is incomplete.
    pub fn archive_issue(&self, found: &crate::machine::detect::Found) -> Option<String> {
        if !found.managed {
            return None;
        }
        crate::install::archive_health::verify(found.path.as_deref(), &self.archive_required_files)
            .err()
    }
}

/// Yog Installer itself, as a product of its own channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installer {
    pub name: String,
    pub program: String,
    pub source: Source,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    /// Which is newer, of two catalogs.
    #[serde(default)]
    pub revision: u32,
    pub installer: Option<Installer>,
    #[serde(default, rename = "group")]
    pub groups: Vec<Group>,
    #[serde(default, rename = "product")]
    pub products: Vec<Product>,
    #[serde(default, rename = "workload")]
    pub workloads: Vec<Workload>,
    #[serde(default, rename = "component")]
    pub components: Vec<Component>,
}

impl Catalog {
    /// Reads and checks a catalog.
    pub fn parse(text: &str) -> Result<Self, String> {
        let catalog: Self = toml::from_str(text).map_err(|e| format!("catalog: {e}"))?;
        catalog.check()?;
        Ok(catalog)
    }

    /// Initial catalog contains only the embedded registry's self-installer.
    pub fn built_in() -> Self {
        super::registry::Registry::built_in().empty_catalog()
    }

    #[cfg(test)]
    pub(crate) fn test_catalog() -> Self {
        Self::parse(TEST_CATALOG).expect("catalog fixture")
    }

    pub fn product(&self, id: &str) -> Option<&Product> {
        self.products.iter().find(|p| p.id == id)
    }

    pub fn workload(&self, id: &str) -> Option<&Workload> {
        self.workloads.iter().find(|w| w.id == id)
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    /// The Rust channel selected by this component's own dependency graph.
    /// No global Rust component ID is assumed.
    pub fn rust_toolchain_for(&self, id: &str) -> Option<&str> {
        let mut channels = self.rust_toolchains_for(id).into_iter();
        let first = channels.next()?;
        channels.next().is_none().then_some(first)
    }

    fn rust_toolchains_for(&self, id: &str) -> BTreeSet<&str> {
        let mut channels = BTreeSet::new();
        let mut visited = HashSet::new();
        let mut pending = self.component(id).into_iter().collect::<Vec<_>>();
        while let Some(component) = pending.pop() {
            if !visited.insert(&component.id) {
                continue;
            }
            if let Source::Rustup { toolchain } = &component.source {
                channels.insert(toolchain.as_str());
            }
            pending.extend(
                component
                    .requires
                    .iter()
                    .filter_map(|id| self.component(id)),
            );
        }
        channels
    }

    /// The unique Rustup family reached through this component's graph.
    pub fn rust_family_for(&self, id: &str) -> Option<&Component> {
        let mut roots = BTreeSet::new();
        let mut visited = HashSet::new();
        let mut pending = self.component(id).into_iter().collect::<Vec<_>>();
        while let Some(component) = pending.pop() {
            if !visited.insert(&component.id) {
                continue;
            }
            if matches!(component.source, Source::Rustup { .. }) {
                roots.insert(component.id.as_str());
            }
            pending.extend(
                component
                    .requires
                    .iter()
                    .filter_map(|id| self.component(id)),
            );
        }
        if roots.len() != 1 {
            return None;
        }
        self.component(roots.into_iter().next()?)
    }

    /// Exact declared versions for parallel Rust components. Their family
    /// owns the list; targets and extra tools never define it independently.
    pub fn rust_versions_for(&self, id: &str) -> Vec<String> {
        let Some(root) = self.rust_family_for(id).filter(|c| c.parallel_versions) else {
            return Vec::new();
        };
        let Source::Rustup { toolchain } = &root.source else {
            return Vec::new();
        };
        let mut versions = root.supported_toolchains.clone();
        versions.push(toolchain.clone());
        versions.sort_by(|a, b| crate::plans::compat::compare(b, a));
        versions.dedup();
        versions
    }

    /// Extra Rust components follow the selected version set of their compiler.
    pub fn rust_children_follow_family(&self, id: &str) -> Option<&Component> {
        let component = self.component(id)?;
        if !component.parallel_versions
            || !matches!(
                component.source,
                Source::RustTargets { .. } | Source::RustComponent { .. }
            )
        {
            return None;
        }
        self.rust_family_for(id)
    }

    fn check_parallel_rust(&self) -> Result<(), String> {
        let mut known = BTreeMap::<String, &str>::new();
        for c in &self.components {
            if let Source::Rustup { toolchain } = &c.source {
                let mut versions = c.supported_toolchains.clone();
                versions.push(toolchain.clone());
                if c.parallel_versions
                    && versions
                        .iter()
                        .any(|v| semver::Version::parse(v).is_err() || v.contains(['-', '+']))
                {
                    return Err(
                        "catalog: parallel Rust toolchains must be exact stable versions".into(),
                    );
                }
                for version in versions {
                    if let Some(other) = known.insert(version, &c.id)
                        && other != c.id
                        && (c.parallel_versions
                            || self.component(other).is_some_and(|c| c.parallel_versions))
                    {
                        return Err("catalog: parallel Rust toolchain families overlap".into());
                    }
                }
            }
            if !c.supported_toolchains.is_empty()
                && (!c.parallel_versions || !matches!(c.source, Source::Rustup { .. }))
            {
                return Err(
                    "catalog: Rust version lists belong to parallel toolchain families".into(),
                );
            }
            if matches!(
                c.source,
                Source::RustTargets { .. } | Source::RustComponent { .. }
            ) {
                let family = self.rust_family_for(&c.id);
                if c.parallel_versions != family.is_some_and(|root| root.parallel_versions) {
                    return Err(
                        "catalog: Rust extras must follow their toolchain family's version policy"
                            .into(),
                    );
                }
            }
        }
        self.check_parallel_rust_extras()
    }

    fn check_parallel_rust_extras(&self) -> Result<(), String> {
        let mut identities = BTreeSet::new();
        for component in &self.components {
            let Some(root) = self.rust_children_follow_family(&component.id) else {
                continue;
            };
            let (kind, values): (&str, &[String]) = match &component.source {
                Source::RustComponent { component, .. } => {
                    ("component", std::slice::from_ref(component))
                }
                Source::RustTargets { targets, .. } => ("target", targets),
                _ => continue,
            };
            for value in values {
                if !identities.insert((root.id.as_str(), kind, value.as_str())) {
                    return Err(
                        "catalog: parallel Rust extras overlap within a toolchain family".into(),
                    );
                }
            }
        }
        Ok(())
    }

    /// Reject cyclic dependencies before the planner can traverse them.
    fn check_cycles(&self) -> Result<(), String> {
        let mut counts = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for component in &self.components {
            let id = component.id.as_str();
            counts.insert(id, component.requires.len());
            for required in &component.requires {
                dependents.entry(required.as_str()).or_default().push(id);
            }
        }
        let mut ready: Vec<_> = counts
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            visited += 1;
            for dependent in dependents.get(id).into_iter().flatten() {
                if let Some(count) = counts.get_mut(dependent) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(dependent);
                    }
                }
            }
        }
        if visited != self.components.len() {
            return Err(format!(
                "catalog: cyclic component dependencies ({visited}/{} resolved)",
                self.components.len()
            ));
        }
        Ok(())
    }

    /// Ids are unique and every reference names something there.
    pub(crate) fn check(&self) -> Result<(), String> {
        for (id, source) in self
            .products
            .iter()
            .map(|p| (&p.id, &p.source))
            .chain(self.components.iter().map(|c| (&c.id, &c.source)))
        {
            if let Source::Crate {
                executable: Some(executable),
                ..
            } = source
                && !executable.valid()
            {
                return Err(format!("catalog: {id} has an invalid executable identity"));
            }
            if let Source::RustComponent {
                probe: Some(probe), ..
            } = source
                && !probe.valid()
            {
                return Err(format!("catalog: {id} has an invalid verification probe"));
            }
        }
        for component in &self.components {
            if !component.archive_required_files.is_empty()
                && (!matches!(&component.source, Source::Github { assets, system: None, .. }
                    if !assets.is_empty() && assets.values().all(|name| crate::install::archive::Kind::of(name).is_some()))
                    || !crate::install::archive_health::valid_paths(
                        &component.archive_required_files,
                    ))
            {
                return Err(format!(
                    "catalog: {} has invalid required archive files",
                    component.id
                ));
            }
            if component.version_scoped_requirements
                && (!component.parallel_versions
                    || !matches!(component.source, Source::Github { .. } | Source::Git { .. })
                    || component.requires.is_empty()
                    || component
                        .requires
                        .iter()
                        .any(|id| !self.component(id).is_some_and(|c| c.parallel_versions)))
            {
                return Err(format!(
                    "catalog: {} has invalid version-scoped dependencies",
                    component.id
                ));
            }
        }
        for component in &self.components {
            if component
                .lifecycle
                .as_ref()
                .is_some_and(|lifecycle| !lifecycle.valid(component))
            {
                return Err(format!(
                    "catalog: {} has an invalid service lifecycle",
                    component.id
                ));
            }
        }
        for component in &self.components {
            if let Some(lifecycle) = &component.lifecycle {
                let mut watched = HashSet::new();
                if lifecycle.watches.iter().any(|id| {
                    id == &component.id || self.component(id).is_none() || !watched.insert(id)
                }) {
                    return Err(format!(
                        "catalog: {} has an invalid watched service component",
                        component.id
                    ));
                }
            }
        }
        let mut debian_packages = HashSet::new();
        for product in &self.products {
            if let Source::Github {
                system: Some(system),
                ..
            } = &product.source
                && let Some(debian) = &system.debian
                && (!debian.valid()
                    || !debian_packages.insert(&debian.package)
                    || crate::machine::apt::descriptor(product).is_none())
            {
                return Err(format!(
                    "catalog: {} has an invalid or duplicate Debian package identity",
                    product.id
                ));
            }
        }
        let mut ids = HashSet::new();
        let all = self
            .groups
            .iter()
            .map(|g| &g.id)
            .chain(self.products.iter().map(|p| &p.id));
        let all = all
            .chain(self.workloads.iter().map(|w| &w.id))
            .chain(self.components.iter().map(|c| &c.id));
        for id in all {
            if id.is_empty()
                || id == "."
                || id == ".."
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err(format!("catalog: invalid identifier `{id}`"));
            }
            if !ids.insert(id) {
                return Err(format!("catalog: `{id}` is there twice"));
            }
        }
        let missing = |kind: &str, owner: &str, id: &str| {
            format!("catalog: {owner} names {kind} `{id}`, which isn't there")
        };
        for p in &self.products {
            if let Some(w) = p.workloads.iter().find(|w| self.workload(w).is_none()) {
                return Err(missing("workload", &p.id, w));
            }
            for (version, needs) in &p.historical_requirements {
                if version.is_empty()
                    || version == "."
                    || version == ".."
                    || !version.bytes().all(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+' | b'_')
                    })
                {
                    return Err(format!(
                        "catalog: {} has invalid historical release version",
                        p.id
                    ));
                }
                for (id, requirement) in &needs.requires {
                    if self.component(id).is_none() {
                        return Err(missing("component", &p.id, id));
                    }
                    if semver::VersionReq::parse(requirement).is_err() {
                        return Err(format!(
                            "catalog: {} has invalid historical version requirement",
                            p.id
                        ));
                    }
                }
            }
        }
        for w in &self.workloads {
            if let Some(c) = w.components().find(|c| self.component(c).is_none()) {
                return Err(missing("component", &w.id, c));
            }
        }
        for c in &self.components {
            if c.parallel_versions
                && !matches!(
                    c.source,
                    Source::Git { .. }
                        | Source::Github { .. }
                        | Source::Adoptium { .. }
                        | Source::Rustup { .. }
                        | Source::RustTargets { .. }
                        | Source::RustComponent { .. }
                        | Source::Crate {
                            executable: Some(_),
                            ..
                        }
                )
            {
                return Err(format!(
                    "catalog: {} cannot install versions in parallel",
                    c.id
                ));
            }
            if !self.groups.iter().any(|g| g.id == c.group) {
                return Err(missing("group", &c.id, &c.group));
            }
            if let Some(r) = c.requires.iter().find(|r| self.component(r).is_none()) {
                return Err(missing("component", &c.id, r));
            }
        }
        self.check_cycles()?;
        self.check_parallel_rust()?;
        for component in &self.components {
            let channel = self.rust_toolchain_for(&component.id);
            match &component.source {
                Source::RustTargets { toolchain, .. } if channel != Some(toolchain.as_str()) => {
                    return Err(
                        "catalog: Rust toolchain and targets must use the same channel".into(),
                    );
                }
                Source::RustComponent { toolchain, .. } if channel != Some(toolchain.as_str()) => {
                    return Err(
                        "catalog: Rust toolchain and components must use the same channel".into(),
                    );
                }
                Source::Crate { .. } if self.rust_toolchains_for(&component.id).len() > 1 => {
                    return Err(format!(
                        "catalog: {} requires multiple Rust channels",
                        component.id
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalog_is_whole() {
        let c = Catalog::parse(TEST_CATALOG).unwrap();
        assert!(c.product("yog.idle").is_some());
        assert_eq!(
            c.component("yog.cli").unwrap().minimum_version.as_deref(),
            Some("0.59.0")
        );
        assert_eq!(
            c.component("yog.jdk.21").unwrap().source,
            Source::Adoptium { major: 21 }
        );
        // The ids yog-home looks for are the catalog's.
        assert!(c.component(yog_home::components::id::LOADER_SDK).is_some());
        assert!(c.component(&yog_home::components::id::jdk(25)).is_some());
    }

    #[test]
    fn executable_identity_is_catalog_data() {
        let catalog = Catalog::parse(TEST_CATALOG).unwrap();
        let executable = match &catalog.component("yog.cli").unwrap().source {
            Source::Crate { executable, .. } => executable.as_ref(),
            _ => None,
        }
        .unwrap();
        assert_eq!(executable.name, "yog");
        assert_eq!(
            executable.version("yog 0.59.0\n").as_deref(),
            Some("0.59.0")
        );
        let other = CrateExecutable {
            name: "tool".into(),
            version_prefix: "toolkit ".into(),
        };
        assert_eq!(
            other.version("toolkit 2.0.0-beta.1").as_deref(),
            Some("2.0.0-beta.1")
        );
        assert_eq!(other.version("yog 2.0.0"), None);
        assert_eq!(other.version("toolkit broken"), None);
        let invalid = TEST_CATALOG.replace(
            "name = \"yog\", version_prefix",
            "name = \"../yog\", version_prefix",
        );
        assert!(
            Catalog::parse(&invalid)
                .unwrap_err()
                .contains("invalid executable identity")
        );
    }

    #[test]
    fn invalid_toolchain_probe_paths_are_rejected() {
        for path in [
            "../secret",
            "/outside",
            "C:\\outside",
            "valid/../outside",
            "",
        ] {
            let probe = RustComponentProbe::SysrootFile { path: path.into() };
            assert!(!probe.valid());
        }
        let invalid =
            TEST_CATALOG.replace("lib/rustlib/src/rust/library/core/src/lib.rs", "../outside");
        assert!(
            Catalog::parse(&invalid)
                .unwrap_err()
                .contains("invalid verification probe")
        );
    }

    #[test]
    fn only_isolated_sources_can_declare_parallel_versions() {
        let mut catalog = Catalog::test_catalog();
        assert!(
            catalog
                .component("yog.sdk.loader")
                .unwrap()
                .parallel_versions
        );
        let cli = catalog
            .components
            .iter_mut()
            .find(|c| c.id == "yog.cli")
            .unwrap();
        cli.parallel_versions = true;
        assert!(catalog.check().is_ok());
        let cli = catalog
            .components
            .iter_mut()
            .find(|c| c.id == "yog.cli")
            .unwrap();
        if let Source::Crate { executable, .. } = &mut cli.source {
            *executable = None;
        }
        assert!(
            catalog
                .check()
                .unwrap_err()
                .contains("cannot install versions in parallel")
        );
    }

    #[test]
    fn a_dangling_reference_is_named() {
        let text = "[[group]]\nid = \"g\"\nname = \"G\"\n\n[[component]]\nid = \"a\"\nname = \"A\"\ndescription = \"\"\ngroup = \"g\"\nrequires = [\"b\"]\nsource = { kind = \"zig\" }\n";
        assert_eq!(
            Catalog::parse(text).unwrap_err(),
            "catalog: a names component `b`, which isn't there"
        );
    }
}

#[cfg(test)]
mod rust_channel_tests {
    use super::*;
    #[test]
    fn rust_channels_follow_each_component_dependency_graph() {
        let extra = r#"
[[component]]
id = "compiler.legacy"
name = "Legacy compiler"
description = ""
group = "build"
source = { kind = "rustup", toolchain = "1.99.0" }

[[component]]
id = "legacy.tool"
name = "Legacy tool"
description = ""
group = "build"
requires = ["compiler.legacy"]
source = { kind = "crate", name = "legacy-tool" }
"#;
        let catalog = Catalog::parse(&format!("{TEST_CATALOG}{extra}")).unwrap();
        assert_eq!(catalog.rust_toolchain_for("legacy.tool"), Some("1.99.0"));
        assert_eq!(catalog.rust_toolchain_for("yog.cli"), Some("1.100.0"));
        assert_eq!(catalog.rust_toolchain_for("zig"), None);
        let ambiguous = extra.replace(
            "requires = [\"compiler.legacy\"]",
            "requires = [\"compiler.legacy\", \"rust.toolchain\"]",
        );
        assert!(
            Catalog::parse(&format!("{TEST_CATALOG}{ambiguous}"))
                .unwrap_err()
                .contains("multiple Rust channels")
        );
    }

    #[test]
    fn bundled_catalog_matches_workspace_msrv_and_uses_one_channel() {
        let catalog = Catalog::parse(TEST_CATALOG).unwrap();
        assert_eq!(
            catalog.rust_toolchain_for("yog.cli"),
            Some(env!("CARGO_PKG_RUST_VERSION"))
        );
        let bad = TEST_CATALOG.replace(
            "kind = \"rust-targets\", toolchain = \"1.100.0\"",
            "kind = \"rust-targets\", toolchain = \"1.99\"",
        );
        assert!(Catalog::parse(&bad).unwrap_err().contains("same channel"));
    }
}
