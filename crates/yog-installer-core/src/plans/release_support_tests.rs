use super::{
    compat::{Needs, RELEASE_MANIFEST, ReleaseManifest},
    overview::conflicts_with,
    ownership::Ownership,
    selection::Selection,
    versioned::Planning,
};
use crate::sources::{
    catalog::Catalog,
    releases::{Asset, Release},
};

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
[[workload]]
id = "work"
name = "Work"
description = ""
required = []
optional = ["analyzer", "unsupported"]
[[component]]
id = "cli"
name = "CLI"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "cli", executable = { name = "cli", version_prefix = "cli " } }
[[component]]
id = "analyzer"
name = "Analyzer"
description = ""
group = "tools"
parallel_versions = true
source = { kind = "crate", name = "analyzer", executable = { name = "analyzer", version_prefix = "analyzer " } }
[[component]]
id = "unsupported"
name = "Unsupported"
description = ""
group = "tools"
source = { kind = "crate", name = "unsupported" }
"#;

#[test]
fn product_release_support_is_optional_and_limits_selected_versions() {
    let catalog = Catalog::parse(CATALOG).unwrap();
    let mut editor = Release::bare("2.0.0");
    editor.assets.push(Asset {
        name: RELEASE_MANIFEST.into(),
        url: "https://github.com/owner/editor/releases/download/2.0.0/yog-release.json".into(),
        size: 10,
        sha256: Some("a".repeat(64)),
    });
    let newest = [
        ("editor".into(), editor),
        ("analyzer".into(), Release::bare("2.0.0")),
        ("unsupported".into(), Release::bare("1.0.0")),
    ]
    .into();
    let parallel = [
        ("cli".into(), vec![Release::bare("1.0.0")]),
        (
            "analyzer".into(),
            vec![Release::bare("2.0.0"), Release::bare("1.0.0")],
        ),
    ]
    .into();
    let ownership = Ownership::default();
    let planning = Planning {
        catalog: &catalog,
        installed: &[],
        newest: &newest,
        parallel: &parallel,
        ownership: &ownership,
    };
    let manifest: ReleaseManifest = serde_json::from_str(
        r#"{"requires":{"cli":"=1.0.0"},"supports":{"analyzer":">=1.0.0, <2.0.0"}}"#,
    )
    .unwrap();
    let needs: Needs = manifest.needs("editor");
    let read = |_: &str, _: &Asset| Ok(manifest.clone());
    let (base, _) = planning
        .build_with_release_metadata("editor", &Selection::default(), &needs, read)
        .unwrap();
    assert!(base.profile_versions.as_ref().unwrap().contains_key("cli"));
    assert!(
        !base
            .profile_versions
            .as_ref()
            .unwrap()
            .contains_key("analyzer")
    );
    assert!(
        !base
            .supported_components
            .as_ref()
            .unwrap()
            .contains_key("unsupported")
    );
    assert!(
        conflicts_with(&catalog, &base, &[], read)
            .unwrap()
            .is_empty()
    );

    let selection = Selection {
        checked: ["analyzer".into()].into(),
        ..Default::default()
    };
    let (plan, _) = planning
        .build_with_release_metadata("editor", &selection, &needs, read)
        .unwrap();
    assert_eq!(plan.profile_versions.as_ref().unwrap()["analyzer"], "1.0.0");
    assert!(
        conflicts_with(&catalog, &plan, &[], read)
            .unwrap()
            .is_empty()
    );
    let invalid = Selection {
        checked: ["analyzer".into(), "unsupported".into()].into(),
        versions: [("analyzer".into(), ["2.0.0".into()].into())].into(),
        ..Default::default()
    };
    let (plan, _) = planning
        .build_with_release_metadata("editor", &invalid, &needs, read)
        .unwrap();
    let conflicts = conflicts_with(&catalog, &plan, &[], read).unwrap();
    assert!(
        conflicts
            .iter()
            .any(|c| c.needs == "analyzer" && c.found.as_deref() == Some("2.0.0"))
    );
    assert!(
        conflicts
            .iter()
            .any(|c| c.needs == "unsupported" && c.requirement == "not supported")
    );
}

#[test]
fn editor_upgrade_refreshes_automatic_base_and_removes_only_unused_owned_instances() {
    use super::selection::Change;
    use crate::machine::detect::Found;
    let catalog = Catalog::parse(CATALOG).unwrap();
    let ownership = Ownership::default();
    let old_release = [("editor".into(), Release::bare("1.0.0"))].into();
    let parallel = [
        (
            "cli".into(),
            vec![Release::bare("1.0.0"), Release::bare("2.0.0")],
        ),
        ("analyzer".into(), vec![Release::bare("1.0.0")]),
    ]
    .into();
    let old_needs: Needs = serde_json::from_str(r#"{"requires":{"cli":"=1.0.0"}}"#).unwrap();
    let old = Planning {
        catalog: &catalog,
        installed: &[],
        newest: &old_release,
        parallel: &parallel,
        ownership: &ownership,
    };
    let (old_plan, _) = old
        .build_with_needs("editor", &Selection::default(), &old_needs)
        .unwrap();
    let auto = old_plan.ownership.as_ref().unwrap();
    assert_eq!(
        auto.selection.as_ref().unwrap().derived_components,
        ["cli".into()].into()
    );
    assert_eq!(
        auto.selection.as_ref().unwrap().derived_versions["cli"],
        ["1.0.0".into()].into()
    );
    let temp = tempfile::tempdir().unwrap();
    let home = yog_home::Home::at(temp.path().to_path_buf());
    Ownership::commit(&home, auto).unwrap();
    let ownership = Ownership::read(&home).unwrap();
    let installed = [
        Found {
            id: "editor".into(),
            version: "1.0.0".into(),
            path: None,
            managed: true,
        },
        Found {
            id: "cli".into(),
            version: "1.0.0".into(),
            path: None,
            managed: true,
        },
        Found {
            id: "unsupported".into(),
            version: "9.0.0".into(),
            path: None,
            managed: false,
        },
    ];
    let new_release = [("editor".into(), Release::bare("2.0.0"))].into();
    let new_needs: Needs =
        serde_json::from_str(r#"{"requires":{"cli":"=2.0.0","analyzer":"=1.0.0"}}"#).unwrap();
    let planning = Planning {
        catalog: &catalog,
        installed: &installed,
        newest: &new_release,
        parallel: &parallel,
        ownership: &ownership,
    };
    let selection = ownership.selection(&catalog, "editor", &installed);
    let (plan, _) = planning
        .build_with_needs("editor", &selection, &new_needs)
        .unwrap();
    assert!(matches!(&plan.changes[0], Change::Install { .. }));
    assert!(plan.changes.iter().any(|change| matches!(change, Change::Install { id, version } if id == "cli" && version == "2.0.0")));
    assert!(plan.changes.iter().any(|change| matches!(change, Change::Install { id, version } if id == "analyzer" && version == "1.0.0")));
    assert!(plan.changes.iter().any(|change| matches!(change, Change::Remove { id, version } if id == "cli" && version == "1.0.0")));
    assert!(
        !plan
            .changes
            .iter()
            .any(|change| change.id() == "unsupported")
    );
    // The dependency installs precede replacement of the IDE; retirement
    // of the old automatic base follows it.
    let replacement = plan
        .changes
        .iter()
        .position(|change| change.id() == "editor")
        .unwrap();
    assert!(
        plan.changes[..replacement]
            .iter()
            .all(|change| matches!(change, Change::Install { .. }))
    );
    assert!(
        plan.changes[replacement + 1..]
            .iter()
            .all(|change| matches!(change, Change::Remove { .. }))
    );
    // A manually pinned version is not silently discarded.
    let mut manual = selection;
    manual.derived_versions.clear();
    manual.derived_components.clear();
    let (manual_plan, _) = planning
        .build_with_needs("editor", &manual, &new_needs)
        .unwrap();
    assert!(!manual_plan.changes.iter().any(|change| matches!(change, Change::Remove { id, version } if id == "cli" && version == "1.0.0")));
}
