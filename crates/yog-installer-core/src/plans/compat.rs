//! Versions and what they need of each other.
//!
//! A release may carry `yog-release.json` — `{"requires": {"yog.cli":
//! ">=0.47.0"}}` — what it needs of the other components. A selection is
//! checked against it before anything is installed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use yog_home::version::{compare, meets};

/// The asset a release says its needs in.
pub const RELEASE_MANIFEST: &str = "yog-release.json";

/// A release's needs: component id → version requirement (semver: `>=0.47.0, <0.48`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    #[serde(default)]
    pub requires: BTreeMap<String, String>,
    /// A release-owned allowlist and supported versions for optional components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports: Option<BTreeMap<String, String>>,
}

impl Needs {
    /// A later constraint refines the existing one; neither may be discarded.
    pub fn refine(&mut self, other: &Self) {
        for (dependency, requirement) in &other.requires {
            self.requires
                .entry(dependency.clone())
                .and_modify(|common| {
                    common.push_str(", ");
                    common.push_str(requirement);
                })
                .or_insert_with(|| requirement.clone());
        }
        if let Some(other) = &other.supports {
            if let Some(current) = &mut self.supports {
                current.retain(|component, requirement| {
                    let Some(refinement) = other.get(component) else {
                        return false;
                    };
                    *requirement = combine(requirement, refinement);
                    true
                });
            } else {
                self.supports = Some(other.clone());
            }
        }
    }

    /// The supported optional set plus implicitly supported mandatory entries.
    pub fn supported_components(&self) -> Option<BTreeMap<String, String>> {
        let mut supported = self.supports.clone()?;
        for (id, requirement) in &self.requires {
            supported
                .entry(id.clone())
                .or_insert_with(|| requirement.clone());
        }
        Some(supported)
    }

    /// Existing required versions constrain the active default; declared
    /// optional support also constrains default component selection.
    pub fn selection_requirement(&self, id: &str) -> Option<String> {
        match (
            self.requires.get(id),
            self.supports.as_ref().and_then(|m| m.get(id)),
        ) {
            (Some(required), Some(supported)) => Some(combine(required, supported)),
            (Some(required), None) => Some(required.clone()),
            (None, Some(supported)) if supported != "*" => Some(supported.clone()),
            _ => None,
        }
    }
}

fn combine(left: &str, right: &str) -> String {
    if left == "*" {
        right.to_owned()
    } else if right == "*" || left == right {
        left.to_owned()
    } else {
        format!("{left}, {right}")
    }
}

/// An explicit wildcard allows every published version, including preview
/// and non-SemVer version schemes. Other constraints are semver requirements.
pub fn supported_version(version: &str, requirement: &str) -> bool {
    requirement == "*" || meets(version, requirement)
}

/// A release repository may publish several independently selectable components.
/// Requirements common to every entry and entry-specific requirements are distinct.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseManifest {
    #[serde(default)]
    pub requires: BTreeMap<String, String>,
    /// A release-owned allowlist and supported versions for optional components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub components: BTreeMap<String, Needs>,
}

impl ReleaseManifest {
    /// Entry requirements refine common requirements; both must hold.
    pub fn needs(&self, id: &str) -> Needs {
        let mut needs = Needs {
            requires: self.requires.clone(),
            supports: self.supports.clone(),
        };
        if let Some(entry) = self.components.get(id) {
            needs.refine(entry);
        }
        needs
    }
}

/// A need that isn't met.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    /// Who needs it, at which version.
    pub component: String,
    pub version: String,
    /// What it needs, and what there is (none: not installed nor chosen).
    pub needs: String,
    pub requirement: String,
    pub found: Option<String>,
}

/// Every need of `chosen` (id → version, with its needs) that `versions`
/// (id → the version there will be) doesn't meet.
pub fn check(
    chosen: &[(String, String, Needs)],
    versions: &BTreeMap<String, String>,
) -> Vec<Conflict> {
    let mut out = Vec::new();
    for (component, version, needs) in chosen {
        for (other, requirement) in &needs.requires {
            let found = versions.get(other).cloned();
            if !found.as_deref().is_some_and(|v| meets(v, requirement)) {
                out.push(Conflict {
                    component: component.clone(),
                    version: version.clone(),
                    needs: other.clone(),
                    requirement: requirement.clone(),
                    found,
                });
            }
        }
    }
    out
}

/// Verify a product's explicit support list against all selected component
/// instances. Mandatory version requirements remain a separate active check.
pub(super) fn check_support(
    catalog: &crate::catalog::Catalog,
    chosen: &[(String, String, Needs)],
    active: &BTreeMap<String, String>,
    instances: Option<&BTreeMap<String, std::collections::BTreeSet<String>>>,
) -> Vec<Conflict> {
    let fallback;
    let instances = if let Some(instances) = instances {
        instances
    } else {
        fallback = active
            .iter()
            .map(|(id, version)| (id.clone(), [version.clone()].into()))
            .collect();
        &fallback
    };
    let mut conflicts = Vec::new();
    for (product, version, needs) in chosen {
        if catalog.product(product).is_none() {
            continue;
        }
        let Some(supported) = needs.supported_components() else {
            continue;
        };
        for (id, values) in instances {
            if catalog.component(id).is_none() {
                continue;
            }
            let requirement = supported.get(id);
            for value in values {
                if requirement.is_none_or(|required| !supported_version(value, required)) {
                    conflicts.push(Conflict {
                        component: product.clone(),
                        version: version.clone(),
                        needs: id.clone(),
                        requirement: requirement
                            .cloned()
                            .unwrap_or_else(|| "not supported".into()),
                        found: Some(value.clone()),
                    });
                }
            }
        }
    }
    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_repository_can_describe_distinct_release_components() {
        let manifest: ReleaseManifest = serde_json::from_str(
            r#"{
            "requires": {"compiler": ">=1.90.0"},
            "components": {"kit": {"requires": {"compiler": "<1.100.0"}}}
        }"#,
        )
        .unwrap();
        assert_eq!(
            manifest.needs("kit").requires["compiler"],
            ">=1.90.0, <1.100.0"
        );
        assert_eq!(manifest.needs("symbols").requires["compiler"], ">=1.90.0");
        let only_kit: ReleaseManifest =
            serde_json::from_str(r#"{"components":{"kit":{"requires":{"compiler":">=1.99.0"}}}}"#)
                .unwrap();
        assert!(only_kit.needs("symbols").requires.is_empty());
    }

    #[test]
    #[ignore = "requires generated descriptors from the owner repositories"]
    fn generated_owner_descriptors_are_consumed() {
        let directory = std::path::PathBuf::from(std::env::var("YOG_RELEASE_FIXTURES").unwrap());
        let read = |file: &str| {
            serde_json::from_slice::<ReleaseManifest>(&std::fs::read(directory.join(file)).unwrap())
                .unwrap()
        };
        let editor = read("idle-yog-release.json");
        assert_eq!(
            editor.needs("yog.idle").requires,
            editor.needs("yog.idle.nightly").requires
        );
        assert!(editor.needs("yog.idle").requires.contains_key("yog.cli"));
        if let Some(support) = editor.needs("yog.idle").supported_components() {
            assert!(support.contains_key("yog.cli"));
            assert!(support.contains_key("taplo"));
            assert!(!support.contains_key("not-published"));
        }
        let loader = read("loader-yog-release.json");
        assert!(
            loader
                .needs("yog.sdk.loader")
                .requires
                .contains_key("rust.toolchain")
        );
        assert!(loader.needs("yog.symbols.runtime").requires.is_empty());
    }

    #[test]
    fn unmet_needs_are_conflicts() {
        let needs = Needs {
            requires: [("yog.cli".to_string(), ">=0.47.0".to_string())].into(),
            ..Default::default()
        };
        let chosen = vec![("yog.idle".to_string(), "2.0.0".to_string(), needs)];
        let old: BTreeMap<_, _> = [("yog.cli".to_string(), "0.46.2".to_string())].into();
        let c = check(&chosen, &old);
        assert_eq!((c.len(), c[0].found.as_deref()), (1, Some("0.46.2")));
        let new: BTreeMap<_, _> = [("yog.cli".to_string(), "0.47.1".to_string())].into();
        assert!(check(&chosen, &new).is_empty());
        assert_eq!(check(&chosen, &BTreeMap::new())[0].found, None);
    }
}
