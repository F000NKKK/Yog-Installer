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
