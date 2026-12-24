//! What's installed: what the Installer put there (`components.ydata`), and
//! what was there before it — rustup's toolchains, `cargo install`ed tools,
//! the system's JDKs, a zig on `PATH`. Only reads.

use crate::sources::catalog::{Catalog, Source};
use serde::Serialize;
use std::path::{Path, PathBuf};
use yog_home::components::Components;

/// An installed component.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    pub version: String,
    pub path: Option<PathBuf>,
    /// Installed by the Installer (it may update and remove it), not found on the system.
    pub managed: bool,
}

/// The machine, as detection asks it (a fake one in tests).
pub trait System {
    /// `program args`' standard output when it runs and succeeds.
    fn run(&self, program: &Path, args: &[&str]) -> Option<String>;
    fn read(&self, path: &Path) -> Option<String>;
    fn list_dir(&self, path: &Path) -> Vec<PathBuf>;
    fn env(&self, key: &str) -> Option<String>;
    fn home(&self) -> Option<PathBuf>;
}

/// The real machine.
pub struct RealSystem;

impl System for RealSystem {
    fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
        let out = substrate_process::command(program)
            .args(args)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn list_dir(&self, path: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect()
    }

    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.is_empty())
    }

    fn home(&self) -> Option<PathBuf> {
        dirs::home_dir()
    }
}

/// Where JDKs are kept by the OS's and the usual installers.
const JDK_FOLDERS: &[&str] = &[
    "/usr/lib/jvm",
    "/Library/Java/JavaVirtualMachines",
    "C:\\Program Files\\Eclipse Adoptium",
    "C:\\Program Files\\Java",
];
/// A JDK's `release` file line that says its version.
const JAVA_VERSION: &str = "JAVA_VERSION=";

/// Every catalog component installed, by the Installer or before it.
pub fn installed(catalog: &Catalog, managed: &Components, system: &dyn System) -> Vec<Found> {
    let mut out: Vec<Found> = managed
        .installed
        .iter()
        .map(|c| Found {
            id: c.id.clone(),
            version: c.version.clone(),
            path: Some(c.path.clone()),
            managed: true,
        })
        .collect();
    for product in &catalog.products {
        if !out.iter().any(|f| f.id == product.id)
            && let Some(found) = super::apt::installed(product, system)
        {
            out.push(found);
        }
    }
    for c in &catalog.components {
        if matches!(
            c.source,
            Source::Rustup { .. } | Source::RustTargets { .. } | Source::RustComponent { .. }
        ) {
            if c.parallel_versions {
                let versions: std::collections::BTreeSet<_> = catalog
                    .rust_versions_for(&c.id)
                    .into_iter()
                    .chain(
                        out.iter()
                            .filter(|f| f.id == c.id)
                            .map(|f| f.version.clone()),
                    )
                    .collect();
                let previous: Vec<_> = out.iter().filter(|f| f.id == c.id).cloned().collect();
                out.retain(|f| f.id != c.id);
                for version in versions {
                    if semver::Version::parse(&version).is_err() || version.contains(['-', '+']) {
                        continue;
                    }
                    let source = rust_source_at(&c.source, &version);
                    if let Some((version, path)) = on_system(&source, system, Some(&version)) {
                        let managed = previous.iter().any(|f| f.version == version && f.managed);
                        out.push(Found {
                            id: c.id.clone(),
                            version,
                            path,
                            managed,
                        });
                    }
                }
                continue;
            }
            // A receipt isn't proof the compiler or its targets still exist.
            // If the new toolchain was installed outside the Installer, prefer
            // that real version over an outdated receipt without taking ownership.
            if let Some((version, path)) =
                on_system(&c.source, system, catalog.rust_toolchain_for(&c.id))
            {
                let managed = out
                    .iter()
                    .any(|f| f.id == c.id && f.version == version && f.managed);
                out.retain(|f| f.id != c.id);
                out.push(Found {
                    id: c.id.clone(),
                    version,
                    path,
                    managed,
                });
            } else {
                // Older managed installations remain visible for an update;
                // stale receipts for physically removed toolchains do not.
                out.retain(|f| {
                    f.id != c.id
                        || on_system(
                            &rust_source_at(&c.source, &f.version),
                            system,
                            catalog.rust_toolchain_for(&c.id),
                        )
                        .is_some()
                });
            }
            continue;
        }
        if let Source::Crate {
            executable: Some(executable),
            ..
        } = &c.source
        {
            // Cargo's install receipt is not evidence that the declared binary
            // still exists or works. Reconcile against the actual executable,
            // keeping ownership only when the detected path/version match.
            let previous: Vec<_> = out.iter().filter(|f| f.id == c.id).cloned().collect();
            out.retain(|f| f.id != c.id);
            if c.parallel_versions {
                out.extend(parallel_executables(&c.id, executable, system, &previous));
                continue;
            }
            let candidate = executable_installed(executable, system, &previous);
            if let Some((version, path)) = candidate {
                let managed = previous.iter().any(|f| {
                    f.version == version
                        && f.managed
                        && f.path
                            .as_ref()
                            .is_some_and(|p| p.parent() == path.parent() || p == &path)
                });
                out.push(Found {
                    id: c.id.clone(),
                    version,
                    path: Some(path),
                    managed,
                });
            }
            continue;
        }
        if let Source::Adoptium { major } = &c.source
            && c.parallel_versions
        {
            // Keep each independently installed JDK whose release file
            // still identifies the requested major; discover external ones too.
            out.retain(|f| {
                f.id != c.id
                    || f.path
                        .as_ref()
                        .is_some_and(|path| jdk_receipt_matches(path, *major, &f.version, system))
            });
            for (version, path) in system_jdks(*major, system) {
                if !out.iter().any(|f| {
                    f.id == c.id && (f.version == version || f.path.as_ref() == Some(&path))
                }) {
                    out.push(Found {
                        id: c.id.clone(),
                        version,
                        path: Some(path),
                        managed: false,
                    });
                }
            }
            continue;
        }
        if matches!(c.source, Source::Zig) {
            // A stale archive receipt must not hide a missing or different Zig.
            out.retain(|f| {
                f.id != c.id
                    || f.path
                        .as_deref()
                        .and_then(|path| zig_version(system, path))
                        .is_some_and(|version| version == f.version)
            });
        }
        if out.iter().any(|f| f.id == c.id) {
            continue;
        }
        if let Some((version, path)) =
            on_system(&c.source, system, catalog.rust_toolchain_for(&c.id))
        {
            out.push(Found {
                id: c.id.clone(),
                version,
                path,
                managed: false,
            });
        }
    }
    out
}

fn rust_source_at(source: &Source, version: &str) -> Source {
    match source {
        Source::Rustup { .. } => Source::Rustup {
            toolchain: version.to_owned(),
        },
        Source::RustComponent {
            component, probe, ..
        } => Source::RustComponent {
            toolchain: version.to_owned(),
            component: component.clone(),
            probe: probe.clone(),
        },
        Source::RustTargets { targets, .. } => Source::RustTargets {
            toolchain: version.to_owned(),
            targets: targets.clone(),
        },
        other => other.clone(),
    }
}

/// A component of `source` the system has, and where.
fn on_system(
    source: &Source,
    system: &dyn System,
    rust_toolchain: Option<&str>,
) -> Option<(String, Option<PathBuf>)> {
    let bin = cargo_bin(system);
    match source {
        Source::Rustup { toolchain } => {
            // `rustup run` without --install is read-only and checks the
            // exact channel that cargo +toolchain will use, not the default.
            let version = system.run(
                &bin.join(crate::machine::platform::exe("rustup")),
                &["run", toolchain, "rustc", "--version"],
            )?;
            let actual = version.strip_prefix("rustc ")?.split_whitespace().next()?;
            // The CLI needs the verified Rustup proxy directory for the
            // profile's exact compiler, even when it was installed externally.
            (semver::Version::parse(toolchain).is_err() || actual == toolchain)
                .then(|| (toolchain.clone(), bin.is_absolute().then_some(bin)))
        }
        Source::RustComponent {
            toolchain,
            component,
            probe,
        } => {
            let list = system.run(
                &bin.join(crate::machine::platform::exe("rustup")),
                &["component", "list", "--installed", "--toolchain", toolchain],
            )?;
            let recorded = list.lines().any(|line| {
                let name = line.trim();
                name == component
                    || name
                        .strip_prefix(component)
                        .is_some_and(|suffix| suffix.starts_with('-'))
            });
            (recorded
                && probe
                    .as_ref()
                    .is_none_or(|probe| rust_component_works(system, &bin, toolchain, probe)))
            .then(|| (toolchain.clone(), None))
        }
        Source::RustTargets { toolchain, targets } => {
            let list = system.run(
                &bin.join(crate::machine::platform::exe("rustup")),
                &["target", "list", "--installed", "--toolchain", toolchain],
            )?;
            targets
                .iter()
                .all(|t| list.lines().any(|l| l.trim() == t))
                .then(|| (toolchain.clone(), None))
        }
        Source::Crate { name, .. } => {
            let channel = rust_toolchain.map(|toolchain| format!("+{toolchain}"));
            let args = channel
                .as_deref()
                .into_iter()
                .chain(["install", "--list"])
                .collect::<Vec<_>>();
            let list = system.run(&bin.join(crate::machine::platform::exe("cargo")), &args)?;
            crate_version(&list, name).map(|v| {
                (
                    v,
                    Some(cargo_install_bin(system).join(crate::machine::platform::exe(name))),
                )
            })
        }
        Source::Adoptium { major } => system_jdk(*major, system).map(|(v, p)| (v, Some(p))),
        Source::Zig => {
            let path = system.env("PATH")?;
            std::env::split_paths(&path)
                .filter(|directory| directory.is_absolute())
                .find_map(|directory| {
                    // Zig receipts consistently identify the directory that
                    // contains the verified executable (archive or external).
                    zig_version(system, &directory).map(|version| (version, Some(directory)))
                })
        }
        Source::Github { .. } | Source::Git { .. } => None,
    }
}

fn zig_version(system: &dyn System, directory: &Path) -> Option<String> {
    let output = system.run(
        &directory.join(crate::machine::platform::exe("zig")),
        &["version"],
    )?;
    let version = output.trim();
    (!version.is_empty()).then(|| version.to_owned())
}

/// A rustup registration can outlive a removed executable or source tree.
fn rust_component_works(
    system: &dyn System,
    bin: &Path,
    toolchain: &str,
    probe: &crate::sources::catalog::RustComponentProbe,
) -> bool {
    use crate::sources::catalog::RustComponentProbe;
    let rustup = bin.join(crate::machine::platform::exe("rustup"));
    match probe {
        RustComponentProbe::Version { binary, prefix } => system
            .run(&rustup, &["run", toolchain, binary, "--version"])
            .is_some_and(|output| output.starts_with(prefix)),
        RustComponentProbe::SysrootFile { path } => system
            .run(&rustup, &["run", toolchain, "rustc", "--print", "sysroot"])
            .filter(|root| !root.trim().is_empty())
            .is_some_and(|root| system.read(&Path::new(root.trim()).join(path)).is_some()),
    }
}

/// Explicit Cargo install root (if present), otherwise Cargo home.
pub(crate) fn cargo_install_bin(system: &dyn System) -> PathBuf {
    system
        .env("CARGO_INSTALL_ROOT")
        .map(PathBuf::from)
        .map(|p| p.join("bin"))
        .unwrap_or_else(|| cargo_bin(system))
}

/// A managed executable must report its exact receipt version at its own
/// path. Do not let a global Cargo binary shadow another installed instance.
fn parallel_executables(
    id: &str,
    executable: &crate::sources::catalog::CrateExecutable,
    system: &dyn System,
    previous: &[Found],
) -> Vec<Found> {
    let exe = crate::machine::platform::exe(&executable.name);
    let mut found = Vec::new();
    for receipt in previous {
        let Some(path) = receipt.path.as_ref() else {
            continue;
        };
        let path = if path.file_name().is_some_and(|n| n == exe.as_str()) {
            path.clone()
        } else if path.file_name().is_some_and(|n| n == "bin") {
            path.join(&exe)
        } else if let Some(parent) = path.parent() {
            parent.join(&exe)
        } else {
            continue;
        };
        let detected = system
            .run(&path, &["--version"])
            .and_then(|line| executable.version(&line));
        if detected.as_deref() == Some(receipt.version.as_str()) {
            found.push(Found {
                id: id.into(),
                version: receipt.version.clone(),
                path: Some(path),
                managed: true,
            });
        }
    }
    if let Some((version, path)) = executable_installed(executable, system, &[])
        && !found.iter().any(|f| f.version == version)
    {
        found.push(Found {
            id: id.into(),
            version,
            path: Some(path),
            managed: false,
        });
    }
    found
}

/// Discover a declared executable independently of Cargo's package database.
fn executable_installed(
    executable: &crate::sources::catalog::CrateExecutable,
    system: &dyn System,
    previous: &[Found],
) -> Option<(String, PathBuf)> {
    let exe = crate::machine::platform::exe(&executable.name);
    let mut candidates = vec![cargo_install_bin(system).join(&exe)];
    candidates.extend(previous.iter().filter_map(|f| {
        let path = f.path.as_ref()?;
        Some(path.parent()?.join(&exe))
    }));
    candidates.push(cargo_bin(system).join(&exe));
    if let Some(path) = system.env("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|p| p.join(&exe)));
    }
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|p| seen.insert(p.clone()));
    candidates.into_iter().find_map(|path| {
        let output = system.run(&path, &["--version"])?;
        Some((executable.version(&output)?, path))
    })
}

/// cargo's and rustup's folder: `$CARGO_HOME/bin`, else `~/.cargo/bin`.
pub fn cargo_bin(system: &dyn System) -> PathBuf {
    let home = system
        .env("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| system.home().map(|h| h.join(".cargo")));
    home.unwrap_or_default().join("bin")
}

/// `name`'s version in `cargo install --list` (`yog-cli v0.47.1:`).
fn crate_version(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|l| {
        l.strip_prefix(&format!("{name} v"))?
            .split([':', ' '])
            .next()
            .map(str::to_string)
    })
}

/// The newest JDK of `major` the system has: `JAVA_HOME`, then the usual folders.
fn system_jdk(major: u32, system: &dyn System) -> Option<(String, PathBuf)> {
    system_jdks(major, system)
        .into_iter()
        .max_by(|a, b| crate::plans::compat::compare(&a.0, &b.0))
}

fn system_jdks(major: u32, system: &dyn System) -> Vec<(String, PathBuf)> {
    let homes = system.env("JAVA_HOME").map(PathBuf::from).into_iter();
    let homes = homes.chain(
        JDK_FOLDERS
            .iter()
            .flat_map(|f| system.list_dir(Path::new(f))),
    );
    homes
        .flat_map(|h| [h.join("Contents/Home"), h])
        .filter_map(|h| Some((jdk_at(&h, major, system)?, h)))
        .collect()
}

fn jdk_at(path: &Path, major: u32, system: &dyn System) -> Option<String> {
    let version = jdk_version(&system.read(&path.join("release"))?)?;
    (version.split('.').next().and_then(|m| m.parse().ok()) == Some(major)).then_some(version)
}

/// Compare the complete build number, including Adoptium's encoded fourth
/// OpenJDK version component, to the version recorded by the release API.
pub(crate) fn jdk_receipt_matches(
    path: &Path,
    major: u32,
    version: &str,
    system: &dyn System,
) -> bool {
    let identity = || {
        let expected = semver::Version::parse(version).ok()?;
        let release = system.read(&path.join("release"))?;
        let actual = jdk_version(&release)?;
        let mut parts = actual.split('.').map(str::parse::<u64>);
        let base = (
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        );
        if base != (expected.major, expected.minor, expected.patch)
            || expected.major != u64::from(major)
        {
            return None;
        }
        let fourth = parts.next().transpose().ok()?.unwrap_or(0);
        let runtime = release
            .lines()
            .find_map(|line| line.strip_prefix("JAVA_RUNTIME_VERSION="))?;
        let build = runtime
            .trim_matches('"')
            .split_once('+')?
            .1
            .split('-')
            .next()?
            .parse::<u64>()
            .ok()?;
        let encoded = fourth.checked_mul(100_000_000)?.checked_add(build)?;
        let expected_build = expected
            .build
            .as_str()
            .split('.')
            .next()?
            .parse::<u64>()
            .ok()?;
        (encoded == expected_build).then_some(())
    };
    identity().is_some()
}

/// The version in a JDK's `release` file (`JAVA_VERSION="21.0.5"`).
fn jdk_version(release: &str) -> Option<String> {
    let line = release.lines().find_map(|l| l.strip_prefix(JAVA_VERSION))?;
    Some(line.trim().trim_matches('"').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        runs: HashMap<String, String>,
        files: HashMap<PathBuf, String>,
        dirs: HashMap<PathBuf, Vec<PathBuf>>,
        env: HashMap<String, String>,
    }

    impl System for Fake {
        fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
            let name = program.file_name()?.to_string_lossy();
            self.runs
                .get(&format!("{} {}", program.display(), args.join(" ")))
                .or_else(|| self.runs.get(&format!("{name} {}", args.join(" "))))
                .cloned()
        }
        fn read(&self, path: &Path) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn list_dir(&self, path: &Path) -> Vec<PathBuf> {
            self.dirs.get(path).cloned().unwrap_or_default()
        }
        fn env(&self, key: &str) -> Option<String> {
            self.env.get(key).cloned()
        }
        fn home(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/home/u"))
        }
    }

    #[test]
    fn externally_installed_rust_and_zig_bind_the_verified_paths() {
        use crate::plans::{ownership::Ownership, selection::Selection};
        let base = std::env::temp_dir().join("yog-detector-fixture");
        let cargo = base.join("cargo");
        let rust_bin = cargo.join("bin");
        let zig_bin = base.join("zig-selected");
        let zig = zig_bin.join(crate::machine::platform::exe("zig"));
        let mut sys = Fake::default();
        sys.env
            .insert("CARGO_HOME".into(), cargo.to_string_lossy().into());
        sys.env.insert(
            "PATH".into(),
            std::env::join_paths([base.join("missing"), zig_bin.clone(), base.join("later")])
                .unwrap()
                .to_string_lossy()
                .into(),
        );
        let rustup = rust_bin.join(crate::machine::platform::exe("rustup"));
        sys.runs.insert(
            format!("{} run 1.100.0 rustc --version", rustup.display()),
            "rustc 1.100.0".into(),
        );
        sys.runs
            .insert(format!("{} version", zig.display()), "0.15.2\n".into());

        let found = installed(&Catalog::test_catalog(), &Components::default(), &sys);
        let mut selection = Selection::default();
        for (id, version, path) in [
            ("rust.toolchain", "1.100.0", rust_bin),
            ("zig", "0.15.2", zig_bin),
        ] {
            let tool = found.iter().find(|f| f.id == id).unwrap();
            assert!(!tool.managed);
            assert_eq!(tool.version, version);
            assert_eq!(tool.path.as_ref(), Some(&path));
            selection
                .versions
                .insert(id.into(), [version.into()].into());
        }
        let bindings = Ownership::external_bindings(&selection, &found);
        assert_eq!(bindings.len(), 2);
        for binding in bindings {
            assert!(binding.path.is_absolute());
            assert_eq!(
                found
                    .iter()
                    .find(|tool| tool.id == binding.id)
                    .unwrap()
                    .path
                    .as_ref(),
                Some(&binding.path)
            );
        }
    }

    #[test]
    fn stale_zig_receipt_does_not_hide_the_working_external_binary() {
        let base = std::env::temp_dir().join("yog-zig-detection");
        let archive = base.join("managed");
        let external = base.join("external");
        let name = crate::machine::platform::exe("zig");
        let mut receipts = Components::default();
        receipts.put(yog_home::components::Installed {
            id: "zig".into(),
            version: "0.15.2".into(),
            path: archive.clone(),
        });
        let mut sys = Fake::default();
        sys.env.insert(
            "PATH".into(),
            std::env::join_paths([&external])
                .unwrap()
                .to_string_lossy()
                .into(),
        );
        sys.runs.insert(
            format!("{} version", archive.join(&name).display()),
            "0.14.0".into(),
        );
        sys.runs.insert(
            format!("{} version", external.join(&name).display()),
            "0.15.2".into(),
        );
        let catalog = Catalog::test_catalog();
        let found = installed(&catalog, &receipts, &sys);
        let zig = found.iter().find(|f| f.id == "zig").unwrap();
        assert_eq!(zig.path.as_ref(), Some(&external));
        assert_eq!(zig.version, "0.15.2");
        assert!(!zig.managed);

        sys.runs.insert(
            format!("{} version", archive.join(&name).display()),
            "0.15.2".into(),
        );
        let found = installed(&catalog, &receipts, &sys);
        let zig = found.iter().find(|f| f.id == "zig").unwrap();
        assert_eq!(zig.path.as_ref(), Some(&archive));
        assert!(zig.managed);
    }

    #[test]
    fn parallel_rust_detection_preserves_distinct_compiler_and_extra_versions() {
        let mut catalog = Catalog::test_catalog();
        for component in &mut catalog.components {
            if matches!(
                component.source,
                Source::Rustup { .. } | Source::RustComponent { .. } | Source::RustTargets { .. }
            ) {
                component.parallel_versions = true;
            }
            if matches!(component.source, Source::Rustup { .. }) {
                component.supported_toolchains = vec!["1.99.0".into(), "1.98.0".into()];
            }
        }
        catalog.check().unwrap();
        let rustup = crate::machine::platform::exe("rustup");
        let mut sys = Fake::default();
        for version in ["1.99.0", "1.100.0"] {
            sys.runs.insert(
                format!("{rustup} run {version} rustc --version"),
                format!("rustc {version}"),
            );
        }
        sys.runs.insert(
            format!("{rustup} run 1.98.0 rustc --version"),
            "rustc 1.99.0".into(),
        );
        sys.runs.insert(
            format!("{rustup} component list --installed --toolchain 1.99.0"),
            "rust-src".into(),
        );
        sys.runs.insert(
            format!("{rustup} run 1.99.0 rustc --print sysroot"),
            "/rust/1.99.0".into(),
        );
        sys.files.insert(
            PathBuf::from("/rust/1.99.0/lib/rustlib/src/rust/library/core/src/lib.rs"),
            "core".into(),
        );
        let mut receipts = Components::default();
        receipts.put(yog_home::components::Installed {
            id: "rust.toolchain".into(),
            version: "1.99.0".into(),
            path: PathBuf::from("/managed"),
        });
        let found = installed(&catalog, &receipts, &sys);
        let compilers: std::collections::BTreeSet<_> = found
            .iter()
            .filter(|f| f.id == "rust.toolchain")
            .map(|f| (f.version.as_str(), f.managed))
            .collect();
        assert_eq!(compilers, [("1.99.0", true), ("1.100.0", false)].into());
        let sources: Vec<_> = found
            .iter()
            .filter(|f| f.id == "rust.src")
            .map(|f| f.version.as_str())
            .collect();
        assert_eq!(sources, ["1.99.0"]);
    }

    #[test]
    fn parallel_cargo_detection_verifies_each_receipt_without_global_shadowing() {
        let mut catalog = Catalog::test_catalog();
        let cli = catalog
            .components
            .iter_mut()
            .find(|c| c.id == "yog.cli")
            .unwrap();
        cli.parallel_versions = true;
        let exe = crate::machine::platform::exe("yog");
        let old = PathBuf::from("/managed/0.58.1/bin").join(&exe);
        let new = PathBuf::from("/managed/0.59.0/bin").join(&exe);
        let stale = PathBuf::from("/managed/0.60.0/bin").join(&exe);
        let mut sys = Fake::default();
        for (path, version) in [(&old, "0.58.1"), (&new, "0.59.0"), (&stale, "0.59.0")] {
            sys.runs.insert(
                format!("{} --version", path.display()),
                format!("yog {version}"),
            );
        }
        sys.runs
            .insert(format!("{exe} --version"), "yog 0.57.1".into());
        let mut receipts = Components::default();
        for (version, path) in [("0.58.1", old), ("0.59.0", new), ("0.60.0", stale)] {
            receipts.put(yog_home::components::Installed {
                id: "yog.cli".into(),
                version: version.into(),
                path,
            });
        }
        let found = installed(&catalog, &receipts, &sys);
        let mut versions: Vec<_> = found
            .iter()
            .filter(|f| f.id == "yog.cli")
            .map(|f| (f.version.as_str(), f.managed))
            .collect();
        versions.sort();
        assert_eq!(
            versions,
            [("0.57.1", false), ("0.58.1", true), ("0.59.0", true)]
        );
    }

    #[test]
    fn jdk_receipt_checks_the_encoded_patch_and_build() {
        let path = PathBuf::from("/managed/jdk");
        let mut system = Fake::default();
        system.files.insert(
            path.join("release"),
            "JAVA_VERSION=\"21.0.13.1\"\nJAVA_RUNTIME_VERSION=\"21.0.13.1+2-LTS\"".into(),
        );
        assert!(jdk_receipt_matches(
            &path,
            21,
            "21.0.13+100000002.0.LTS",
            &system
        ));
        assert!(!jdk_receipt_matches(
            &path,
            21,
            "21.0.13+100000003.0.LTS",
            &system
        ));
        assert!(!jdk_receipt_matches(&path, 21, "21.0.13+2.0.LTS", &system));
    }

    #[test]
    fn parallel_jdk_detection_preserves_managed_versions_and_external_jdks() {
        let mut catalog = Catalog::test_catalog();
        let java = catalog
            .components
            .iter_mut()
            .find(|c| matches!(c.source, Source::Adoptium { major: 21 }))
            .unwrap();
        java.parallel_versions = true;
        let id = java.id.clone();
        let mut system = Fake::default();
        let mut receipts = Components::default();
        for (version, file) in [
            ("21.0.1+1", Some("21.0.1")),
            ("21.0.2+2", Some("21.0.2")),
            ("21.0.3+3", None),
        ] {
            let path = PathBuf::from("/managed").join(version);
            if let Some(actual) = file {
                system.files.insert(
                    path.join("release"),
                    format!(
                        "JAVA_VERSION=\"{actual}\"\nJAVA_RUNTIME_VERSION=\"{actual}+{}-LTS\"",
                        version.split_once('+').unwrap().1
                    ),
                );
            }
            receipts.put(yog_home::components::Installed {
                id: id.clone(),
                version: version.into(),
                path,
            });
        }
        let external = PathBuf::from("/usr/lib/jvm/external");
        system
            .dirs
            .insert(PathBuf::from("/usr/lib/jvm"), vec![external.clone()]);
        system
            .files
            .insert(external.join("release"), "JAVA_VERSION=\"21.0.4\"".into());
        let found = installed(&catalog, &receipts, &system);
        let versions: std::collections::BTreeSet<_> = found
            .iter()
            .filter(|f| f.id == id)
            .map(|f| (f.version.as_str(), f.managed))
            .collect();
        assert_eq!(
            versions,
            [("21.0.1+1", true), ("21.0.2+2", true), ("21.0.4", false)].into()
        );
    }

    #[test]
    fn finds_what_was_there_before() {
        let mut sys = Fake::default();
        sys.runs.insert(
            format!(
                "{} run 1.100.0 rustc --version",
                crate::machine::platform::exe("rustup")
            ),
            "rustc 1.100.0 (build)\n".into(),
        );
        sys.runs.insert(
            format!(
                "{} +1.100.0 install --list",
                crate::machine::platform::exe("cargo")
            ),
            "cargo-zigbuild v0.20.1:\n    cargo-zigbuild\nyog-cli v0.47.1:\n    yog\n".into(),
        );
        sys.runs.insert(
            format!("{} --version", crate::machine::platform::exe("yog")),
            "yog 0.47.1\n".into(),
        );
        sys.dirs.insert(
            "/usr/lib/jvm".into(),
            vec!["/usr/lib/jvm/java-21".into(), "/usr/lib/jvm/java-17".into()],
        );
        sys.files.insert(
            "/usr/lib/jvm/java-21/release".into(),
            "JAVA_VERSION=\"21.0.5\"\n".into(),
        );
        sys.files.insert(
            "/usr/lib/jvm/java-17/release".into(),
            "JAVA_VERSION=\"17.0.13\"\n".into(),
        );
        let found = installed(&Catalog::test_catalog(), &Components::default(), &sys);
        let version = |id: &str| {
            found
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.version.as_str())
        };
        assert_eq!(version("rust.toolchain"), Some("1.100.0"));
        assert_eq!(version("yog.cli"), Some("0.47.1"));
        assert_eq!(version("cargo-zigbuild"), Some("0.20.1"));
        assert_eq!(version("yog.jdk.21"), Some("21.0.5"));
        assert_eq!(version("yog.jdk.25"), None);
        assert!(found.iter().all(|f| !f.managed));
    }
    #[test]
    fn minimal_toolchain_does_not_count_as_installed_intelligence() {
        let catalog = Catalog::test_catalog();
        let mut managed = Components::default();
        managed.put(yog_home::components::Installed {
            id: "rust.analyzer".into(),
            version: "1.100.0".into(),
            path: "/home/u/.cargo/bin".into(),
        });
        let mut sys = Fake::default();
        let rustup = crate::machine::platform::exe("rustup");
        sys.runs.insert(
            format!("{rustup} run 1.100.0 rustc --version"),
            "rustc 1.100.0 (build)".into(),
        );
        let list = format!("{rustup} component list --installed --toolchain 1.100.0");
        sys.runs.insert(
            list.clone(),
            "cargo-x86_64-unknown-linux-gnu\nrustc-x86_64-unknown-linux-gnu\n".into(),
        );
        let minimal = installed(&catalog, &managed, &sys);
        assert!(minimal.iter().any(|f| f.id == "rust.toolchain"));
        assert!(
            !minimal
                .iter()
                .any(|f| f.id == "rust.analyzer" || f.id == "rust.src")
        );
        sys.runs.insert(
            list,
            "rust-analyzer-x86_64-unknown-linux-gnu\nrust-src\n".into(),
        );
        // Metadata alone is not proof: both registered components are still missing.
        let stale = installed(&catalog, &managed, &sys);
        assert!(
            !stale
                .iter()
                .any(|f| f.id == "rust.analyzer" || f.id == "rust.src")
        );
        sys.runs.insert(
            format!("{rustup} run 1.100.0 rust-analyzer --version"),
            "rust-analyzer 1.100.0\n".into(),
        );
        sys.runs.insert(
            format!("{rustup} run 1.100.0 rustc --print sysroot"),
            "/toolchain\n".into(),
        );
        let analyzer_only = installed(&catalog, &managed, &sys);
        assert!(
            analyzer_only
                .iter()
                .any(|f| f.id == "rust.analyzer" && f.managed)
        );
        assert!(!analyzer_only.iter().any(|f| f.id == "rust.src"));
        sys.files.insert(
            PathBuf::from("/toolchain").join("lib/rustlib/src/rust/library/core/src/lib.rs"),
            "// core source".into(),
        );
        let ready = installed(&catalog, &managed, &sys);
        assert!(ready.iter().any(|f| f.id == "rust.analyzer" && f.managed));
        assert!(ready.iter().any(|f| f.id == "rust.src" && !f.managed));
    }

    #[test]
    fn toolchain_component_checks_use_declared_probe_not_component_name() {
        let catalog = Catalog::parse(&crate::sources::catalog::TEST_CATALOG
            .replace("component = \"rust-analyzer\", probe = { kind = \"version\", binary = \"rust-analyzer\", prefix = \"rust-analyzer \" }",
                "component = \"custom-tool\", probe = { kind = \"version\", binary = \"custom-bin\", prefix = \"custom version \" }"))
            .unwrap();
        let rustup = crate::machine::platform::exe("rustup");
        let mut system = Fake::default();
        system.runs.insert(
            format!("{rustup} component list --installed --toolchain 1.100.0"),
            "custom-tool\n".into(),
        );
        let managed = Components::default();
        assert!(
            !installed(&catalog, &managed, &system)
                .iter()
                .any(|f| f.id == "rust.analyzer")
        );
        system.runs.insert(
            format!("{rustup} run 1.100.0 custom-bin --version"),
            "custom version 1.2.3\n".into(),
        );
        assert!(
            installed(&catalog, &managed, &system)
                .iter()
                .any(|f| f.id == "rust.analyzer")
        );
    }

    #[test]
    fn arbitrary_declared_executable_is_detected_without_a_cargo_receipt() {
        let text = crate::sources::catalog::TEST_CATALOG
            .replace("name = \"yog-cli\", executable = { name = \"yog\", version_prefix = \"yog \" }", "name = \"some-package\", executable = { name = \"some-tool\", version_prefix = \"Some tool \" }");
        let catalog = Catalog::parse(&text).unwrap();
        let mut sys = Fake::default();
        sys.runs.insert(
            format!("{} --version", crate::machine::platform::exe("some-tool")),
            "Some tool 2.2.0\n".into(),
        );
        let found = installed(&catalog, &Components::default(), &sys);
        assert!(
            found
                .iter()
                .any(|f| f.id == "yog.cli" && f.version == "2.2.0" && !f.managed)
        );
    }

    #[test]
    fn cli_receipt_is_not_proof_of_a_working_installation() {
        let catalog = Catalog::test_catalog();
        let mut managed = Components::default();
        managed.put(yog_home::components::Installed {
            id: "yog.cli".into(),
            version: "0.58.0".into(),
            path: PathBuf::from("/home/u/.cargo/bin")
                .join(crate::machine::platform::exe("yog-cli")),
        });
        let mut sys = Fake::default();
        assert!(
            !installed(&catalog, &managed, &sys)
                .iter()
                .any(|f| f.id == "yog.cli")
        );
        sys.runs.insert(
            format!("{} --version", crate::machine::platform::exe("yog")),
            "yog 0.58.1\n".into(),
        );
        let current = installed(&catalog, &managed, &sys);
        let cli = current.iter().find(|f| f.id == "yog.cli").unwrap();
        assert_eq!(cli.version, "0.58.1");
        assert_eq!(
            cli.path,
            Some(PathBuf::from("/home/u/.cargo/bin").join(crate::machine::platform::exe("yog")))
        );
        assert!(!cli.managed);
        sys.runs.insert(
            format!("{} --version", crate::machine::platform::exe("yog")),
            "broken\n".into(),
        );
        assert!(
            !installed(&catalog, &managed, &sys)
                .iter()
                .any(|f| f.id == "yog.cli")
        );
    }

    #[test]
    fn old_receipt_does_not_hide_the_new_external_toolchain() {
        let catalog = Catalog::test_catalog();
        let mut managed = Components::default();
        managed.put(yog_home::components::Installed {
            id: "rust.toolchain".into(),
            version: "1.99".into(),
            path: "/home/u/.cargo/bin".into(),
        });
        let mut sys = Fake::default();
        let rustup = crate::machine::platform::exe("rustup");
        sys.runs.insert(
            format!("{rustup} run 1.99 rustc --version"),
            "rustc 1.99.1 (old)".into(),
        );
        let installed_old = installed(&catalog, &managed, &sys);
        assert!(
            installed_old
                .iter()
                .any(|f| f.id == "rust.toolchain" && f.version == "1.99" && f.managed)
        );
        sys.runs.insert(
            format!("{rustup} run 1.100.0 rustc --version"),
            "rustc 1.100.0 (new)".into(),
        );
        let now = installed(&catalog, &managed, &sys);
        let rust = now.iter().find(|f| f.id == "rust.toolchain").unwrap();
        assert_eq!(rust.version, "1.100.0");
        assert!(!rust.managed);
        assert_eq!(now.iter().filter(|f| f.id == "rust.toolchain").count(), 1);
        sys.runs.clear();
        assert!(
            !installed(&catalog, &managed, &sys)
                .iter()
                .any(|f| f.id == "rust.toolchain")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn apt_idle_is_visible_without_an_installer_receipt() {
        let catalog = Catalog::test_catalog();
        let mut sys = Fake::default();
        for status in ["config-files", "unpacked", "installed"] {
            sys.runs.insert(
                "dpkg-query --show -f=${db:Status-Status}\t${Version}\n yog-idle".into(),
                format!("{status}\t2.5.0\n"),
            );
            let installed = installed(&catalog, &Components::default(), &sys);
            let idle = installed.iter().find(|f| f.id == "yog.idle");
            let cards = crate::overview::products(
                &catalog,
                &installed,
                &Default::default(),
                &sys,
                &Default::default(),
            );
            let card = cards.iter().find(|p| p.id == "yog.idle").unwrap();
            assert_eq!(card.apt_managed, status == "installed");
            assert!(!card.update_available);
            if status == "installed" {
                assert!(idle.is_some_and(|f| {
                    !f.managed
                        && f.version == "2.5.0"
                        && f.path.as_deref() == Some(Path::new("/usr/bin/yog-idle"))
                }));
            } else {
                assert!(idle.is_none());
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn apt_discovery_reads_identity_from_an_unrelated_catalog_product() {
        let mut catalog = Catalog::test_catalog();
        let product = &mut catalog.products[0];
        product.id = "other.product".into();
        product.program = "custom-editor".into();
        if let Source::Github {
            system: Some(system),
            ..
        } = &mut product.source
        {
            system
                .assets
                .insert(yog_ids::platform::host_tag(), "_amd64.deb".into());
            system.debian.as_mut().unwrap().package = "custom-editor".into();
        }
        let mut sys = Fake::default();
        sys.runs.insert(
            "dpkg-query --show -f=${db:Status-Status}\t${Version}\n custom-editor".into(),
            "installed\t3.4.0\n".into(),
        );
        let installed = installed(&catalog, &Components::default(), &sys);
        assert!(installed.iter().any(|f| f.id == "other.product"
            && f.version == "3.4.0"
            && f.path.as_deref() == Some(Path::new("/usr/bin/custom-editor"))));
        assert!(!installed.iter().any(|f| f.id == "yog.idle"));
    }

    #[test]
    fn apt_candidate_uses_the_package_managers_ordering() {
        let catalog = Catalog::test_catalog();
        let product = catalog.product("yog.idle").unwrap();
        let mut sys = Fake::default();
        sys.runs.insert(
            "apt-cache --no-all-versions show yog-idle".into(),
            "Package: yog-idle\nVersion: 1:2.5.0-2\n".into(),
        );
        assert_eq!(
            super::super::apt::candidate(product, "1:2.5.0-1", &sys),
            None
        );
        sys.runs.insert(
            "dpkg --compare-versions 1:2.5.0-2 gt 1:2.5.0-1".into(),
            String::new(),
        );
        assert_eq!(
            super::super::apt::candidate(product, "1:2.5.0-1", &sys).as_deref(),
            Some("1:2.5.0-2")
        );
    }
    #[test]
    fn prefers_apt_and_only_falls_back_to_a_newer_verified_release() {
        use crate::machine::apt::{Upgrade, available};
        use crate::sources::releases::{Asset, Release};
        let catalog = Catalog::test_catalog();
        let mut product = catalog.product("yog.idle").unwrap().clone();
        if let Source::Github {
            system: Some(system),
            ..
        } = &mut product.source
        {
            system
                .assets
                .insert(yog_ids::platform::host_tag(), "_amd64.deb".into());
        }
        let product = &product;

        let mut sys = Fake::default();
        let release = Release {
            rust_version: None,
            version: "2.6.1".into(),
            assets: vec![Asset {
                name: "Yog.IDLE_2.6.1_amd64.deb".into(),
                url: "https://github.com/F000NKKK/Yog-IDLE/releases/download/v2.6.1/Yog.IDLE_2.6.1_amd64.deb".into(),
                size: 12,
                sha256: Some("a".repeat(64)),
            }],
            prerelease: false,
            notes_url: None,
            title: None,
            published: None,
        };
        sys.runs.insert(
            "dpkg --compare-versions 2.6.1 gt 2.5.0".into(),
            String::new(),
        );
        assert!(available(product, "2.6.1", Some(&release), &sys).is_none());
        assert!(
            matches!(available(product, "2.5.0", Some(&release), &sys), Some(Upgrade::Github(v)) if v == "2.6.1")
        );
        sys.runs.insert(
            "apt-cache --no-all-versions show yog-idle".into(),
            "Version: 2.5.1-1\n".into(),
        );
        sys.runs.insert(
            "dpkg --compare-versions 2.5.1-1 gt 2.5.0".into(),
            String::new(),
        );
        assert!(
            matches!(available(product, "2.5.0", Some(&release), &sys), Some(Upgrade::Apt(v)) if v == "2.5.1-1")
        );
        let expected = Upgrade::Apt("2.5.1-1".into());
        assert!(
            expected
                .verify(available(product, "2.5.0", Some(&release), &sys))
                .is_ok()
        );
        assert!(
            Upgrade::Github("2.6.1".into())
                .verify(available(product, "2.5.0", Some(&release), &sys))
                .is_err()
        );
        sys.runs.insert(
            "apt-cache --no-all-versions show yog-idle".into(),
            "Version: 2.5.2-1\n".into(),
        );
        sys.runs.insert(
            "dpkg --compare-versions 2.5.2-1 gt 2.5.0".into(),
            String::new(),
        );
        assert!(
            expected
                .verify(available(product, "2.5.0", Some(&release), &sys))
                .is_err()
        );
        assert!(
            Upgrade::Github("2.5.2-1".into())
                .verify(available(product, "2.5.0", Some(&release), &sys))
                .is_err()
        );
    }
}
