use super::{
    compat::{Needs, RELEASE_MANIFEST, ReleaseManifest},
    overview::conflicts_with,
    ownership::Ownership,
    selection::{Change, Selection},
    versioned::Planning,
};
use crate::{
    machine::detect::Found,
    sources::{
        catalog::Catalog,
        releases::{Asset, Release},
    },
};
use std::collections::BTreeMap;

const CATALOG: &str = r#"
[[group]]
id = "tools"
name = "Tools"
[[product]]
id = "editor"
name = "Editor"
description = ""
program = "editor"
workloads = ["work"]
source = { kind = "github", repo = "owner/editor", assets = {} }
[[product]]
id = "preview"
name = "Preview"
description = ""
program = "preview"
workloads = ["work"]
source = { kind = "github", repo = "owner/editor", assets = {} }
[[workload]]
id = "work"
name = "Work"
description = ""
optional = ["kit"]
required = []
[[component]]
id = "kit"
name = "Kit"
description = ""
group = "tools"
parallel_versions = true
version_scoped_requirements = true
requires = ["compiler", "analyzer"]
source = { kind = "github", repo = "owner/kit", assets = {} }
[[component]]
id = "compiler"
name = "Compiler"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "compiler", executable = { name = "compiler", version_prefix = "compiler " } }
[[component]]
id = "analyzer"
name = "Analyzer"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "analyzer", executable = { name = "analyzer", version_prefix = "analyzer " } }
"#;

fn kit(version: &str) -> Release {
    let mut release = Release::bare(version);
    release.assets.push(Asset {
        name: RELEASE_MANIFEST.into(),
        url: format!("https://github.com/owner/kit/releases/download/{version}/yog-release.json"),
        size: 10,
        sha256: Some("a".repeat(64)),
    });
    release
}

fn descriptor(repo: &str, asset: &Asset) -> Result<ReleaseManifest, String> {
    assert_eq!(repo, "owner/kit");
    let compiler = if asset.url.contains("/1.0.0/") {
        "1.0.0"
    } else {
        "2.0.0"
    };
    Ok(ReleaseManifest {
        components: [(
            "kit".into(),
            Needs {
                requires: [
                    ("compiler".into(), format!("={compiler}")),
                    ("analyzer".into(), "=0.1.0".into()),
                ]
                .into(),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    })
}

fn choose(versions: &[&str]) -> Selection {
    Selection {
        checked: ["kit".to_owned()].into(),
        versions: [(
            "kit".to_owned(),
            versions
                .iter()
                .map(|version| (*version).to_owned())
                .collect(),
        )]
        .into(),
        ..Default::default()
    }
}

#[test]
fn two_bundles_share_one_component_and_retain_distinct_exact_compilers() {
    let catalog = Catalog::parse(CATALOG).unwrap();
    let ownership = Ownership::default();
    let newest: BTreeMap<_, _> = [("editor".into(), Release::bare("1.0.0"))].into();
    let parallel = [
        ("kit".into(), vec![kit("2.0.0"), kit("1.0.0")]),
        (
            "compiler".into(),
            vec![Release::bare("2.0.0"), Release::bare("1.0.0")],
        ),
        (
            "analyzer".into(),
            vec![Release::bare("0.2.0"), Release::bare("0.1.0")],
        ),
    ]
    .into();
    let planning = Planning {
        catalog: &catalog,
        installed: &[],
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    let (plan, _) = planning
        .build_with_release_metadata(
            "editor",
            &choose(&["1.0.0", "2.0.0"]),
            &Needs::default(),
            descriptor,
        )
        .unwrap();
    let instances = plan.profile_instances.as_ref().unwrap();
    assert_eq!(
        instances["compiler"],
        ["1.0.0".into(), "2.0.0".into()].into()
    );
    assert_eq!(instances["analyzer"], ["0.1.0".into()].into());
    assert_eq!(
        plan.changes.iter().filter(|c| c.id() == "analyzer").count(),
        1
    );
    assert_eq!(
        plan.changes.iter().filter(|c| c.id() == "compiler").count(),
        2
    );
    assert!(
        conflicts_with(&catalog, &plan, &[], descriptor)
            .unwrap()
            .is_empty()
    );

    // Apply just the receipt and model successful installations; the next
    // real plan must keep the one shared analyzer even when removing a kit.
    let temp = tempfile::tempdir().unwrap();
    let home = yog_home::Home::at(temp.path().to_path_buf());
    Ownership::commit(&home, plan.ownership.as_ref().unwrap()).unwrap();
    let ownership = Ownership::read(&home).unwrap();
    let installed: Vec<_> = plan
        .changes
        .iter()
        .map(|change| Found {
            id: change.id().into(),
            version: change.version().into(),
            path: None,
            managed: true,
        })
        .collect();
    let updated = Planning {
        catalog: &catalog,
        installed: &installed,
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    let mut retained = ownership.selection(&catalog, "editor", &installed);
    assert_eq!(
        retained.derived_versions["compiler"],
        ["1.0.0".into(), "2.0.0".into()].into()
    );
    retained
        .versions
        .insert("kit".into(), ["2.0.0".into()].into());
    let (plan, _) = updated
        .build_with_release_metadata("editor", &retained, &Needs::default(), descriptor)
        .unwrap();
    assert!(plan.changes.iter().any(|change| matches!(change, Change::Remove { id, version } if id == "kit" && version == "1.0.0")));
    assert!(!plan.changes.iter().any(|change| change.id() == "analyzer"));
    assert!(plan.changes.iter().any(|change| matches!(change, Change::Remove { id, version } if id == "compiler" && version == "1.0.0")));
    assert!(
        conflicts_with(&catalog, &plan, &installed, descriptor)
            .unwrap()
            .is_empty()
    );
    // Independently selected pins are not garbage collected along with SDK dependencies.
    retained
        .derived_versions
        .get_mut("compiler")
        .unwrap()
        .remove("1.0.0");
    let (manual, _) = updated
        .build_with_release_metadata("editor", &retained, &Needs::default(), descriptor)
        .unwrap();
    assert!(!manual.changes.iter().any(|change| matches!(change, Change::Remove { id, version } if id == "compiler" && version == "1.0.0")));
    // A second channel that still owns SDK 1 keeps the identical installed
    // SDK and compiler instances alive when the first channel relinquishes them.
    let mut preview_selection = choose(&["1.0.0"]);
    super::version_scoped::expand(
        &planning,
        &mut preview_selection,
        &Needs::default(),
        descriptor,
    )
    .unwrap();
    Ownership::commit(
        &home,
        &super::ownership::OwnershipChange {
            product: "preview".into(),
            selection: Some(preview_selection),
            external: Vec::new(),
        },
    )
    .unwrap();
    let ownership = Ownership::read(&home).unwrap();
    let mut installed = installed;
    installed.push(Found {
        id: "preview".into(),
        version: "1.0.0".into(),
        path: None,
        managed: true,
    });
    let updated = Planning {
        catalog: &catalog,
        installed: &installed,
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    let mut retained = ownership.selection(&catalog, "editor", &installed);
    retained
        .versions
        .insert("kit".into(), ["2.0.0".into()].into());
    let (plan, _) = updated
        .build_with_release_metadata("editor", &retained, &Needs::default(), descriptor)
        .unwrap();
    assert!(!plan.changes.iter().any(|change| matches!(change, Change::Remove { id, .. } if id == "compiler" || id == "kit" || id == "analyzer")));
}

#[test]
fn missing_or_non_exact_bundle_metadata_rejects_plan() {
    let catalog = Catalog::parse(CATALOG).unwrap();
    let ownership = Ownership::default();
    let newest = [("editor".into(), Release::bare("1.0.0"))].into();
    let parallel = [("kit".into(), vec![kit("1.0.0")])].into();
    let planning = Planning {
        catalog: &catalog,
        installed: &[],
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    assert!(
        planning
            .build_with_release_metadata(
                "editor",
                &choose(&["2.0.0"]),
                &Needs::default(),
                descriptor
            )
            .is_err()
    );
    let result = planning.build_with_release_metadata(
        "editor",
        &choose(&["1.0.0"]),
        &Needs::default(),
        |repo, asset| {
            let mut metadata = descriptor(repo, asset)?;
            metadata
                .components
                .get_mut("kit")
                .unwrap()
                .requires
                .insert("compiler".into(), "^1.0".into());
            Ok(metadata)
        },
    );
    assert!(result.err().unwrap().contains("must be exact"));
}

#[test]
fn default_versioned_bundle_root_follows_updates_but_keeps_exact_dependencies_derived() {
    let catalog = Catalog::parse(CATALOG).unwrap();
    let ownership = Ownership::default();
    let newest = [("editor".into(), Release::bare("1.0.0"))].into();
    let parallel = [
        ("kit".into(), vec![kit("2.0.0"), kit("1.0.0")]),
        (
            "compiler".into(),
            vec![Release::bare("2.0.0"), Release::bare("1.0.0")],
        ),
        ("analyzer".into(), vec![Release::bare("0.1.0")]),
    ]
    .into();
    let planning = Planning {
        catalog: &catalog,
        installed: &[],
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    let (plan, _) = planning
        .build_with_release_metadata(
            "editor",
            &Selection {
                checked: ["kit".into()].into(),
                ..Selection::default()
            },
            &Needs::default(),
            descriptor,
        )
        .unwrap();
    let normalized = plan.ownership.unwrap().selection.unwrap();
    assert_eq!(
        normalized.automatic_versions["kit"],
        ["2.0.0".into()].into()
    );
    assert_eq!(
        normalized.derived_versions["compiler"],
        ["2.0.0".into()].into()
    );
    assert_eq!(
        normalized.derived_versions["analyzer"],
        ["0.1.0".into()].into()
    );
    assert!(!normalized.automatic_versions.contains_key("compiler"));
    assert!(!normalized.derived_versions.contains_key("kit"));
}
