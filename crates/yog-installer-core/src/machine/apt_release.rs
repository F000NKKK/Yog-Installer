//! Download and verify the official Debian asset before handing it to APT.

use std::path::Path;

use crate::machine::detect::{RealSystem, System};
use crate::plans::progress::Cancel;
use crate::sources::releases::{Asset, Release};

use super::apt;
use crate::sources::catalog::Product;

const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn asset<'a>(product: &Product, release: &'a Release) -> Option<&'a Asset> {
    let (repo, system, debian) = apt::descriptor(product)?;
    let ver = semver::Version::parse(&release.version).ok()?;
    if release.prerelease || !ver.pre.is_empty() || !ver.build.is_empty() {
        return None;
    }
    let suffix = system.assets.get(&yog_ids::platform::host_tag())?;
    let file = format!("{}{ver}{suffix}", debian.asset_prefix);
    let asset = release.asset(&file)?;
    let url = format!(
        "https://github.com/{repo}/releases/download/{}{ver}/{file}",
        debian.tag_prefix
    );
    (asset.url == url
        && (1..=MAX_PACKAGE_BYTES).contains(&asset.size)
        && asset.sha256.as_deref().is_some_and(valid_digest))
    .then_some(asset)
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn check_package(
    product: &Product,
    package: &Path,
    version: &str,
    installed: &str,
) -> Result<(), String> {
    let (_, _, debian) =
        apt::descriptor(product).ok_or("No Debian package is declared for this product.")?;
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => return Err("Unsupported Debian package architecture.".into()),
    };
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
    if fields.trim_end() != format!("{}\t{version}\t{architecture}", debian.package)
        || !apt::newer_than(version, installed, &RealSystem)
    {
        return Err("The downloaded package does not match the authorized product upgrade.".into());
    }
    Ok(())
}

pub(super) fn install(
    product: &Product,
    release: &Release,
    installed: &str,
    cancel: &Cancel,
) -> Result<(), String> {
    let asset = asset(product, release)
        .ok_or("No verified Debian package is available for this release.")?;
    let dir = tempfile::Builder::new()
        .prefix("installer-apt-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let package = dir
        .path()
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join("package.deb");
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
    check_package(product, &package, &release.version, installed)?;
    let current = apt::installed(product, &RealSystem)
        .ok_or("The product is no longer installed through APT.")?;
    if current.version != installed {
        return Err("The installed version changed. Refresh and try again.".into());
    }
    apt::Upgrade::Github(release.version.clone()).verify(apt::available(
        product,
        &current.version,
        Some(release),
        &RealSystem,
    ))?;
    cancel.check()?;
    apt::install(&package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_uses_declared_repository_and_package_identity() {
        let catalog = crate::sources::catalog::Catalog::test_catalog();
        let mut product = catalog.product("yog.idle").unwrap().clone();
        if let crate::sources::catalog::Source::Github {
            repo,
            system: Some(system),
            ..
        } = &mut product.source
        {
            *repo = "owner/Editor".into();
            system
                .assets
                .insert(yog_ids::platform::host_tag(), "_sample.deb".into());
            let debian = system.debian.as_mut().unwrap();
            debian.package = "custom-editor".into();
            debian.asset_prefix = "Editor.".into();
            debian.tag_prefix = "release-".into();
        }
        let release = Release {
            rust_version: None,
            version: "3.0.0".into(),
            assets: vec![Asset { name: "Editor.3.0.0_sample.deb".into(), url: "https://github.com/owner/Editor/releases/download/release-3.0.0/Editor.3.0.0_sample.deb".into(), size: 12, sha256: Some("a".repeat(64)) }],
            prerelease: false, notes_url: None, title: None, published: None,
        };
        assert!(asset(&product, &release).is_some());
        assert!(asset(catalog.product("yog.idle").unwrap(), &release).is_none());
    }

    #[test]
    fn only_a_hashed_stable_asset_from_the_official_release_is_admitted() {
        let catalog = crate::sources::catalog::Catalog::test_catalog();
        let mut product = catalog.product("yog.idle").unwrap().clone();
        if let crate::sources::catalog::Source::Github {
            system: Some(system),
            ..
        } = &mut product.source
        {
            system
                .assets
                .insert(yog_ids::platform::host_tag(), "_amd64.deb".into());
        }
        let product = &product;
        let version = "2.6.1";
        let name = format!("Yog.IDLE_{version}_amd64.deb");
        let url =
            format!("https://github.com/F000NKKK/Yog-IDLE/releases/download/v{version}/{name}");
        let mut release = Release {
            rust_version: None,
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
        assert!(asset(product, &release).is_some());
        release.prerelease = true;
        assert!(asset(product, &release).is_none());
        release.prerelease = false;
        release.assets[0].sha256 = Some("z".repeat(64));
        assert!(asset(product, &release).is_none());
        release.assets[0].sha256 = None;
        assert!(asset(product, &release).is_none());
        release.assets[0].sha256 = Some("a".repeat(64));
        release.assets[0].url =
            "https://github.com/Other/Yog-IDLE/releases/download/v2.6.1/Yog.IDLE_2.6.1_amd64.deb"
                .into();
        assert!(asset(product, &release).is_none());
    }
}
