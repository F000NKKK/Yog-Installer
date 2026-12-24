//! Declarative, versioned control commands for an isolated installed component.
//! No external command, path override, shell expansion or arbitrary environment.

use super::catalog::{Component, Source};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    /// Versions providing these exact control commands (older versions may not).
    pub versions: String,
    /// Must be the same executable identity as the isolated Cargo source.
    pub executable: String,
    /// Idempotent: intentional shutdown, with automatic restart disabled.
    pub stop: Vec<String>,
    /// Optional startup after a successful profile transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Vec<String>>,
    /// Successful exit means ready. Required when startup is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Vec<String>>,
    /// Optional other component bindings whose transition requires this
    /// supervisor to restart (e.g. a separately distributed worker).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<String>,
    /// Watched bindings that must be selected before automatic startup.
    /// Shutdown remains mandatory when a previously selected binding is removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start_requires: Vec<String>,
}

impl Lifecycle {
    pub(crate) fn valid(&self, component: &Component) -> bool {
        component.parallel_versions
            && matches!(&component.source, Source::Crate {
                executable: Some(executable), ..
            } if self.executable == executable.name)
            && semver::VersionReq::parse(&self.versions).is_ok()
            && valid_args(&self.stop)
            && self.start.is_some() == self.health.is_some()
            && self.start.as_deref().is_none_or(valid_args)
            && self.health.as_deref().is_none_or(valid_args)
            && (self.start_requires.is_empty() || self.start.is_some())
            && self
                .start_requires
                .iter()
                .all(|id| self.watches.contains(id))
            && self
                .start_requires
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.start_requires.len()
    }

    pub(crate) fn applies(&self, version: &str) -> bool {
        match (
            semver::VersionReq::parse(&self.versions),
            semver::Version::parse(version),
        ) {
            (Ok(requirement), Ok(version)) => requirement.matches(&version),
            _ => false,
        }
    }
}

fn valid_args(args: &[String]) -> bool {
    !args.is_empty()
        && !args[0].is_empty()
        && args.len() <= 64
        && args
            .iter()
            .all(|arg| arg.len() <= 4096 && !arg.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use crate::catalog::Catalog;

    #[test]
    fn lifecycle_requires_exact_isolated_executable_valid_version_and_bounded_commands() {
        let mut catalog = Catalog::test_catalog();
        let index = catalog
            .components
            .iter()
            .position(|c| c.id == "yog.cli")
            .unwrap();
        let component = &mut catalog.components[index];
        component.parallel_versions = true;
        let crate::catalog::Source::Crate {
            executable: Some(executable),
            ..
        } = &component.source
        else {
            panic!("fixture CLI")
        };
        component.lifecycle = Some(super::Lifecycle {
            versions: ">=1.0.0".into(),
            executable: executable.name.clone(),
            stop: vec!["services".into(), "stop".into()],
            start: Some(vec!["services".into(), "start".into()]),
            health: Some(vec!["services".into(), "status".into()]),
            watches: Vec::new(),
            start_requires: Vec::new(),
        });
        assert!(catalog.check().is_ok());
        let mut invalid = catalog.clone();
        invalid.components[index].parallel_versions = false;
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index]
            .lifecycle
            .as_mut()
            .unwrap()
            .executable = "../other".into();
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index]
            .lifecycle
            .as_mut()
            .unwrap()
            .versions = "not a version".into();
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index].lifecycle.as_mut().unwrap().health = None;
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index].lifecycle.as_mut().unwrap().stop = vec!["services\0stop".into()];
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index]
            .lifecycle
            .as_mut()
            .unwrap()
            .watches = vec!["missing".into()];
        assert!(invalid.check().is_err());
        let mut invalid = catalog.clone();
        invalid.components[index]
            .lifecycle
            .as_mut()
            .unwrap()
            .start_requires = vec!["missing".into()];
        assert!(invalid.check().is_err());
    }
}
