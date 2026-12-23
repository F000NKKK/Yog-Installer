//! Published GA JDK releases for independently selected toolchain versions.

use super::http;
use super::releases::{Asset, Release};
use crate::install::archive::Kind;
use serde::Deserialize;
use std::collections::BTreeSet;

const PAGE_SIZE: usize = 20;

#[derive(Deserialize)]
struct Published {
    version_data: Version,
    binaries: Vec<Binary>,
}

#[derive(Deserialize)]
struct Version {
    semver: String,
}

#[derive(Deserialize)]
struct Binary {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    link: String,
    size: u64,
    checksum: String,
}

pub(super) fn history(major: u32) -> Result<Vec<Release>, String> {
    let (os, arch) =
        crate::machine::platform::adoptium().ok_or("Adoptium has no JDK for this platform")?;
    pages(|page| {
        let url = format!(
            "https://api.adoptium.net/v3/assets/feature_releases/{major}/ga?os={os}&architecture={arch}&image_type=jdk&jvm_impl=hotspot&vendor=eclipse&page={page}&page_size={PAGE_SIZE}&sort_order=DESC&sort_method=DEFAULT"
        );
        let response = http::agent().get(&url).call().map_err(|e| e.to_string())?;
        // Adoptium returns 404, rather than an empty array, past the last page.
        if response.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        let mut response = http::ok(&url, response)?;
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    })
}

fn pages(
    mut fetch: impl FnMut(usize) -> Result<Vec<Published>, String>,
) -> Result<Vec<Release>, String> {
    let mut releases = Vec::new();
    let mut seen = BTreeSet::new();
    for page in 0.. {
        let items = fetch(page)?;
        let last = items.len() < PAGE_SIZE;
        for published in items {
            let version = published.version_data.semver;
            if !seen.insert(version.clone()) {
                return Err("Adoptium release listing changed during pagination; retry".into());
            }
            if let Some(release) = archive(version, published.binaries) {
                releases.push(release);
            }
        }
        if last {
            return Ok(releases);
        }
    }
    Err("Adoptium release pagination exhausted".into())
}

fn archive(version: String, binaries: Vec<Binary>) -> Option<Release> {
    if semver::Version::parse(&version).is_err() {
        return None;
    }
    // The API request limits OS, architecture, JDK and JVM implementation.
    // Only checksum-bearing archives can be offered for installation.
    let package = binaries.into_iter().map(|b| b.package).find(|p| {
        Kind::of(&p.name).is_some()
            && p.link.starts_with("https://")
            && !p.name.contains(['/', '\\'])
            && p.size > 0
            && p.checksum.len() == 64
            && p.checksum.bytes().all(|c| c.is_ascii_hexdigit())
    })?;
    Some(Release {
        rust_version: None,
        version,
        assets: vec![Asset {
            name: package.name,
            url: package.link,
            size: package.size,
            sha256: Some(package.checksum),
        }],
        prerelease: false,
        notes_url: None,
        title: None,
        published: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn published(version: String) -> Published {
        Published {
            version_data: Version { semver: version },
            binaries: vec![Binary {
                package: Package {
                    name: "jdk.tar.gz".into(),
                    link: "https://example.invalid/jdk.tar.gz".into(),
                    size: 12,
                    checksum: "a".repeat(64),
                },
            }],
        }
    }

    #[test]
    fn history_reads_all_pages_and_preserves_distinct_builds() {
        let list = pages(|page| match page {
            0 => Ok((0..PAGE_SIZE)
                .map(|build| published(format!("21.0.7+{build}.0.LTS")))
                .collect()),
            1 => Ok(vec![published("21.0.6+7.0.LTS".into())]),
            _ => panic!("read past last page"),
        })
        .unwrap();
        assert_eq!(list.len(), PAGE_SIZE + 1);
        assert_eq!(list.last().unwrap().version, "21.0.6+7.0.LTS");
        assert_eq!(
            list[0].assets[0].sha256.as_deref(),
            Some("a".repeat(64).as_str())
        );
        assert!(
            pages(|_| Ok((0..PAGE_SIZE)
                .map(|build| published(format!("21.0.7+{build}")))
                .collect()))
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires a downloaded Adoptium GA page"]
    fn downloaded_history_page_contains_installable_jdks() {
        let path = std::env::var("YOG_ADOPTIUM_TEST_PAGE").unwrap();
        let data = std::fs::read_to_string(path).unwrap();
        let records: Vec<Published> = serde_json::from_str(&data).unwrap();
        assert!(records.len() >= 2);
        let releases: Vec<_> = records
            .into_iter()
            .filter_map(|record| archive(record.version_data.semver, record.binaries))
            .collect();
        assert!(releases.len() >= 2);
        assert!(
            releases
                .iter()
                .all(|release| release.assets[0].sha256.is_some())
        );
        assert_ne!(releases[0].version, releases[1].version);
    }

    #[test]
    fn invalid_or_nonarchive_downloads_are_not_offered() {
        let mut invalid = published("21.0.6".into());
        invalid.binaries[0].package.checksum = String::new();
        assert!(archive(invalid.version_data.semver, invalid.binaries).is_none());
    }
}
