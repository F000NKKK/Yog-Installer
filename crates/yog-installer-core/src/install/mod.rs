//! Installing and removing one component (or product), by its source kind:
//! downloaded files are unpacked into Yog's home (`files`), tools go through
//! rustup and cargo (`tools`).

pub mod archive;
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
    files::remove_dir(&dest)?;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::rename(&unpacked.staging, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    match item {
        Item::Product(p) => {
            let app = files::find_app(&dest)
                .ok_or_else(|| format!("{}: no .{} inside", p.id, launcher::APP_EXT))?;
            launcher::link_application(&app)?;
            Ok(app)
        }
        Item::Component { .. } => {
            let mac_jdk_home = dest.join("Contents").join("Home");
            if !mac_jdk_home.is_dir() {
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
        (_, Source::Rustup { toolchain }) => tools::toolchain(item.id(), toolchain, ctx),
        (
            _,
            Source::RustComponent {
                toolchain,
                component,
                ..
            },
        ) => tools::component(item.id(), toolchain, component, ctx),
        (_, Source::RustTargets { toolchain, targets }) => {
            tools::targets(item.id(), toolchain, targets, ctx)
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
        (_, Source::Adoptium { major }) => files::remove_dir(&ctx.home.jdk_dir(*major, version)),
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
        };
        let other = Item::Component {
            id: "another-kit",
            source: &source,
            parallel_versions: true,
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
}
