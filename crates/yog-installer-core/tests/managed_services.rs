//! Native acceptance of the Installer's lifecycle with the exact Loader
//! binaries. The catalog declaration is a test fixture, not a live release.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use yog_home::{
    Home,
    components::{Components, Installed},
};
use yog_installer_core::{
    catalog::Catalog,
    engine::{Mode, Plan, apply_scoped},
    install::Context,
    ownership::{Ownership, OwnershipChange},
    platform,
    progress::{Cancel, Event},
    selection::{Change, Selection},
};

const STABLE: &str = "fixture.stable";
const NIGHTLY: &str = "fixture.nightly";
const CLI: &str = "yog.cli";
const ANALYZER: &str = "yog.script.analyzer";
const CLI_VERSION: &str = "0.63.0";
const GENERATOR: &str = "yog.script.generator";
const COMPILER: &str = "yog.script.compiler";
const WORKER_VERSION: &str = "0.1.0";
const ANALYZER_VERSION: &str = "0.1.3";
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
id = "yog.cli"
name = "Yog CLI"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "yog-cli", executable = { name = "yog", version_prefix = "yog " } }
lifecycle = { versions = ">=0.63.0, <0.64.0", executable = "yog", stop = ["services", "stop-all"], start = ["services", "start"], health = ["services", "status", "--json", "--require-ready"], watches = ["yog.script.generator", "yog.script.compiler", "yog.script.analyzer"], start_requires = ["yog.script.generator", "yog.script.compiler", "yog.script.analyzer"] }

[[component]]
id = "yog.script.analyzer"
name = "Analyzer"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "yog-script-analyzer", executable = { name = "yog-script-analyzer", version_prefix = "yog-script-analyzer " } }

[[component]]
id = "yog.script.generator"
name = "Generator"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "yog-script-generator", executable = { name = "yog-script-generator", version_prefix = "yog-script-generator " } }

[[component]]
id = "yog.script.compiler"
name = "Compiler"
description = ""
group = "tooling"
parallel_versions = true
source = { kind = "crate", name = "yog-script-compiler", executable = { name = "yog-script-compiler", version_prefix = "yog-script-compiler " } }
"#;

struct Fixture {
    _directory: tempfile::TempDir,
    home: Home,
    catalog: Catalog,
    cli: PathBuf,
    analyzer: PathBuf,
}

impl Fixture {
    fn new(binaries: &Path) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let home = Home::at(directory.path().join("home"));
        let mut receipts = Components::default();
        for product in [STABLE, NIGHTLY] {
            let path = home
                .product_dir(product, "1.0.0")
                .join(platform::exe("editor"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "editor fixture").unwrap();
            receipts.put(Installed {
                id: product.into(),
                version: "1.0.0".into(),
                path,
            });
        }
        let cli = install(&home, binaries, CLI, CLI_VERSION, "yog");
        let generator = install(
            &home,
            binaries,
            GENERATOR,
            WORKER_VERSION,
            "yog-script-generator",
        );
        let compiler = install(
            &home,
            binaries,
            COMPILER,
            WORKER_VERSION,
            "yog-script-compiler",
        );
        let analyzer = install(
            &home,
            binaries,
            ANALYZER,
            ANALYZER_VERSION,
            "yog-script-analyzer",
        );
        for (id, version, path) in [
            (CLI, CLI_VERSION, &cli),
            (GENERATOR, WORKER_VERSION, &generator),
            (COMPILER, WORKER_VERSION, &compiler),
            (ANALYZER, ANALYZER_VERSION, &analyzer),
        ] {
            receipts.put(Installed {
                id: id.into(),
                version: version.into(),
                path: path.clone(),
            });
        }
        receipts.write(&home.components_file()).unwrap();
        Self {
            _directory: directory,
            home,
            catalog: Catalog::parse(CATALOG).unwrap(),
            cli,
            analyzer,
        }
    }

    fn execute(&self, product: &str, args: &[&str]) -> std::process::Output {
        Command::new(&self.cli)
            .args(args)
            .env("YOG_HOME", self.home.root())
            .env("YOG_PRODUCT_ID", product)
            .output()
            .unwrap()
    }

    fn status(&self, product: &str, args: &[&str]) -> serde_json::Value {
        let output = self.execute(product, args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn ready(&self, product: &str) -> BTreeMap<String, u64> {
        let status = self.status(
            product,
            &["services", "status", "--json", "--require-ready"],
        );
        assert_eq!(status["build"], CLI_VERSION);
        let workers = status["services"].as_array().unwrap();
        assert_eq!(workers.len(), 3);
        workers
            .iter()
            .map(|worker| {
                assert_eq!(worker["event"], "ready");
                (
                    worker["service"].as_str().unwrap().into(),
                    worker["pid"].as_u64().unwrap(),
                )
            })
            .collect()
    }

    fn stopped(&self, product: &str) {
        let status = self.status(product, &["services", "status", "--json"]);
        assert!(
            status["services"].as_array().unwrap().is_empty(),
            "{status}"
        );
    }

    fn apply(&self, product: &str, plan: &Plan) -> Result<(), String> {
        let cancel = Cancel::default();
        let ctx = Context {
            home: &self.home,
            cancel: &cancel,
            sink: &|_: Event| {},
            cargo_bin: self.home.root().join("unused-cargo"),
        };
        apply_scoped(&self.catalog, plan, Mode::default(), true, &ctx, product)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for product in [STABLE, NIGHTLY] {
            let _ = self.execute(product, &["services", "stop"]);
        }
    }
}

fn install(home: &Home, binaries: &Path, id: &str, version: &str, name: &str) -> PathBuf {
    let path = home
        .component_dir(id, version)
        .join("bin")
        .join(platform::exe(name));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::copy(binaries.join(platform::exe(name)), &path).unwrap();
    path
}

fn plan(product: &str, tools: &[(&str, &str)]) -> Plan {
    let versions: BTreeMap<String, String> = tools
        .iter()
        .map(|(id, version)| ((*id).into(), (*version).into()))
        .collect();
    let mut profile = versions.clone();
    profile.insert(product.into(), "1.0.0".into());
    Plan {
        changes: Vec::new(),
        releases: BTreeMap::new(),
        rust_toolchains: BTreeMap::new(),
        compiler_conflicts: Vec::new(),
        archive_issues: Vec::new(),
        profile_versions: Some(profile),
        profile_instances: None,
        supported_components: None,
        compatibility_releases: BTreeMap::new(),
        ownership: Some(OwnershipChange {
            product: product.into(),
            external: Vec::new(),
            selection: Some(Selection {
                checked: versions.keys().cloned().collect(),
                versions: versions
                    .into_iter()
                    .map(|(id, version)| (id, [version].into()))
                    .collect(),
                ..Default::default()
            }),
        }),
    }
}

#[test]
#[ignore = "requires exact native Yog CLI, generator, compiler and analyzer binaries"]
fn managed_profiles_stop_start_and_preserve_shared_workers() {
    let binaries =
        PathBuf::from(std::env::var_os("YOG_NATIVE_WORKER_BIN").expect("native binary directory"));
    let fixture = Fixture::new(&binaries);
    let all = [
        (CLI, CLI_VERSION),
        (GENERATOR, WORKER_VERSION),
        (COMPILER, WORKER_VERSION),
        (ANALYZER, ANALYZER_VERSION),
    ];
    let without_analyzer = [
        (CLI, CLI_VERSION),
        (GENERATOR, WORKER_VERSION),
        (COMPILER, WORKER_VERSION),
    ];
    for product in [STABLE, NIGHTLY] {
        fixture.apply(product, &plan(product, &all)).unwrap();
    }
    let stable = fixture.ready(STABLE);
    let nightly = fixture.ready(NIGHTLY);
    assert!(
        stable
            .values()
            .all(|pid| !nightly.values().any(|other| other == pid))
    );

    // Shared managed files cannot be removed while Nightly retains ownership.
    let mut invalid = plan(STABLE, &without_analyzer);
    invalid.changes.push(Change::Remove {
        id: ANALYZER.into(),
        version: ANALYZER_VERSION.into(),
    });
    assert!(fixture.apply(STABLE, &invalid).is_err());
    assert_eq!(fixture.ready(STABLE), stable);
    assert_eq!(fixture.ready(NIGHTLY), nightly);

    // Deselect only the optional Analyzer: stop Stable and preserve Nightly.
    fixture
        .apply(STABLE, &plan(STABLE, &without_analyzer))
        .unwrap();
    fixture.stopped(STABLE);
    assert_eq!(fixture.ready(NIGHTLY), nightly);
    assert!(fixture.analyzer.is_file());
    assert!(
        !Ownership::read(&fixture.home)
            .unwrap()
            .selection(&fixture.catalog, STABLE, &[])
            .versions
            .contains_key(ANALYZER)
    );
    fixture.apply(STABLE, &plan(STABLE, &all)).unwrap();
    let restarted = fixture.ready(STABLE);
    assert_ne!(restarted, stable);
    assert_eq!(fixture.ready(NIGHTLY), nightly);

    // Removing the product selection stops exactly its service profile.
    let mut detach = plan(STABLE, &[]);
    detach.profile_versions = None;
    detach.ownership.as_mut().unwrap().selection = None;
    fixture.apply(STABLE, &detach).unwrap();
    fixture.stopped(STABLE);
    assert_eq!(fixture.ready(NIGHTLY), nightly);
    assert!(fixture.cli.is_file() && fixture.analyzer.is_file());
    println!(
        "Actual managed receipts: Stable restart/stop and shared Nightly worker PIDs preserved"
    );
}
