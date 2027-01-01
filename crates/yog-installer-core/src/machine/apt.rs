//! Discovery and upgrades for a catalog-declared Debian package.

use std::path::Path;

use crate::plans::progress::Cancel;
use crate::sources::catalog::{DebianPackage, Product, Source, SystemPackage};
use crate::sources::releases::Release;

use super::apt_release;
use super::detect::{Found, RealSystem, System};

const STATUS_QUERY: &str = "-f=${db:Status-Status}\t${Version}\n";
const APT_GET: &str = "/usr/bin/apt-get";
const PKEXEC: &str = "/usr/bin/pkexec";
// Let APT acquire the actual dpkg lock, including races with unattended
// upgrades. A bounded wait avoids hanging indefinitely and never removes
// lock files or interrupts the process that owns them.
const UPGRADE: &[&str] = &[
    "-o",
    "DPkg::Lock::Timeout=300",
    "--only-upgrade",
    "--no-remove",
    "--assume-yes",
    "install",
];

/// Only a descriptor with safe identifiers and an asset for the current host.
pub(crate) fn descriptor(product: &Product) -> Option<(&str, &SystemPackage, &DebianPackage)> {
    let Source::Github {
        repo,
        system: Some(system),
        ..
    } = &product.source
    else {
        return None;
    };
    let debian = system.debian.as_ref()?;
    let safe = |value: &str| {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let repo_parts: Vec<_> = repo.split('/').collect();
    (debian.valid()
        && safe(&product.program)
        && repo_parts.len() == 2
        && repo_parts.iter().all(|part| safe(part))
        && !system.assets.is_empty()
        && system
            .assets
            .values()
            .all(|suffix| safe(suffix) && suffix.ends_with(".deb")))
    .then_some((repo.as_str(), system, debian))
}

pub fn declared(product: &Product) -> bool {
    cfg!(target_os = "linux")
        && descriptor(product).is_some_and(|(_, system, _)| {
            system.assets.contains_key(&yog_ids::platform::host_tag())
        })
}

/// Discover an installed package without changing the package database.
pub fn installed(product: &Product, system: &dyn System) -> Option<Found> {
    if !declared(product) {
        return None;
    }
    let (_, _, debian) = descriptor(product)?;
    let status = system.run(
        Path::new("/usr/bin/dpkg-query"),
        &["--show", STATUS_QUERY, &debian.package],
    )?;
    let ("installed", version) = status.trim_end().split_once('\t')? else {
        return None;
    };
    let version = single_version(version)?;
    Some(Found {
        id: product.id.clone(),
        version: version.into(),
        path: Some(Path::new("/usr/bin").join(&product.program)),
        managed: false,
    })
}

fn single_version(version: &str) -> Option<&str> {
    (!version.is_empty() && !version.contains(char::is_whitespace)).then_some(version)
}

/// Get a newer candidate from configured APT sources, using Debian ordering.
pub fn candidate(product: &Product, installed: &str, system: &dyn System) -> Option<String> {
    let (_, _, debian) = descriptor(product)?;
    let details = system.run(
        Path::new("/usr/bin/apt-cache"),
        &["--no-all-versions", "show", &debian.package],
    )?;
    let version = details
        .lines()
        .find_map(|line| line.strip_prefix("Version: "))?;
    let version = single_version(version)?;
    newer_than(version, installed, system).then(|| version.to_string())
}

pub(super) fn newer_than(version: &str, installed: &str, system: &dyn System) -> bool {
    system
        .run(
            Path::new("/usr/bin/dpkg"),
            &["--compare-versions", version, "gt", installed],
        )
        .is_some()
}

/// The newest eligible stable Debian package on the declared channel.
pub fn newest_release(product: &Product, releases: &[Release]) -> Option<Release> {
    if !declared(product) {
        return None;
    }
    releases
        .iter()
        .filter(|release| apt_release::asset(product, release).is_some())
        .max_by_key(|release| semver::Version::parse(&release.version).ok())
        .cloned()
}

/// The source and exact version that the product card can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// An update from the configured APT sources.
    Apt(String),
    /// An official Debian asset from GitHub Releases.
    Github(String),
}

impl Upgrade {
    pub fn version(&self) -> &str {
        match self {
            Self::Apt(version) | Self::Github(version) => version,
        }
    }

    /// Reject a changed source or candidate instead of silently upgrading it.
    pub fn verify(&self, available: Option<Self>) -> Result<(), String> {
        match available {
            Some(candidate) if candidate == *self => Ok(()),
            Some(_) => Err("The update source or version changed. Refresh and try again.".into()),
            None => Err("No product update is available.".into()),
        }
    }
}

/// Prefer APT; use a verified GitHub release only as its fallback.
pub fn available(
    product: &Product,
    installed: &str,
    release: Option<&Release>,
    system: &dyn System,
) -> Option<Upgrade> {
    if let Some(version) = candidate(product, installed, system) {
        return Some(Upgrade::Apt(version));
    }
    let release = release?;
    apt_release::asset(product, release)?;
    newer_than(&release.version, installed, system)
        .then(|| Upgrade::Github(release.version.clone()))
}

/// Authorize upgrading the existing declared package with APT.
///
/// # Errors
/// Returns an error if no eligible upgrade exists, the selected source or
/// version changed since confirmation, or downloading/authorization fails.
pub fn upgrade(
    product: &Product,
    release: Option<&Release>,
    expected: &Upgrade,
    installed_version: &str,
    cancel: &Cancel,
) -> Result<(), String> {
    cancel.check()?;
    let package =
        installed(product, &RealSystem).ok_or("The product is not installed through APT.")?;
    let (_, _, debian) =
        descriptor(product).ok_or("No Debian package is declared for this product.")?;
    if package.version != installed_version {
        return Err("The update source or version changed. Refresh and try again.".into());
    }
    expected.verify(available(product, &package.version, release, &RealSystem))?;
    match expected {
        Upgrade::Apt(version) => install(Path::new(&format!("{}={version}", debian.package))),
        Upgrade::Github(_) => apt_release::install(
            product,
            release.ok_or("The selected release is no longer available.")?,
            &package.version,
            cancel,
        ),
    }
}

fn upgrade_command(target: &Path) -> std::process::Command {
    let mut command = substrate_process::command(Path::new(PKEXEC));
    command.arg(APT_GET).args(UPGRADE).arg(target);
    command
}

pub(super) fn install(target: &Path) -> Result<(), String> {
    let output = upgrade_command(target)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let detail = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "APT upgrade failed ({}): {}",
            output.status,
            detail.trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_upgrade_sources_wait_for_dpkg_without_changing_the_exact_target() {
        for target in ["yog-idle=2.12.4", "/tmp/Yog IDLE.deb"] {
            let command = upgrade_command(Path::new(target));
            assert_eq!(command.get_program(), PKEXEC);
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [
                    APT_GET,
                    "-o",
                    "DPkg::Lock::Timeout=300",
                    "--only-upgrade",
                    "--no-remove",
                    "--assume-yes",
                    "install",
                    target,
                ]
            );
        }
    }
}
