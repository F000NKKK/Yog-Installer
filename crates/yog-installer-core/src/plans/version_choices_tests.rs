use super::*;
use crate::{catalog::Catalog, detect::Found, ownership::Ownership};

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
id = "tool"
name = "Tool"
description = ""
group = "tooling"
parallel_versions = true
minimum_version = "1.0.0"
source = { kind = "crate", name = "tool", executable = { name = "tool", version_prefix = "tool " } }

[[component]]
id = "compiler"
name = "Compiler"
description = ""
group = "tooling"
parallel_versions = true
supported_toolchains = ["1.99.0"]
source = { kind = "rustup", toolchain = "1.100.0" }
"#;

fn releases(versions: &[&str]) -> Vec<Release> {
    versions
        .iter()
        .map(|version| Release::bare(version))
        .collect()
}

fn present(version: &str) -> Found {
    Found {
        id: "tool".into(),
        version: version.into(),
        path: None,
        managed: true,
    }
}

fn plan() -> Plan {
    Plan {
        changes: Vec::new(),
        releases: BTreeMap::new(),
        rust_toolchains: BTreeMap::new(),
        compiler_conflicts: Vec::new(),
        archive_issues: Vec::new(),
        profile_versions: None,
        profile_instances: Some([("tool".into(), ["1.0.2".into(), "2.0.1".into()].into())].into()),
        supported_components: None,
        compatibility_releases: BTreeMap::new(),
        ownership: None,
    }
}

#[test]
fn compatible_majors_and_channels_are_compact_without_losing_exact_pins() {
    let catalog = Catalog::parse(CATALOG).unwrap();
    let published = BTreeMap::from([
        (
            "tool".into(),
            releases(&[
                "0.99.9",
                "1.0.2",
                "1.4.0",
                "1.3.8",
                "2.0.1",
                "2.2.3",
                "3.0.0-beta.1",
                "3.0.0-beta.2",
                "3.0.0-rc.1",
                "3.0.0",
            ]),
        ),
        ("compiler".into(), releases(&["1.100.0", "1.99.0"])),
    ]);
    let inventory = [present("1.2.0"), present("0.8.0")]; // old unavailable / unsupported
    let ownership = Ownership::default();
    let newest = BTreeMap::new();
    let planning = Planning {
        catalog: &catalog,
        installed: &inventory,
        newest: &newest,
        parallel: &published,
        ownership: &ownership,
    };
    let needs = Needs {
        supports: Some([("tool".into(), "*".into()), ("compiler".into(), "*".into())].into()),
        ..Needs::default()
    };
    let choices = planning.version_choices(&needs, &plan());
    assert_eq!(
        choices["tool"].offered,
        ["3.0.0", "3.0.0-rc.1", "3.0.0-beta.2", "2.2.3", "1.4.0"]
    );
    assert!(choices["tool"].compatible.contains("1.2.0"));
    assert!(choices["tool"].compatible.contains("1.0.2"));
    assert!(choices["tool"].compatible.contains("2.0.1"));
    assert!(!choices["tool"].compatible.contains("0.8.0"));
    assert_eq!(choices["compiler"].offered, ["1.100.0", "1.99.0"]);
    assert_eq!(planning.parallel["tool"].len(), 10); // exact resolution is unchanged

    let historical = Needs {
        requires: [("tool".into(), ">=1.0.0, <2.1.0".into())].into(),
        ..Needs::default()
    };
    let choices = planning.version_choices(&historical, &plan());
    assert_eq!(choices["tool"].offered, ["2.0.1", "1.4.0"]);
    let restricted = Needs {
        supports: Some([("compiler".into(), "*".into())].into()),
        ..Needs::default()
    };
    assert_eq!(
        planning.version_choices(&restricted, &plan())["tool"],
        VersionChoices::default()
    );
}

#[test]
fn ambiguous_version_families_are_not_silently_discarded() {
    let raw = releases(&["legacy-2025", "legacy-2024", "1.0.0-123", "1.0.0-124"]);
    assert_eq!(
        offered(
            &Source::Git {
                repo: "owner/repo".into()
            },
            raw.iter()
        )
        .len(),
        4
    );
    let jdk = releases(&["21.0.5+11", "21.0.5+9", "21.0.4+7"]);
    assert_eq!(
        offered(&Source::Adoptium { major: 21 }, jdk.iter()),
        ["21.0.5+11"]
    );
}
