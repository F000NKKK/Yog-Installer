//! Download and verify the official Debian asset before handing it to APT.

use std::path::Path;

use crate::machine::detect::{RealSystem, System};
use crate::plans::progress::Cancel;
use crate::sources::releases::{Asset, Release};

use super::apt::{self, PACKAGE};

const RELEASE_URL: &str = "https://github.com/F000NKKK/Yog-IDLE/releases/download/";
const ASSET_PREFIX: &str = "Yog.IDLE_";
const ASSET_SUFFIX: &str = "_amd64.deb";
const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn asset(release: &Release) -> Option<&Asset> {
    let ver = semver::Version::parse(&release.version).ok()?;
    if release.prerelease || !ver.pre.is_empty() || !ver.build.is_empty() {
        return None;
    }
    let file = format!("{ASSET_PREFIX}{ver}{ASSET_SUFFIX}");
    let asset = release.asset(&file)?;
    let url = format!("{RELEASE_URL}v{ver}/{file}");
    (asset.url == url
        && (1..=MAX_PACKAGE_BYTES).contains(&asset.size)
        && asset.sha256.as_deref().is_some_and(valid_digest))
    .then_some(asset)
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn check_package(package: &Path, version: &str, installed: &str) -> Result<(), String> {
    let path = package
        .to_str()
        .ok_or("The package path is not valid UTF-8.")?;
    let fields = RealSystem
        .run(
            Path::new("/usr/bin/dpkg-deb"),
            &[
                "--show",
                "--showformat=${Package}\t${Version}\t${Architecture}\n",
                path,
            ],
        )
        .ok_or("Could not read the downloaded Debian package metadata.")?;
    if fields.trim_end() != format!("{PACKAGE}\t{version}\tamd64")
        || !apt::newer_than(version, installed, &RealSystem)
    {
        return Err(
            "The downloaded package does not match the authorized Yog IDLE upgrade.".into(),
        );
    }
    Ok(())
}

pub(super) fn install(release: &Release, installed: &str, cancel: &Cancel) -> Result<(), String> {
    let asset =
        asset(release).ok_or("No verified Debian package is available for this release.")?;
    let dir = tempfile::Builder::new()
        .prefix("yog-idle-apt-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let package = dir
        .path()
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join("yog-idle.deb");
    crate::sources::download::download(
        &asset.url,
        &package,
        asset.sha256.as_deref(),
        cancel,
        &|_, _| {},
    )?;
    if package.metadata().map_err(|error| error.to_string())?.len() != asset.size {
        return Err("The downloaded Debian package size does not match the release.".into());
    }
    check_package(&package, &release.version, installed)?;
    let current =
        apt::installed(&RealSystem).ok_or("Yog IDLE is no longer installed through APT.")?;
    if current.version != installed {
        return Err("The installed version changed. Refresh and try again.".into());
    }
    cancel.check()?;
    apt::install(&package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hashed_stable_asset_from_the_official_release_is_admitted() {
        let version = "2.6.1";
        let name = format!("{ASSET_PREFIX}{version}{ASSET_SUFFIX}");
        let url = format!("{RELEASE_URL}v{version}/{name}");
        let mut release = Release {
            version: version.into(),
            assets: vec![Asset {
                name,
                url,
                size: 12,
                sha256: Some("a".repeat(64)),
            }],
            prerelease: false,
            notes_url: None,
            title: None,
            published: None,
        };
        assert!(asset(&release).is_some());
        release.prerelease = true;
        assert!(asset(&release).is_none());
        release.prerelease = false;
        release.assets[0].sha256 = Some("z".repeat(64));
        assert!(asset(&release).is_none());
        release.assets[0].sha256 = None;
        assert!(asset(&release).is_none());
        release.assets[0].sha256 = Some("a".repeat(64));
        release.assets[0].url =
            "https://github.com/Other/Yog-IDLE/releases/download/v2.6.1/Yog.IDLE_2.6.1_amd64.deb"
                .into();
        assert!(asset(&release).is_none());
    }
}
