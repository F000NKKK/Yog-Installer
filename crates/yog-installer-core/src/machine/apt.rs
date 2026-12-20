//! Discovery and upgrades for Yog IDLE installed as a Debian package.

use std::path::Path;

use super::detect::{Found, RealSystem, System};

/// Catalog product installed from the Yog IDLE Debian package.
pub const IDLE: &str = "yog.idle";
const PACKAGE: &str = "yog-idle";
const PROGRAM: &str = "/usr/bin/yog-idle";
const STATUS_QUERY: &str = "-f=${db:Status-Status}\t${Version}\n";
const APT_GET: &str = "/usr/bin/apt-get";
const PKEXEC: &str = "/usr/bin/pkexec";
const UPGRADE: &[&str] = &[
    "--only-upgrade",
    "--no-remove",
    "--assume-yes",
    "install",
    PACKAGE,
];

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
    system.run(
        Path::new("/usr/bin/dpkg"),
        &["--compare-versions", version, "gt", installed],
    )?;
    Some(version.to_string())
}

/// Authorize an upgrade of the existing Yog IDLE package through Polkit.
///
/// # Errors
/// Returns an error if no system package/update is available, authorization
/// is denied, or APT cannot complete the upgrade.
pub fn upgrade_idle() -> Result<(), String> {
    let package = installed(&RealSystem).ok_or("Yog IDLE is not installed through APT.")?;
    candidate(&package.version, &RealSystem).ok_or("No Yog IDLE update in APT sources.")?;
    let output = substrate_process::command(Path::new(PKEXEC))
        .arg(APT_GET)
        .args(UPGRADE)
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
