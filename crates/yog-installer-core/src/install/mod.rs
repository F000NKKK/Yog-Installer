//! Installing and removing one component (or product), by its source kind:
//! downloaded files are unpacked into Yog's home (`files`), tools go through
//! rustup and cargo (`tools`).

pub mod archive;
pub(crate) mod archive_health;
mod deb;
#[cfg(target_os = "macos")]
mod debuggable;
mod files;
pub mod launcher;
pub mod run;
mod tools;

use crate::plans::progress::{Cancel, Event, Sink};
use crate::sources::catalog::{Product, Source};
use crate::sources::releases::{Asset, Release, SOURCE_ARCHIVE};
use archive::Kind;
use std::path::{Path, PathBuf};

pub(crate) use files::make_executable;
use yog_home::Home;

/// Where zig goes, under the home's tools.
const ZIG: &str = "zig";
/// What an unpacking folder's name ends with until it's moved into place.
const STAGING_SUFFIX: &str = ".part";

/// What installing has to hand.
pub struct Context<'a> {
    pub home: &'a Home,
    pub cancel: &'a Cancel,
    pub sink: &'a dyn Sink,
    /// cargo's and rustup's folder.
    pub cargo_bin: PathBuf,
}

impl Context<'_> {
    /// A line a tool printed, for `id`.
    fn output(&self, id: &str) -> impl Fn(String) + '_ {
        let id = id.to_string();
        move |line| {
            self.sink.event(Event::Output {
                component: id.clone(),
                line,
            })
        }
    }
}

/// What a component is installed from: its catalog source, or the product it is.
pub enum Item<'a> {
    Component {
        id: &'a str,
        source: &'a Source,
        parallel_versions: bool,
        archive_required_files: &'a [String],
    },
    Product(&'a Product),
}

impl Item<'_> {
    pub fn parallel_versions(&self) -> bool {
        matches!(
            self,
            Item::Component {
                parallel_versions: true,
                ..
            }
        )
    }
    pub fn archive_required_files(&self) -> &[String] {
        match self {
            Item::Component {
                archive_required_files,
                ..
            } => archive_required_files,
            Item::Product(_) => &[],
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Item::Component { id, .. } => id,
            Item::Product(p) => &p.id,
        }
    }

    pub fn source(&self) -> &Source {
        match self {
            Item::Component { source, .. } => source,
            Item::Product(p) => &p.source,
        }
    }
}

/// The file `item` at `release` is installed from on this platform; none
/// for what's installed by a tool (rustup, cargo).
pub fn asset<'r>(item: &Item, release: &'r Release) -> Option<&'r Asset> {
    match item.source() {
        Source::Github { .. } => item
            .source()
            .asset_suffix()
            .and_then(|suffix| release.asset_ending(suffix)),
        Source::Git { .. } => release.asset(SOURCE_ARCHIVE),
        Source::Adoptium { .. } | Source::Zig => release.assets.first(),
        Source::Crate { .. }
        | Source::Rustup { .. }
        | Source::RustTargets { .. }
        | Source::RustComponent { .. } => None,
    }
}

/// An archive download's way in: unpacked into `staging` beside its place
/// (while it downloads, or from the file), then moved there ([`finish`]).
pub struct Unpacking {
    pub kind: Kind,
    pub staging: PathBuf,
    /// Without the one folder the archive's entries are in.
    pub strip: bool,
}

/// Where `item` at `release` goes in Yog's home, when its download is unpacked there.
fn place(item: &Item, version: &str, ctx: &Context) -> Option<PathBuf> {
    match (item, item.source()) {
        (Item::Product(p), _) => Some(ctx.home.product_dir(&p.id, version)),
        (
            Item::Component {
                id,
                parallel_versions: true,
                ..
            },
            Source::Adoptium { .. },
        ) => Some(ctx.home.component_dir(id, version)),
        (_, Source::Adoptium { major }) => Some(ctx.home.jdk_dir(*major, version)),
        (_, Source::Zig) => Some(ctx.home.tool_dir(ZIG, version)),
        (Item::Component { id, .. }, Source::Git { .. } | Source::Github { .. }) => {
            Some(ctx.home.component_dir(id, version))
        }
        _ => None,
    }
}

/// How `item` at `release` unpacks, when its download is an archive (a
/// source, a JDK, zig, a macOS application).
pub fn unpacking(item: &Item, release: &Release, ctx: &Context) -> Option<Unpacking> {
    let kind = Kind::of(&asset(item, release)?.name)?;
    let dest = place(item, &release.version, ctx)?;
    let mut staging = dest.clone().into_os_string();
    staging.push(STAGING_SUFFIX);
    // A product's package keeps its folder (the .app); sources and tools are in one to drop.
    Some(Unpacking {
        kind,
        staging: staging.into(),
        strip: !matches!(item, Item::Product(_)),
    })
}

fn verify_jdk(staging: &Path, major: u32, version: &str) -> Result<(), String> {
    use crate::machine::detect::{RealSystem, jdk_receipt_matches};
    let nested = staging.join("Contents/Home");
    let home = if nested.is_dir() { &nested } else { staging };
    let valid = jdk_receipt_matches(home, major, version, &RealSystem)
        && ["java", "javac"].into_iter().all(|program| {
            home.join("bin")
                .join(crate::machine::platform::exe(program))
                .is_file()
        });
    if !valid {
        return Err("The downloaded archive is not the selected JDK.".into());
    }
    Ok(())
}

/// Moves what was unpacked into its place; where `components.ydata` says it is
/// (a JDK's home, a macOS application linked into ~/Applications).
pub fn finish(
    item: &Item,
    release: &Release,
    unpacked: &Unpacking,
    ctx: &Context,
) -> Result<PathBuf, String> {
    let dest = place(item, &release.version, ctx)
        .ok_or_else(|| format!("{}: nowhere to unpack", item.id()))?;
    if let Source::Adoptium { major } = item.source()
        && item.parallel_versions()
    {
        verify_jdk(&unpacked.staging, *major, &release.version)?;
    }
    archive_health::verify(Some(&unpacked.staging), item.archive_required_files())
        .map_err(|error| format!("{}: {error}", item.id()))?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    files::replace_dir(&unpacked.staging, &dest)?;
    match item {
        Item::Product(p) => {
            let app = files::find_app(&dest)
                .ok_or_else(|| format!("{}: no .{} inside", p.id, launcher::APP_EXT))?;
            launcher::link_application(&app)?;
            Ok(app)
        }
        Item::Component { .. } => {
            let mac_jdk_home = dest.join("Contents").join("Home");
            if !item.archive_required_files().is_empty() || !mac_jdk_home.is_dir() {
                return Ok(dest);
            }
            #[cfg(target_os = "macos")]
            if matches!(item.source(), Source::Adoptium { .. }) {
                debuggable::allow_debugging(&mac_jdk_home, item.id(), ctx)?;
            }
            Ok(mac_jdk_home)
        }
    }
}

/// Installs `item` at `release` (`download`: its asset, already fetched);
/// where it went, for `components.ydata`.
pub fn install(
    item: &Item,
    release: &Release,
    download: Option<&Path>,
    rust_toolchain: Option<&str>,
    ctx: &Context,
) -> Result<PathBuf, String> {
    let need = || download.ok_or_else(|| format!("{}: nothing downloaded to install", item.id()));
    if let Some(unpack) = unpacking(item, release, ctx) {
        files::remove_dir(&unpack.staging)?;
        archive::unpack(
            need()?,
            unpack.kind,
            &unpack.staging,
            unpack.strip,
            ctx.cancel,
        )?;
        return finish(item, release, &unpack, ctx);
    }
    let version = &release.version;
    match (item, item.source()) {
        (Item::Product(p), _) => files::product(
            p,
            version,
            need()?,
            asset(item, release).map(|a| a.name.as_str()),
            ctx,
        ),
        (_, Source::Crate { .. }) => tools::cargo_install(item, version, rust_toolchain, ctx),
        (_, Source::Rustup { .. }) => tools::toolchain(item.id(), version, ctx),
        (_, Source::RustComponent { component, .. }) => {
            tools::component(item.id(), version, component, ctx)
        }
        (_, Source::RustTargets { targets, .. }) => {
            tools::targets(item.id(), version, targets, ctx)
        }
        _ => Err(format!(
            "{}: its download isn't an archive Yog Installer unpacks",
            item.id()
        )),
    }
}

/// Removes `item`'s `version` an update replaced (installed at `path`): its
/// files only — a product's desktop entry and links are the new version's now.
pub fn remove_replaced(
    item: &Item,
    version: &str,
    path: &Path,
    ctx: &Context,
) -> Result<(), String> {
    match item {
        Item::Product(p) => files::remove_dir(&ctx.home.product_dir(&p.id, version)),
        Item::Component { .. } => remove(item, version, path, None, ctx),
    }
}

/// Every version of product `item` but `keep` removed (none for a component).
pub fn remove_other_versions(item: &Item, keep: &str, ctx: &Context) -> Result<(), String> {
    match item {
        Item::Product(p) => files::remove_other_versions(&ctx.home.product_dir(&p.id, keep)),
        Item::Component { .. } => Ok(()),
    }
}

/// Removes `item` at `version`, installed at `path`.
pub fn remove(
    item: &Item,
    version: &str,
    path: &Path,
    rust_toolchain: Option<&str>,
    ctx: &Context,
) -> Result<(), String> {
    match (item, item.source()) {
        (Item::Product(p), _) => {
            files::remove_product(p, &ctx.home.product_dir(&p.id, version), path, ctx)
        }
        (_, Source::Crate { name, executable }) => {
            let root = ctx.home.component_dir(item.id(), version);
            if item.parallel_versions() {
                let expected = root.join("bin").join(crate::machine::platform::exe(
                    executable.as_ref().map_or(name, |e| &e.name),
                ));
                if path == expected {
                    return files::remove_dir(&root);
                }
                // A migrated global Cargo receipt may still be explicitly removed,
                // but an absent or stale receipt must never uninstall the wrong binary.
                use crate::machine::detect::System;
                let actual = crate::machine::detect::RealSystem.run(path, &["--version"]);
                if actual
                    .as_deref()
                    .and_then(|line| executable.as_ref()?.version(line))
                    .as_deref()
                    != Some(version)
                {
                    return Err("The installed Cargo version could not be verified.".into());
                }
            }
            tools::cargo_uninstall(item.id(), name, rust_toolchain, path, ctx)
        }
        (_, Source::Rustup { .. }) => tools::toolchain_uninstall(item.id(), version, ctx),
        (_, Source::RustComponent { component, .. }) => {
            tools::component_remove(item.id(), version, component, ctx)
        }
        (_, Source::RustTargets { targets, .. }) => {
            tools::targets_remove(item.id(), version, targets, ctx)
        }
        (_, Source::Adoptium { major }) => {
            let legacy = ctx.home.jdk_dir(*major, version);
            let isolated = ctx.home.component_dir(item.id(), version);
            let root = [isolated, legacy]
                .into_iter()
                .find(|root| path == root || path == root.join("Contents/Home"))
                .ok_or("The installed JDK location could not be verified.")?;
            files::remove_dir(&root)
        }
        _ => files::remove_dir(path),
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn installed_source_archives_have_isolated_component_and_version_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().to_path_buf());
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().to_path_buf(),
        };
        let source = Source::Git {
            repo: "owner/repo".into(),
        };
        let item = Item::Component {
            id: "development-kit",
            source: &source,
            parallel_versions: true,
            archive_required_files: &[],
        };
        let other = Item::Component {
            id: "another-kit",
            source: &source,
            parallel_versions: true,
            archive_required_files: &[],
        };
        let archive = dir.path().join(SOURCE_ARCHIVE);
        let file = std::fs::File::create(&archive).unwrap();
        let writer = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(writer);
        let bytes = b"source";
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "repo/source.rs", &bytes[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        let release = |version: &str| Release {
            rust_version: None,
            version: version.into(),
            assets: vec![Asset {
                name: SOURCE_ARCHIVE.into(),
                url: String::new(),
                size: 0,
                sha256: None,
            }],
            prerelease: false,
            notes_url: None,
            title: None,
            published: None,
        };
        let old = install(&item, &release("1.0.0"), Some(&archive), None, &ctx).unwrap();
        let new = install(&item, &release("2.0.0"), Some(&archive), None, &ctx).unwrap();
        let unrelated = install(&other, &release("2.0.0"), Some(&archive), None, &ctx).unwrap();
        assert_eq!(old, home.component_dir("development-kit", "1.0.0"));
        assert_eq!(new, home.component_dir("development-kit", "2.0.0"));
        assert_ne!(unrelated, new);
        let corrupt = dir.path().join("corrupt.tar.gz");
        std::fs::write(&corrupt, b"not an archive").unwrap();
        assert!(install(&item, &release("3.0.0"), Some(&corrupt), None, &ctx).is_err());
        assert_eq!(std::fs::read(old.join("source.rs")).unwrap(), bytes);
        assert_eq!(std::fs::read(new.join("source.rs")).unwrap(), bytes);
        remove(&item, "1.0.0", &old, None, &ctx).unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read(new.join("source.rs")).unwrap(), bytes);
        assert_eq!(std::fs::read(unrelated.join("source.rs")).unwrap(), bytes);
    }

    fn jdk_archive(path: &Path, version: &str, build: u32) {
        let file = std::fs::File::create(path).unwrap();
        let writer = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(writer);
        for (name, data) in [
            (
                "release".to_string(),
                format!(
                    "JAVA_VERSION=\"{version}\"\nJAVA_RUNTIME_VERSION=\"{version}+{build}-LTS\""
                ),
            ),
            (
                format!("bin/{}", crate::machine::platform::exe("java")),
                "fixture".into(),
            ),
            (
                format!("bin/{}", crate::machine::platform::exe("javac")),
                "fixture".into(),
            ),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, format!("jdk/{name}"), data.as_bytes())
                .unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rustup_receives_concrete_selected_release_not_catalog_default() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().join("home"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().to_path_buf(),
        };
        let rustup = dir.path().join("rustup");
        std::fs::write(
            &rustup,
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$(dirname \"$0\")/calls\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&rustup, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sources = [
            Source::Rustup {
                toolchain: "1.100.0".into(),
            },
            Source::RustTargets {
                toolchain: "1.100.0".into(),
                targets: vec!["aarch64-unknown-linux-gnu".into()],
            },
            Source::RustComponent {
                toolchain: "1.100.0".into(),
                component: "rust-src".into(),
                probe: None,
            },
        ];
        let release = Release::bare("1.99.0");
        for source in &sources {
            let item = Item::Component {
                id: "fixture",
                source,
                parallel_versions: true,
                archive_required_files: &[],
            };
            install(&item, &release, None, None, &ctx).unwrap();
        }
        let calls = std::fs::read_to_string(dir.path().join("calls")).unwrap();
        assert_eq!(
            calls.lines().collect::<Vec<_>>(),
            [
                "toolchain install 1.99.0 --profile minimal",
                "target add --toolchain 1.99.0 aarch64-unknown-linux-gnu",
                "component add --toolchain 1.99.0 rust-src",
            ]
        );
    }

    #[test]
    #[ignore = "requires an explicitly isolated rustup test home and network"]
    fn real_rustup_compilers_coexist_and_remove_independently() {
        let root = PathBuf::from(
            std::env::var_os("YOG_RUSTUP_TEST_ROOT").expect("isolated rustup test root"),
        );
        assert!(root.starts_with(std::env::temp_dir()));
        assert_eq!(
            std::env::var_os("RUSTUP_HOME"),
            Some(root.join("rustup").into_os_string())
        );
        assert_eq!(
            std::env::var_os("CARGO_HOME"),
            Some(root.join("cargo").into_os_string())
        );
        let home = Home::at(root.join("installer"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let bin = root.join("cargo/bin");
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: bin.clone(),
        };
        let source = Source::Rustup {
            toolchain: "1.100.0".into(),
        };
        let item = Item::Component {
            id: "compiler",
            source: &source,
            parallel_versions: true,
            archive_required_files: &[],
        };
        let rustup = bin.join(crate::machine::platform::exe("rustup"));
        let compiler = |version| {
            std::process::Command::new(&rustup)
                .args(["run", version, "rustc", "--version"])
                .output()
                .unwrap()
        };
        for version in ["1.99.0", "1.100.0"] {
            install(&item, &Release::bare(version), None, None, &ctx).unwrap();
            assert!(compiler(version).status.success());
        }
        let extra = Source::RustComponent {
            toolchain: "1.100.0".into(),
            component: "rust-src".into(),
            probe: None,
        };
        let extra_item = Item::Component {
            id: "sources",
            source: &extra,
            parallel_versions: true,
            archive_required_files: &[],
        };
        install(&extra_item, &Release::bare("1.99.0"), None, None, &ctx).unwrap();
        let list = std::process::Command::new(&rustup)
            .args(["component", "list", "--installed", "--toolchain", "1.99.0"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&list.stdout)
                .lines()
                .any(|line| line == "rust-src")
        );
        remove(&extra_item, "1.99.0", &bin, None, &ctx).unwrap();
        remove(&item, "1.99.0", &bin, None, &ctx).unwrap();
        assert!(!compiler("1.99.0").status.success());
        assert!(compiler("1.100.0").status.success());
    }

    #[test]
    #[ignore = "requires two separately downloaded and SHA-256 verified JDK releases"]
    fn real_jdk_releases_coexist_and_remove_independently() {
        let downloads = PathBuf::from(
            std::env::var_os("YOG_JDK_TEST_ARCHIVES").expect("verified archive directory"),
        );
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().to_path_buf());
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().to_path_buf(),
        };
        let source = Source::Adoptium { major: 21 };
        let item = Item::Component {
            id: "jdk-kit",
            source: &source,
            parallel_versions: true,
            archive_required_files: &[],
        };
        let run = |root: &Path, program: &str| {
            let path = root
                .join("bin")
                .join(crate::machine::platform::exe(program));
            let out = std::process::Command::new(path)
                .arg("-version")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let mut installed = Vec::new();
        for index in 0..2 {
            let version =
                std::fs::read_to_string(downloads.join(format!("{index}.version"))).unwrap();
            let archive = downloads.join(format!("{index}.tar.gz"));
            let checksum =
                std::fs::read_to_string(downloads.join(format!("{index}.sha256"))).unwrap();
            let expected = checksum.split_whitespace().next().unwrap();
            use sha2::{Digest, Sha256};
            let mut reader = std::fs::File::open(&archive).unwrap();
            let mut hash = Sha256::new();
            use std::io::Read;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = reader.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                hash.update(&buffer[..read]);
            }
            assert_eq!(crate::sources::http::hex(&hash.finalize()), expected);
            let mut release = Release::bare(&version);
            release.assets.push(Asset {
                name: "jdk.tar.gz".into(),
                url: String::new(),
                size: std::fs::metadata(&archive).unwrap().len(),
                sha256: Some(expected.into()),
            });
            let path = install(&item, &release, Some(&archive), None, &ctx).unwrap();
            assert!(crate::machine::detect::jdk_receipt_matches(
                &path,
                21,
                &version,
                &crate::machine::detect::RealSystem
            ));
            run(&path, "java");
            run(&path, "javac");
            installed.push((version, path));
        }
        let [(first_version, first), (_, second)] = installed.as_slice() else {
            panic!("two releases")
        };
        assert_ne!(first, second);
        remove(&item, first_version, first, None, &ctx).unwrap();
        assert!(!first.exists());
        run(second, "java");
        run(second, "javac");
    }

    #[test]
    fn jdk_archive_instances_are_validated_and_removed_independently() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path().to_path_buf());
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().to_path_buf(),
        };
        let java = Source::Adoptium { major: 21 };
        let jdk = Item::Component {
            id: "jdk-kit",
            source: &java,
            parallel_versions: true,
            archive_required_files: &[],
        };
        let archive = dir.path().join("jdk.tar.gz");
        let release = |version: &str| Release {
            rust_version: None,
            version: version.into(),
            assets: vec![Asset {
                name: "jdk.tar.gz".into(),
                url: String::new(),
                size: 0,
                sha256: None,
            }],
            prerelease: false,
            notes_url: None,
            title: None,
            published: None,
        };
        jdk_archive(&archive, "21.0.1", 1);
        let first = install(&jdk, &release("21.0.1+1"), Some(&archive), None, &ctx).unwrap();
        jdk_archive(&archive, "21.0.2", 2);
        let second = install(&jdk, &release("21.0.2+2"), Some(&archive), None, &ctx).unwrap();
        assert_eq!(first, home.component_dir("jdk-kit", "21.0.1+1"));
        assert_eq!(second, home.component_dir("jdk-kit", "21.0.2+2"));
        jdk_archive(&archive, "21.0.2", 3);
        assert!(install(&jdk, &release("21.0.2+2"), Some(&archive), None, &ctx).is_err());
        assert_eq!(
            std::fs::read_to_string(second.join("release")).unwrap(),
            "JAVA_VERSION=\"21.0.2\"\nJAVA_RUNTIME_VERSION=\"21.0.2+2-LTS\""
        );
        assert!(remove(&jdk, "21.0.1+1", &second, None, &ctx).is_err());
        remove(&jdk, "21.0.1+1", &first, None, &ctx).unwrap();
        assert!(!first.exists());
        assert!(second.exists());
    }
}
