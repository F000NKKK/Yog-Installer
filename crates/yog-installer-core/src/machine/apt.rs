//! Discovery and upgrades for Yog IDLE installed as a Debian package.

use std::path::Path;

use crate::plans::progress::Cancel;
use crate::sources::releases::Release;

use super::apt_release;
use super::detect::{Found, RealSystem, System};

/// Catalog product installed from the Yog IDLE Debian package.
pub const IDLE: &str = "yog.idle";
pub(super) const PACKAGE: &str = "yog-idle";
const PROGRAM: &str = "/usr/bin/yog-idle";
const STATUS_QUERY: &str = "-f=${db:Status-Status}\t${Version}\n";
const APT_GET: &str = "/usr/bin/apt-get";
const PKEXEC: &str = "/usr/bin/pkexec";
const UPGRADE: &[&str] = &["--only-upgrade", "--no-remove", "--assume-yes", "install"];

/// Discover an installed package without changing the package database.
pub fn installed(system: &dyn System) -> Option<Found> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = system.run(
        Path::new("/usr/bin/dpkg-query"),
        &["--show", STATUS_QUERY, PACKAGE],
    )?;
    let ("installed", version) = status.trim_end().split_once('\t')? else {
        return None;
    };
    let version = single_version(version)?;
    Some(Found {
        id: IDLE.into(),
        version: version.into(),
        path: Some(PROGRAM.into()),
        managed: false,
    })
}

fn single_version(version: &str) -> Option<&str> {
    (!version.is_empty() && !version.contains(char::is_whitespace)).then_some(version)
}

/// Get a newer candidate from configured APT sources, using Debian ordering.
pub fn candidate(installed: &str, system: &dyn System) -> Option<String> {
    let details = system.run(
        Path::new("/usr/bin/apt-cache"),
        &["--no-all-versions", "show", PACKAGE],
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

/// The newest eligible stable Debian package on the official Yog IDLE channel.
pub fn newest_release(releases: &[Release]) -> Option<Release> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return None;
    }
    releases
        .iter()
        .filter(|release| apt_release::asset(release).is_some())
        .max_by_key(|release| semver::Version::parse(&release.version).ok())
        .cloned()
}

/// The source and exact version that the product card can offer.
#[derive(Debug)]
pub enum Upgrade {
    /// An update from the configured APT sources.
    Apt(String),
    /// An official Debian asset from GitHub Releases.
    Github(String),
}

/// Prefer APT; use a verified GitHub release only as its fallback.
pub fn available(
    installed: &str,
    release: Option<&Release>,
    system: &dyn System,
) -> Option<Upgrade> {
    if let Some(version) = candidate(installed, system) {
        return Some(Upgrade::Apt(version));
    }
    let release = release?;
    apt_release::asset(release)?;
    newer_than(&release.version, installed, system)
        .then(|| Upgrade::Github(release.version.clone()))
}

/// Authorize upgrading the existing Yog IDLE package with APT.
///
/// # Errors
/// Returns an error if no eligible upgrade exists, the selected source or
/// version changed since confirmation, or downloading/authorization fails.
pub fn upgrade_idle(
    release: Option<&Release>,
    approved_release: Option<&str>,
    cancel: &Cancel,
) -> Result<(), String> {
    cancel.check()?;
    let package = installed(&RealSystem).ok_or("Yog IDLE is not installed through APT.")?;
    match available(&package.version, release, &RealSystem) {
        Some(Upgrade::Apt(version)) if approved_release.is_none() => {
            install(Path::new(&format!("{PACKAGE}={version}")))
        }
        Some(Upgrade::Github(version)) if approved_release == Some(version.as_str()) => {
            apt_release::install(
                release.ok_or("The selected release is no longer available.")?,
                &package.version,
                cancel,
            )
        }
        Some(_) => Err("The update source or version changed. Refresh and try again.".into()),
        None => Err("No Yog IDLE update is available.".into()),
    }
}

pub(super) fn install(target: &Path) -> Result<(), String> {
    let output = substrate_process::command(Path::new(PKEXEC))
        .arg(APT_GET)
        .args(UPGRADE)
        .arg(target)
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
