use super::{Transition, maintenance::Lease};
use crate::{
    catalog::Catalog,
    engine::{Mode, Plan, apply, apply_scoped},
    install::Context,
    ownership::{Ownership, OwnershipChange},
    progress::{Cancel, Event},
    selection::{Change, Selection},
};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use yog_home::{
    Home,
    components::{Components, Installed},
};

const STABLE: &str = "fixture.stable";
const NIGHTLY: &str = "fixture.nightly";
const CLI: &str = "fixture.cli";
const ANALYZER: &str = "fixture.analyzer";
const CATALOG: &str = r#"
[[group]]
id = "tooling"
name = "Tools"

[[product]]
id = "fixture.stable"
name = "Stable"
description = ""
workloads = []
program = "editor"
source = { kind = "crate", name = "fixture-stable" }

[[product]]
id = "fixture.nightly"
name = "Nightly"
description = ""
workloads = []
program = "editor"
source = { kind = "crate", name = "fixture-nightly" }

[[component]]
id = "fixture.cli"
name = "Supervisor"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "fixture-cli", executable = { name = "fixture", version_prefix = "fixture " } }
lifecycle = { versions = ">=1.0.0", executable = "fixture", stop = ["services", "stop"], start = ["services", "start"], health = ["services", "status", "--json", "--require-ready", "literal ; $value"], watches = ["fixture.analyzer"] }

[[component]]
id = "fixture.analyzer"
name = "Analyzer"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "fixture-analyzer", executable = { name = "analyzer", version_prefix = "analyzer " } }
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    home: Home,
    catalog: Catalog,
    cancel: Cancel,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().join("home"));
        let catalog = Catalog::parse(CATALOG).unwrap();
        let mut receipts = Components::default();
        for product in [STABLE, NIGHTLY] {
            let path = home.product_dir(product, "1.0.0").join("editor");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "editor fixture").unwrap();
            receipts.put(Installed {
                id: product.into(),
                version: "1.0.0".into(),
                path,
            });
        }
        for version in ["1.0.0", "2.0.0"] {
            let path = home.component_dir(CLI, version).join("bin/fixture");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            // The Installer invokes the executable directly, with literal
            // argv. A fixture shebang is not the Installer invoking a shell.
            std::fs::write(
                &path,
                format!(
                    r#"#!/bin/sh
if [ "$1" = "--version" ]; then
    printf '%s\n' 'fixture {version}'
    exit 0
fi
printf '%s|{version}' "$YOG_PRODUCT_ID" >> "$YOG_HOME/events"
for value in "$@"; do printf '|%s' "$value" >> "$YOG_HOME/events"; done
printf '\n' >> "$YOG_HOME/events"
case "$2" in
    stop) [ ! -f "$YOG_HOME/fail-stop" ] || exit 11 ;;
    start) [ ! -f "$YOG_HOME/fail-start" ] || exit 12
           if [ -f "$YOG_HOME/must-see-committed" ]; then
              grep -F '"2.0.0"' "$YOG_HOME/component-ownership.toml" >/dev/null || exit 14
           fi ;;
    status) [ ! -f "$YOG_HOME/fail-health" ] || exit 13
            if [ -f "$YOG_HOME/must-see-old-worker" ]; then
              [ -f "$(cat "$YOG_HOME/must-see-old-worker")" ] || exit 15
            fi ;;
esac
"#
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            receipts.put(Installed {
                id: CLI.into(),
                version: version.into(),
                path,
            });
            let path = home.component_dir(ANALYZER, version).join("bin/analyzer");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "unused fixture").unwrap();
            receipts.put(Installed {
                id: ANALYZER.into(),
                version: version.into(),
                path,
            });
        }
        receipts.write(&home.components_file()).unwrap();
        for product in [STABLE, NIGHTLY] {
            Ownership::commit(&home, &ownership(product, "1.0.0", "1.0.0")).unwrap();
        }
        Self {
            _dir: dir,
            home,
            catalog,
            cancel: Cancel::default(),
        }
    }

    fn context(&self) -> Context<'_> {
        Context {
            home: &self.home,
            cancel: &self.cancel,
            sink: &ignore_event,
            cargo_bin: self.home.root().join("bin"),
        }
    }

    fn events(&self) -> Vec<String> {
        std::fs::read_to_string(self.home.root().join("events"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn pin(&self, product: &str, component: &str) -> BTreeSet<String> {
        Ownership::read(&self.home)
            .unwrap()
            .recorded(product)
            .unwrap()
            .versions[component]
            .clone()
    }

    fn marker(&self, name: &str) {
        std::fs::write(self.home.root().join(name), "").unwrap();
    }
}

fn ignore_event(_: Event) {}

fn ownership(product: &str, cli: &str, analyzer: &str) -> OwnershipChange {
    OwnershipChange {
        product: product.into(),
        selection: Some(Selection {
            checked: [CLI.into(), ANALYZER.into()].into(),
            versions: [
                (CLI.into(), [cli.into()].into()),
                (ANALYZER.into(), [analyzer.into()].into()),
            ]
            .into(),
            ..Default::default()
        }),
        external: Vec::new(),
    }
}

fn plan(cli: &str, analyzer: &str) -> Plan {
    Plan {
        changes: Vec::new(),
        releases: BTreeMap::new(),
        rust_toolchains: BTreeMap::new(),
        compiler_conflicts: Vec::new(),
        archive_issues: Vec::new(),
        profile_instances: None,
        supported_components: None,
        profile_versions: Some(
            [
                (STABLE.into(), "1.0.0".into()),
                (CLI.into(), cli.into()),
                (ANALYZER.into(), analyzer.into()),
            ]
            .into(),
        ),
        compatibility_releases: BTreeMap::new(),
        ownership: Some(ownership(STABLE, cli, analyzer)),
    }
}

#[test]
fn literal_commands_stop_only_old_stable_then_start_and_check_new_version() {
    let fixture = Fixture::new();
    fixture.marker("must-see-committed");
    apply_scoped(
        &fixture.catalog,
        &plan("2.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|2.0.0|services|start",
            "fixture.stable|2.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
    assert_eq!(fixture.pin(STABLE, CLI), ["2.0.0".into()].into());
    assert_eq!(fixture.pin(NIGHTLY, CLI), ["1.0.0".into()].into());
}

#[test]
fn watched_analyzer_switch_restarts_only_unchanged_supervisor_in_selected_profile() {
    let fixture = Fixture::new();
    apply_scoped(
        &fixture.catalog,
        &plan("1.0.0", "2.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|1.0.0|services|start",
            "fixture.stable|1.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
    assert_eq!(fixture.pin(NIGHTLY, ANALYZER), ["1.0.0".into()].into());
}

#[test]
fn failed_stop_aborts_before_receipt_or_product_file_mutation() {
    let fixture = Fixture::new();
    fixture.marker("fail-stop");
    let mut uninstall = plan("1.0.0", "1.0.0");
    uninstall.profile_versions = None;
    uninstall.ownership = Some(OwnershipChange {
        product: STABLE.into(),
        selection: None,
        external: Vec::new(),
    });
    uninstall.changes = vec![Change::Remove {
        id: STABLE.into(),
        version: "1.0.0".into(),
    }];
    let error = apply_scoped(
        &fixture.catalog,
        &uninstall,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap_err();
    assert!(error.contains("before installation changes"), "{error}");
    assert!(
        fixture
            .home
            .product_dir(STABLE, "1.0.0")
            .join("editor")
            .is_file()
    );
    assert_eq!(fixture.pin(STABLE, CLI), ["1.0.0".into()].into());
    assert_eq!(fixture.events(), ["fixture.stable|1.0.0|services|stop"]);
    assert!(Lease::acquire(&fixture.home, STABLE).is_ok());
}

#[test]
fn health_failure_preserves_committed_selection_and_retry_starts_without_stopping_old() {
    let fixture = Fixture::new();
    fixture.marker("fail-health");
    let error = apply_scoped(
        &fixture.catalog,
        &plan("2.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap_err();
    assert!(
        error.contains("profile selection committed; service not ready"),
        "{error}"
    );
    assert_eq!(fixture.pin(STABLE, CLI), ["2.0.0".into()].into());
    assert_eq!(fixture.pin(NIGHTLY, CLI), ["1.0.0".into()].into());
    assert!(!fixture.events().iter().any(|e| e.starts_with(NIGHTLY)));
    std::fs::remove_file(fixture.home.root().join("fail-health")).unwrap();
    let mut retry = plan("2.0.0", "1.0.0");
    retry.ownership = None;
    apply_scoped(
        &fixture.catalog,
        &retry,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture
            .events()
            .iter()
            .filter(|e| e.ends_with("|stop"))
            .count(),
        1
    );
    assert_eq!(
        fixture
            .events()
            .iter()
            .filter(|e| e.ends_with("|start"))
            .count(),
        2
    );
}

#[test]
fn lease_held_during_stop_distinct_per_product_and_released_before_start() {
    let fixture = Fixture::new();
    let target = plan("2.0.0", "1.0.0");
    let transition = Transition::prepare(
        &fixture.catalog,
        STABLE,
        target.profile_versions.as_ref().unwrap(),
        &[],
        &fixture.home,
    )
    .unwrap();
    assert!(Lease::acquire(&fixture.home, STABLE).is_err());
    let nightly = Lease::acquire(&fixture.home, NIGHTLY).unwrap();
    transition.stop(&fixture.context()).unwrap();
    assert!(Lease::acquire(&fixture.home, STABLE).is_err());
    // Simulate the commit before the post-commit hook.
    Ownership::commit(&fixture.home, &ownership(STABLE, "2.0.0", "1.0.0")).unwrap();
    transition.start(&fixture.context()).unwrap();
    assert!(Lease::acquire(&fixture.home, STABLE).is_ok());
    assert!(Lease::acquire(&fixture.home, NIGHTLY).is_err());
    drop(nightly);
    assert!(Lease::acquire(&fixture.home, NIGHTLY).is_ok());
    assert!(
        fixture
            .home
            .root()
            .join("maintenance")
            .join(STABLE)
            .join("service.lock")
            .is_file()
    );
}

#[test]
fn shared_existing_version_and_unscoped_mutation_are_rejected_without_stopping() {
    let fixture = Fixture::new();
    let mut target = plan("2.0.0", "1.0.0");
    target.changes = vec![Change::Remove {
        id: CLI.into(),
        version: "1.0.0".into(),
    }];
    let error = Transition::prepare(
        &fixture.catalog,
        STABLE,
        target.profile_versions.as_ref().unwrap(),
        &target.changes,
        &fixture.home,
    )
    .err()
    .unwrap();
    assert!(error.contains(NIGHTLY));
    let unscoped = apply(
        &fixture.catalog,
        &target,
        Mode::default(),
        true,
        &fixture.context(),
    )
    .unwrap_err();
    assert!(unscoped.contains("explicit product profile"));
    assert!(fixture.events().is_empty());
}

#[test]
fn external_or_wrong_executable_receipt_is_not_executed() {
    let fixture = Fixture::new();
    let mut receipts = Components::read(&fixture.home.components_file()).unwrap();
    let external = fixture.home.component_dir(CLI, "1.0.0").join("bin/fixture");
    receipts.put(Installed {
        id: CLI.into(),
        version: "2.0.0".into(),
        path: external,
    });
    receipts.write(&fixture.home.components_file()).unwrap();
    let target = plan("2.0.0", "1.0.0");
    assert!(
        apply_scoped(
            &fixture.catalog,
            &target,
            Mode::default(),
            true,
            &fixture.context(),
            STABLE
        )
        .is_err()
    );
    assert!(fixture.events().is_empty());
}

#[test]
fn older_version_without_lifecycle_contract_is_not_called() {
    let mut fixture = Fixture::new();
    fixture
        .catalog
        .components
        .iter_mut()
        .find(|c| c.id == CLI)
        .unwrap()
        .lifecycle
        .as_mut()
        .unwrap()
        .versions = ">=2.0.0".into();
    apply_scoped(
        &fixture.catalog,
        &plan("2.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|2.0.0|services|start",
            "fixture.stable|2.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
}

#[test]
fn dropping_nonactive_pin_stops_its_own_profile_even_if_other_profile_keeps_files() {
    let fixture = Fixture::new();
    let mut prior = ownership(STABLE, "2.0.0", "1.0.0");
    prior
        .selection
        .as_mut()
        .unwrap()
        .versions
        .get_mut(CLI)
        .unwrap()
        .insert("1.0.0".into());
    Ownership::commit(&fixture.home, &prior).unwrap();
    apply_scoped(
        &fixture.catalog,
        &plan("2.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture
            .events()
            .iter()
            .filter(|e| e.ends_with("|stop"))
            .collect::<Vec<_>>(),
        ["fixture.stable|1.0.0|services|stop"]
    );
    assert_eq!(fixture.pin(NIGHTLY, CLI), ["1.0.0".into()].into());
    assert!(
        fixture
            .home
            .component_dir(CLI, "1.0.0")
            .join("bin/fixture")
            .exists()
    );
}

#[test]
fn cancellation_after_intentional_stop_never_restarts_or_mutates_files() {
    let fixture = Fixture::new();
    let sink = |event: Event| {
        if matches!(event, Event::Output { line, .. } if line.contains("Service stop:")) {
            fixture.cancel.cancel();
        }
    };
    let context = Context {
        sink: &sink,
        ..fixture.context()
    };
    let mut uninstall = plan("1.0.0", "1.0.0");
    uninstall.profile_versions = None;
    uninstall.ownership = Some(OwnershipChange {
        product: STABLE.into(),
        selection: None,
        external: Vec::new(),
    });
    uninstall.changes = vec![Change::Remove {
        id: STABLE.into(),
        version: "1.0.0".into(),
    }];
    assert_eq!(
        apply_scoped(
            &fixture.catalog,
            &uninstall,
            Mode::default(),
            true,
            &context,
            STABLE
        )
        .unwrap_err(),
        crate::progress::CANCELLED
    );
    assert_eq!(fixture.events(), ["fixture.stable|1.0.0|services|stop"]);
    assert!(
        fixture
            .home
            .product_dir(STABLE, "1.0.0")
            .join("editor")
            .is_file()
    );
    assert_eq!(fixture.pin(STABLE, CLI), ["1.0.0".into()].into());
    assert!(Lease::acquire(&fixture.home, STABLE).is_ok());
}

#[test]
fn shared_watched_worker_files_cannot_be_removed_under_another_profile() {
    let fixture = Fixture::new();
    let mut target = plan("1.0.0", "2.0.0");
    target.changes = vec![Change::Remove {
        id: ANALYZER.into(),
        version: "1.0.0".into(),
    }];
    let error = Transition::prepare(
        &fixture.catalog,
        STABLE,
        target.profile_versions.as_ref().unwrap(),
        &target.changes,
        &fixture.home,
    )
    .err()
    .unwrap();
    assert!(error.contains(NIGHTLY));
    assert!(fixture.events().is_empty());
}

#[test]
fn stop_only_lifecycle_does_not_start_or_probe_afterward() {
    let mut fixture = Fixture::new();
    let lifecycle = fixture
        .catalog
        .components
        .iter_mut()
        .find(|c| c.id == CLI)
        .unwrap()
        .lifecycle
        .as_mut()
        .unwrap();
    lifecycle.start = None;
    lifecycle.health = None;
    apply_scoped(
        &fixture.catalog,
        &plan("2.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(fixture.events(), ["fixture.stable|1.0.0|services|stop"]);
    assert_eq!(fixture.pin(STABLE, CLI), ["2.0.0".into()].into());
}

#[test]
fn symlink_at_expected_path_is_not_executed() {
    let fixture = Fixture::new();
    let path = fixture.home.component_dir(CLI, "2.0.0").join("bin/fixture");
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(
        fixture.home.component_dir(CLI, "1.0.0").join("bin/fixture"),
        path,
    )
    .unwrap();
    assert!(
        apply_scoped(
            &fixture.catalog,
            &plan("2.0.0", "1.0.0"),
            Mode::default(),
            true,
            &fixture.context(),
            STABLE
        )
        .is_err()
    );
    assert!(fixture.events().is_empty());
}

#[test]
fn maintenance_lock_child_probe() {
    // When run as a separate test process this proves OS advisory locking
    // using the same Rust File::try_lock API as the real CLI.
    let Some(home) = std::env::var_os("FIXTURE_SERVICE_LEASE_HOME") else {
        return;
    };
    let home = Home::at(home.into());
    let expect_busy = std::env::var_os("FIXTURE_SERVICE_LEASE_BUSY").is_some();
    assert_eq!(Lease::acquire(&home, STABLE).is_err(), expect_busy);
    assert!(Lease::acquire(&home, NIGHTLY).is_ok());
}

#[test]
fn maintenance_exclusion_is_visible_in_a_separate_process() {
    let fixture = Fixture::new();
    let child = |busy| {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "plans::lifecycle::tests::maintenance_lock_child_probe",
            ])
            .env("FIXTURE_SERVICE_LEASE_HOME", fixture.home.root());
        if busy {
            command.env("FIXTURE_SERVICE_LEASE_BUSY", "1");
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    };
    let stable = Lease::acquire(&fixture.home, STABLE).unwrap();
    child(true);
    drop(stable);
    child(false);
}

#[test]
fn apt_staging_accepts_only_new_isolated_watched_versions_without_changing_owner() {
    let fixture = Fixture::new();
    let before = Ownership::read(&fixture.home).unwrap();
    let new = Change::Install {
        id: ANALYZER.into(),
        version: "3.0.0".into(),
    };
    // APT only stages a target dependency when it does not exist yet.
    // The later scoped transition performs stop, package update and commit.
    Transition::check_unscoped(&fixture.catalog, &[new], &fixture.home).unwrap();
    assert_eq!(Ownership::read(&fixture.home).unwrap(), before);
    assert!(fixture.events().is_empty());
    let existing = Change::Install {
        id: ANALYZER.into(),
        version: "1.0.0".into(),
    };
    assert!(Transition::check_unscoped(&fixture.catalog, &[existing], &fixture.home).is_err());
    assert_eq!(Ownership::read(&fixture.home).unwrap(), before);
}

#[test]
fn removing_optional_watched_binding_stops_without_starting_until_selected_again() {
    let mut fixture = Fixture::new();
    fixture
        .catalog
        .components
        .iter_mut()
        .find(|c| c.id == CLI)
        .unwrap()
        .lifecycle
        .as_mut()
        .unwrap()
        .start_requires = vec![ANALYZER.into()];
    fixture.catalog.check().unwrap();
    let mut without = plan("1.0.0", "1.0.0");
    without.profile_versions.as_mut().unwrap().remove(ANALYZER);
    let selection = without
        .ownership
        .as_mut()
        .unwrap()
        .selection
        .as_mut()
        .unwrap();
    selection.checked.remove(ANALYZER);
    selection.versions.remove(ANALYZER);
    apply_scoped(
        &fixture.catalog,
        &without,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(fixture.events(), ["fixture.stable|1.0.0|services|stop"]);
    assert_eq!(fixture.pin(NIGHTLY, ANALYZER), ["1.0.0".into()].into());
    apply_scoped(
        &fixture.catalog,
        &plan("1.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|1.0.0|services|start",
            "fixture.stable|1.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
}

#[test]
fn explicit_external_binding_does_not_run_lifecycle_or_block_managed_transition() {
    let fixture = Fixture::new();
    let mut receipts = Components::read(&fixture.home.components_file()).unwrap();
    receipts.remove(CLI, "2.0.0");
    receipts.write(&fixture.home.components_file()).unwrap();
    // The external binary has the same reported version as the target.
    // It must never be invoked by the Installer lifecycle, even to probe.
    let external = fixture.home.root().join("external-fixture");
    std::fs::write(&external, "#!/bin/sh\nexit 99\n").unwrap();
    std::fs::set_permissions(&external, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut target = plan("2.0.0", "1.0.0");
    target.ownership.as_mut().unwrap().external = vec![crate::ownership::ExternalBinding {
        id: CLI.into(),
        version: "2.0.0".into(),
        path: external.clone(),
    }];
    apply_scoped(
        &fixture.catalog,
        &target,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(fixture.events(), ["fixture.stable|1.0.0|services|stop"]);
    assert_eq!(fixture.pin(STABLE, CLI), ["2.0.0".into()].into());
    assert_eq!(fixture.pin(NIGHTLY, CLI), ["1.0.0".into()].into());
    // Retry an unchanged external profile and then select the managed version.
    let mut retry = target;
    retry.ownership = None;
    apply_scoped(
        &fixture.catalog,
        &retry,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    apply_scoped(
        &fixture.catalog,
        &plan("1.0.0", "1.0.0"),
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|1.0.0|services|start",
            "fixture.stable|1.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
    assert!(external.is_file());
}

#[test]
fn same_version_external_watched_binding_change_restarts_only_selected_profile() {
    let fixture = Fixture::new();
    let mut receipts = Components::read(&fixture.home.components_file()).unwrap();
    receipts.remove(ANALYZER, "1.0.0");
    receipts.write(&fixture.home.components_file()).unwrap();
    let mut old = ownership(STABLE, "1.0.0", "1.0.0");
    let path_a = fixture.home.root().join("analyzer-a");
    let path_b = fixture.home.root().join("analyzer-b");
    std::fs::write(&path_a, "old analyzer").unwrap();
    std::fs::write(&path_b, "new analyzer").unwrap();
    old.external = vec![crate::ownership::ExternalBinding {
        id: ANALYZER.into(),
        version: "1.0.0".into(),
        path: path_a,
    }];
    Ownership::commit(&fixture.home, &old).unwrap();
    let mut target = plan("1.0.0", "1.0.0");
    old.external[0].path = path_b;
    target.ownership = Some(old);
    apply_scoped(
        &fixture.catalog,
        &target,
        Mode::default(),
        true,
        &fixture.context(),
        STABLE,
    )
    .unwrap();
    assert_eq!(
        fixture.events(),
        [
            "fixture.stable|1.0.0|services|stop",
            "fixture.stable|1.0.0|services|start",
            "fixture.stable|1.0.0|services|status|--json|--require-ready|literal ; $value",
        ]
    );
}

#[test]
fn old_worker_is_retired_only_after_new_health_succeeds() {
    for fail_health in [false, true] {
        let fixture = Fixture::new();
        // Both profiles will retain their own exact tool versions.
        Ownership::commit(&fixture.home, &ownership(NIGHTLY, "1.0.0", "2.0.0")).unwrap();
        let old_worker = fixture
            .home
            .component_dir(ANALYZER, "1.0.0")
            .join("bin/analyzer");
        std::fs::write(
            fixture.home.root().join("must-see-old-worker"),
            old_worker.to_str().unwrap(),
        )
        .unwrap();
        if fail_health {
            fixture.marker("fail-health");
        }
        let mut update = plan("2.0.0", "2.0.0");
        update.changes.push(Change::Remove {
            id: ANALYZER.into(),
            version: "1.0.0".into(),
        });
        let result = apply_scoped(
            &fixture.catalog,
            &update,
            Mode::default(),
            true,
            &fixture.context(),
            STABLE,
        );
        assert_eq!(result.is_err(), fail_health, "{result:?}");
        assert_eq!(old_worker.is_file(), fail_health);
        assert_eq!(
            Components::read(&fixture.home.components_file())
                .unwrap()
                .installed
                .iter()
                .any(|receipt| receipt.id == ANALYZER && receipt.version == "1.0.0"),
            fail_health,
        );
        assert_eq!(fixture.pin(STABLE, ANALYZER), ["2.0.0".into()].into());
        assert_eq!(fixture.pin(NIGHTLY, ANALYZER), ["2.0.0".into()].into());
    }
}

#[test]
fn retirement_protects_recorded_offline_profile_and_external_receipt() {
    for external in [false, true] {
        let fixture = Fixture::new();
        Ownership::commit(&fixture.home, &ownership(NIGHTLY, "1.0.0", "2.0.0")).unwrap();
        let mut receipts = Components::read(&fixture.home.components_file()).unwrap();
        let old = if external {
            let path = fixture.home.root().join("global/bin/analyzer");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "outside isolated root").unwrap();
            receipts.put(Installed {
                id: ANALYZER.into(),
                version: "1.0.0".into(),
                path: path.clone(),
            });
            path
        } else {
            Ownership::commit(
                &fixture.home,
                &ownership("fixture.offline", "1.0.0", "1.0.0"),
            )
            .unwrap();
            fixture
                .home
                .component_dir(ANALYZER, "1.0.0")
                .join("bin/analyzer")
        };
        receipts.write(&fixture.home.components_file()).unwrap();
        // Exercise the post-commit recheck without bypassing lifecycle's
        // earlier rejection of removal under another active profile.
        Ownership::commit(&fixture.home, &ownership(STABLE, "2.0.0", "2.0.0")).unwrap();
        crate::plans::retirement::retire(
            &fixture.catalog,
            &[Change::Remove {
                id: ANALYZER.into(),
                version: "1.0.0".into(),
            }],
            &fixture.context(),
            0,
            1,
        )
        .unwrap();
        assert!(old.is_file());
        assert!(
            Components::read(&fixture.home.components_file())
                .unwrap()
                .installed
                .iter()
                .any(|receipt| receipt.id == ANALYZER && receipt.version == "1.0.0")
        );
    }
}
