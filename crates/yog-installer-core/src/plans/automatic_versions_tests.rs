use super::{
    compat::{Needs, ReleaseManifest},
    ownership::Ownership,
    selection::{Change, Selection},
    versioned::Planning,
};
use crate::{
    catalog::Catalog,
    detect::Found,
    sources::releases::{Asset, Release},
};
use std::collections::BTreeMap;

const SDK: &str = "yog.sdk.loader";
const OLD: &str = "0.7.0-beta.10";
const NEW: &str = "0.7.0-beta.11";
const ARCHIVE: &str = "yog-loader-sdk.zip";
const CATALOG: &str = r#"
[[group]]
id = "tooling"
name = "Tools"
[[product]]
id = "editor"
name = "Editor"
description = ""
workloads = []
program = "editor"
source = { kind = "crate", name = "editor" }
[[component]]
id = "rust.toolchain"
name = "Rust"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "rustup", toolchain = "1.100.0" }
[[component]]
id = "yog.sdk.loader"
name = "Loader SDK"
description = ""
group = "tooling"
parallel_versions = true
requires = ["rust.toolchain"]
source = { kind = "github", repo = "F000NKKK/Yog-Mod-Loader", assets = { "linux-x86_64" = "yog-loader-sdk.zip", "linux-aarch64" = "yog-loader-sdk.zip", "windows-x86_64" = "yog-loader-sdk.zip", "macos-x86_64" = "yog-loader-sdk.zip", "macos-aarch64" = "yog-loader-sdk.zip" } }
"#;

fn installed(id: &str, version: &str) -> Found {
    Found {
        id: id.into(),
        version: version.into(),
        path: None,
        managed: true,
    }
}

fn new_sdk() -> Release {
    let mut release = Release::bare(NEW);
    release.assets.push(Asset {
        name: ARCHIVE.into(),
        url: format!(
            "https://github.com/F000NKKK/Yog-Mod-Loader/releases/download/{NEW}/{ARCHIVE}"
        ),
        size: 1024,
        sha256: Some("a".repeat(64)),
    });
    release.prerelease = true;
    release
}

#[test]
fn automatic_loader_sdk_updates_to_complete_archive_but_explicit_and_legacy_pins_stay() {
    let old_catalog = Catalog::parse(&CATALOG.replace(
        CATALOG.lines().last().unwrap(),
        r#"source = { kind = "git", repo = "F000NKKK/Yog-Mod-Loader" }"#,
    ))
    .unwrap();
    let catalog = Catalog::parse(CATALOG).unwrap();
    let inventory = [
        installed("editor", "1.0.0"),
        installed(SDK, OLD),
        installed("rust.toolchain", "1.100.0"),
    ];
    let newest = BTreeMap::from([
        ("editor".into(), Release::bare("1.0.0")),
        ("rust.toolchain".into(), Release::bare("1.100.0")),
        (SDK.into(), Release::bare(OLD)),
    ]);
    let older = BTreeMap::from([
        (SDK.into(), vec![Release::bare(OLD)]),
        ("rust.toolchain".into(), vec![Release::bare("1.100.0")]),
    ]);
    let needs = Needs {
        requires: [("rust.toolchain".into(), ">=1.100.0".into())].into(),
        supports: Some([(SDK.into(), "*".into())].into()),
    };
    let empty = Ownership::default();
    let first = Planning {
        catalog: &old_catalog,
        installed: &inventory,
        newest: &newest,
        parallel: &older,
        ownership: &empty,
    };
    let (plan, _) = first
        .build_with_needs(
            "editor",
            &Selection {
                checked: [SDK.into()].into(),
                ..Selection::default()
            },
            &needs,
        )
        .unwrap();
    let mut previous = plan.ownership.unwrap();
    let old_selection = previous.selection.as_ref().unwrap();
    assert_eq!(old_selection.automatic_versions[SDK], [OLD.into()].into());
    assert_eq!(
        old_selection.derived_versions["rust.toolchain"],
        ["1.100.0".into()].into()
    );
    let directory = tempfile::tempdir().unwrap();
    let home = yog_home::Home::at(directory.path().join("home"));
    Ownership::commit(&home, &previous).unwrap();
    let ownership = Ownership::read(&home).unwrap();
    let latest = BTreeMap::from([
        ("editor".into(), Release::bare("2.0.0")),
        ("rust.toolchain".into(), Release::bare("1.100.0")),
        (SDK.into(), new_sdk()),
    ]);
    // Under the new archive catalog, only a release carrying its declared
    // asset is in the published available list. The legacy beta.10 receipt
    // is still installed, but not a candidate for a fresh archive download.
    let available = BTreeMap::from([
        (SDK.into(), vec![new_sdk()]),
        ("rust.toolchain".into(), vec![Release::bare("1.100.0")]),
    ]);
    let upgraded = Planning {
        catalog: &catalog,
        installed: &inventory,
        newest: &latest,
        parallel: &available,
        ownership: &ownership,
    };
    let read = |_: &str, _: &Asset| Ok(ReleaseManifest::default());
    let (plan, _) = upgraded
        .build_upgrade_with_needs("editor", &needs, read)
        .unwrap();
    let change = Change::Install {
        id: SDK.into(),
        version: NEW.into(),
    };
    assert!(plan.changes.contains(&change));
    let item = super::engine::item(&catalog, SDK).unwrap();
    let archive = crate::install::asset(&item, plan.release(&change).unwrap()).unwrap();
    assert_eq!(archive.name, ARCHIVE);
    assert_eq!(plan.profile_versions.as_ref().unwrap()[SDK], NEW);
    assert_eq!(
        plan.profile_versions.as_ref().unwrap()["rust.toolchain"],
        "1.100.0"
    );
    assert_eq!(
        plan.ownership
            .as_ref()
            .unwrap()
            .selection
            .as_ref()
            .unwrap()
            .automatic_versions[SDK],
        [NEW.into()].into()
    );

    // Legacy receipts with no automatic provenance or user-edited exact pins
    // are both conservative: don't silently upgrade or retire their SDK.
    previous
        .selection
        .as_mut()
        .unwrap()
        .automatic_versions
        .clear();
    Ownership::commit(&home, &previous).unwrap();
    let pinned = Ownership::read(&home).unwrap();
    let explicit = Planning {
        ownership: &pinned,
        ..upgraded
    };
    let (retained, _) = explicit
        .build_upgrade_with_needs("editor", &needs, read)
        .unwrap();
    assert_eq!(retained.profile_versions.as_ref().unwrap()[SDK], OLD);
    assert!(!retained.changes.iter().any(|change| change.id() == SDK));
}
