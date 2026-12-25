//! Carrying out a plan: each change downloaded, installed and recorded in
//! `components.ydata`, with progress events, until it's done, fails or is cancelled.

use crate::install::{self, Context, Item, archive};
use crate::plans::compat::Conflict;
use crate::plans::lifecycle::Transition;
use crate::plans::ownership::{Ownership, OwnershipChange};
use crate::plans::progress::{CANCELLED, Event};
use crate::plans::selection::Change;
use crate::sources::catalog::{Catalog, Source};
use crate::sources::releases::Release;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use yog_home::components::{Components, Installed};

/// When downloads happen, as VS Installer offers it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, yog_data::Schema)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Each package installs as soon as it's downloaded.
    #[default]
    InstallWhileDownloading,
    /// Everything downloads first, then installs (nothing changes if a download fails).
    DownloadAllThenInstall,
}

/// What to do: the changes, and the release each install or update takes.
pub struct Plan {
    pub changes: Vec<Change>,
    pub releases: BTreeMap<(String, String), Release>,
    /// Selected compiler used to build a Cargo tool in this product plan.
    pub rust_toolchains: BTreeMap<String, String>,
    pub compiler_conflicts: Vec<Conflict>,
    pub archive_issues: Vec<String>,
    /// Effective runtime bindings of the product being modified, not the global inventory.
    pub profile_versions: Option<BTreeMap<String, String>>,
    /// All selected instances, including older component pins used by versioned bundles.
    pub profile_instances: Option<BTreeMap<String, std::collections::BTreeSet<String>>>,
    /// Optional release-owned list of supported components and versions.
    pub supported_components: Option<BTreeMap<String, String>>,
    pub compatibility_releases: BTreeMap<(String, String), Release>,
    pub ownership: Option<OwnershipChange>,
}

impl Plan {
    pub fn release(&self, change: &Change) -> Option<&Release> {
        if matches!(change, Change::Remove { .. }) {
            return None;
        }
        self.releases.get(&change.key())
    }
    /// Bytes to download, as far as the releases say.
    pub fn download_size(&self, catalog: &Catalog) -> u64 {
        self.changes
            .iter()
            .filter_map(|c| self.asset_size(catalog, c))
            .sum()
    }

    fn asset_size(&self, catalog: &Catalog, change: &Change) -> Option<u64> {
        let release = self.release(change)?;
        install::asset(&item(catalog, change.id())?, release).map(|a| a.size)
    }
}

/// The catalog's product or component `id`.
pub fn item<'c>(catalog: &'c Catalog, id: &'c str) -> Option<Item<'c>> {
    if let Some(p) = catalog.product(id) {
        return Some(Item::Product(p));
    }
    catalog.component(id).map(|c| Item::Component {
        id: &c.id,
        source: &c.source,
        parallel_versions: c.parallel_versions,
        archive_required_files: &c.archive_required_files,
    })
}

/// Carries out `plan`; `keep_downloads`: leave what was downloaded in the cache.
pub fn apply(
    catalog: &Catalog,
    plan: &Plan,
    mode: Mode,
    keep_downloads: bool,
    ctx: &Context,
) -> Result<(), String> {
    apply_inner(catalog, plan, mode, keep_downloads, ctx, None)
}

/// Runs a transaction belonging to an explicitly selected product profile.
pub fn apply_scoped(
    catalog: &Catalog,
    plan: &Plan,
    mode: Mode,
    keep_downloads: bool,
    ctx: &Context,
    product: &str,
) -> Result<(), String> {
    apply_inner(catalog, plan, mode, keep_downloads, ctx, Some(product))
}

fn apply_inner(
    catalog: &Catalog,
    plan: &Plan,
    mode: Mode,
    keep_downloads: bool,
    ctx: &Context,
    profile: Option<&str>,
) -> Result<(), String> {
    ctx.sink.event(Event::Started {
        packages: plan.changes.len(),
        bytes: plan.download_size(catalog),
    });
    let result = (|| {
        validate_plan(catalog, plan, ctx.home)?;
        let has_lifecycle = catalog.components.iter().any(|c| c.lifecycle.is_some());
        let transition = if !has_lifecycle {
            // Preserve ordinary plan execution without imposing service-specific
            // profile resolution on catalogs that declare no service lifecycle.
            None
        } else if let Some(product) = profile {
            if plan
                .ownership
                .as_ref()
                .is_some_and(|owner| owner.product != product)
            {
                return Err("The service profile does not match the installation plan.".into());
            }
            let empty = BTreeMap::new();
            if plan.profile_versions.is_none()
                && !plan
                    .ownership
                    .as_ref()
                    .is_some_and(|owner| owner.selection.is_none())
            {
                return Err("The service profile has no resolved target.".into());
            }
            Some(Transition::prepare_with_ownership(
                catalog,
                product,
                plan.profile_versions.as_ref().unwrap_or(&empty),
                &plan.changes,
                plan.ownership.as_ref(),
                ctx.home,
            )?)
        } else {
            Transition::check_unscoped(catalog, &plan.changes, ctx.home)?;
            None
        };
        let retirements = plan
            .changes
            .iter()
            .filter(|change| is_deferred_retirement(catalog, plan, change))
            .cloned()
            .collect::<Vec<_>>();
        run(
            catalog,
            plan,
            mode,
            keep_downloads,
            ctx,
            transition.as_ref(),
        )?;

        if let Some(change) = &plan.ownership {
            ctx.cancel.check()?;
            Ownership::commit(ctx.home, change)?;
        }
        if let Some(transition) = transition {
            transition.start(ctx)?;
        }
        super::retirement::retire(
            catalog,
            &retirements,
            ctx,
            plan.changes.len() - retirements.len(),
            plan.changes.len(),
        )
        .map_err(|error| {
            format!("Product and new profile updated; old component cleanup failed: {error}")
        })?;
        Ok(())
    })();
    let cancelled = result.as_ref().is_err_and(|e| e == CANCELLED);
    ctx.sink.event(Event::Finished {
        ok: result.is_ok(),
        cancelled,
        error: result.clone().err().filter(|_| !cancelled),
    });
    result
}

/// Validate compatibility before the operation journal or installation is changed.
pub fn validate_plan(catalog: &Catalog, plan: &Plan, home: &yog_home::Home) -> Result<(), String> {
    if let Some(conflict) = plan.compiler_conflicts.first() {
        return Err(format!(
            "Cargo component {} {} requires Rust {} or newer; selected Rust {}.",
            conflict.component,
            conflict.version,
            conflict.requirement.trim_start_matches(">="),
            conflict.found.as_deref().unwrap_or("?")
        ));
    }
    let installed = if plan.profile_versions.is_none() && !plan.releases.is_empty() {
        crate::detect::installed(
            catalog,
            &Components::read(&home.components_file())?,
            &crate::detect::RealSystem,
        )
    } else {
        Vec::new()
    };
    let conflicts = crate::plans::overview::conflicts(catalog, plan, &installed)?;
    if let Some(conflict) = conflicts.first() {
        return Err(format!(
            "Release {} {} needs {} {} — selected {}.",
            conflict.component,
            conflict.version,
            conflict.needs,
            conflict.requirement,
            conflict.found.as_deref().unwrap_or("none")
        ));
    }
    Ok(())
}

/// Defer only dependency removal from a retained product profile, not uninstall.
fn is_deferred_retirement(catalog: &Catalog, plan: &Plan, change: &Change) -> bool {
    matches!(change, Change::Remove { .. })
        && catalog.component(change.id()).is_some()
        && plan
            .ownership
            .as_ref()
            .is_some_and(|owner| owner.selection.is_some())
}

fn run(
    catalog: &Catalog,
    plan: &Plan,
    mode: Mode,
    keep_downloads: bool,
    ctx: &Context,
    transition: Option<&Transition>,
) -> Result<(), String> {
    let mut downloads: BTreeMap<(String, String), PathBuf> = BTreeMap::new();
    if mode == Mode::DownloadAllThenInstall {
        for change in &plan.changes {
            if let Some(path) = download(catalog, plan, change, ctx)? {
                downloads.insert(change.key(), path);
            }
        }
    }
    // Every stop is complete before streaming, staging or replacing files.
    // In download-all mode a failed download has not stopped a service.
    if let Some(transition) = transition {
        transition.stop(ctx)?;
    }
    let file = ctx.home.components_file();
    let mut components = Components::read(&file)?;
    for (i, change) in plan
        .changes
        .iter()
        .filter(|change| !is_deferred_retirement(catalog, plan, change))
        .enumerate()
    {
        ctx.cancel.check()?;
        let id = change.id();
        let the = item(catalog, id).ok_or_else(|| format!("{id} isn't in the catalog"))?;
        let installing = Event::Installing {
            component: id.to_string(),
            index: i + 1,
            of: plan.changes.len(),
        };
        let release = plan.release(change);
        let key = change.key();
        // An archive, while it downloads: unpacked as the bytes arrive.
        let streamed = match (mode, release, downloads.contains_key(&key)) {
            (Mode::InstallWhileDownloading, Some(release), false) => {
                stream_in(&the, release, &installing, keep_downloads, ctx)?
            }
            _ => None,
        };
        let download = match (&streamed, downloads.remove(&key)) {
            (Some(_), _) => None,
            (None, Some(path)) => Some(path),
            (None, None) => download(catalog, plan, change, ctx)?,
        };
        if streamed.is_none() {
            ctx.sink.event(installing);
        }
        match change {
            Change::Install { version, .. } | Change::Update { to: version, .. } => {
                let release = release.ok_or_else(|| format!("{id}: no release {version}"))?;
                let path = match streamed {
                    Some(path) => path,
                    None => install::install(
                        &the,
                        release,
                        download.as_deref(),
                        plan.rust_toolchains
                            .get(id)
                            .map(String::as_str)
                            .or_else(|| catalog.rust_toolchain_for(id)),
                        ctx,
                    )?,
                };
                if let Change::Update { from, .. } = change {
                    replace_old(&the, &mut components, (from, version), &path, ctx)?;
                }
                components.put(Installed {
                    id: id.to_string(),
                    version: version.clone(),
                    path,
                });
                ctx.sink.event(Event::Installed {
                    component: id.to_string(),
                    version: version.clone(),
                });
            }
            Change::Remove { version, .. } => {
                let path = components
                    .installed
                    .iter()
                    .find(|c| c.id == id && &c.version == version)
                    .map(|c| c.path.clone());
                install::remove(
                    &the,
                    version,
                    &path.unwrap_or_default(),
                    catalog.rust_toolchain_for(id),
                    ctx,
                )?;
                components.remove(id, version);
                ctx.sink.event(Event::Removed {
                    component: id.to_string(),
                });
            }
        }
        components.write(&file)?;
        if let Some(path) = download.filter(|_| !keep_downloads) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

/// After an update `from` → `to`: the old version's files go (unless the
/// new one is in the same place — a tool replaced in place), and its record;
/// a product's every other version too (one an older update left behind).
fn replace_old(
    the: &Item,
    components: &mut Components,
    (from, to): (&str, &str),
    new: &PathBuf,
    ctx: &Context,
) -> Result<(), String> {
    let id = the.id();
    let old = components
        .installed
        .iter()
        .find(|c| c.id == id && c.version == from)
        .map(|c| c.path.clone());
    if let Some(old) = old.filter(|o| o != new && !in_place(the.source())) {
        install::remove_replaced(the, from, &old, ctx)?;
    }
    components.remove(id, from);
    install::remove_other_versions(the, to, ctx)
}

/// rustup and cargo keep one version of what they install: an update replaces it.
fn in_place(source: &Source) -> bool {
    matches!(
        source,
        Source::Crate { .. }
            | Source::Rustup { .. }
            | Source::RustTargets { .. }
            | Source::RustComponent { .. }
    )
}

/// Downloads `the`'s archive and unpacks it at once, while it arrives
/// (`installing` is told as it starts); where it went — none when its
/// download isn't an archive (it's installed from the file).
fn stream_in(
    the: &Item,
    release: &Release,
    installing: &Event,
    keep_downloads: bool,
    ctx: &Context,
) -> Result<Option<PathBuf>, String> {
    let (Some(asset), Some(unpack)) = (
        install::asset(the, release),
        install::unpacking(the, release, ctx),
    ) else {
        return Ok(None);
    };
    // ZIP executable permissions live in the central directory, unavailable
    // in the local headers. Use the existing verified cache for ZIP rather
    // than extracting it prematurely. Tar formats still stream concurrently.
    if unpack.kind == archive::Kind::Zip {
        return Ok(None);
    }
    let dest = cache_path(ctx, the.id(), release, &asset.name);
    let _ = std::fs::remove_dir_all(&unpack.staging);
    ctx.sink.event(installing.clone());
    let progress = |done, total| {
        ctx.sink.event(Event::Downloading {
            component: the.id().to_string(),
            done,
            total,
        })
    };
    let unpack_into = |pipe: &mut crate::sources::download::Pipe| {
        archive::unpack_stream(pipe, unpack.kind, &unpack.staging, unpack.strip, ctx.cancel)
    };
    crate::sources::download::stream(
        &asset.url,
        &dest,
        asset.sha256.as_deref(),
        ctx.cancel,
        &progress,
        Some(unpack_into),
    )?;
    let path = install::finish(the, release, &unpack, ctx)?;
    if !keep_downloads {
        let _ = std::fs::remove_file(&dest);
    }
    Ok(Some(path))
}

/// Where `id`'s download of `release` waits in the cache.
fn cache_path(ctx: &Context, id: &str, release: &Release, name: &str) -> PathBuf {
    ctx.home
        .cache_dir()
        .join(id)
        .join(&release.version)
        .join(name)
}

/// Fetches `change`'s asset into the cache; none when it has none (a tool's, a removal).
fn download(
    catalog: &Catalog,
    plan: &Plan,
    change: &Change,
    ctx: &Context,
) -> Result<Option<PathBuf>, String> {
    let (Change::Install { .. } | Change::Update { .. }) = change else {
        return Ok(None);
    };
    let id = change.id();
    let Some(release) = plan.release(change) else {
        return Ok(None);
    };
    let Some(asset) = item(catalog, id).and_then(|i| install::asset(&i, release).cloned()) else {
        return Ok(None);
    };
    let dest = cache_path(ctx, id, release, &asset.name);
    let progress = |done, total| {
        ctx.sink.event(Event::Downloading {
            component: id.to_string(),
            done,
            total,
        })
    };
    crate::sources::download::download(
        &asset.url,
        &dest,
        asset.sha256.as_deref(),
        ctx.cancel,
        &progress,
    )?;
    Ok(Some(dest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plans::progress::Cancel;
    use crate::plans::selection::Selection;

    #[test]
    fn a_selection_only_plan_persists_ownership_but_a_cancelled_plan_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(dir.path().to_path_buf());
        let catalog = Catalog::test_catalog();
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().to_path_buf(),
        };
        let selection = Selection {
            checked: ["zig".into()].into(),
            ..Default::default()
        };
        let plan = Plan {
            changes: vec![],
            releases: BTreeMap::new(),
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            archive_issues: Vec::new(),
            profile_versions: None,
            profile_instances: None,
            supported_components: None,
            compatibility_releases: BTreeMap::new(),
            ownership: Some(OwnershipChange {
                product: "yog.idle".into(),
                selection: Some(selection.clone()),
                external: Vec::new(),
            }),
        };
        apply(&catalog, &plan, Mode::default(), false, &ctx).unwrap();
        let read = Ownership::read(&home).unwrap();
        assert!(!read.needs_commit("yog.idle", &selection));
        // Existing callers without a resolved service profile remain valid
        // when the catalog declares no lifecycle.
        apply_scoped(&catalog, &plan, Mode::default(), false, &ctx, "yog.idle").unwrap();
        assert_eq!(Ownership::read(&home).unwrap(), read);
        cancel.cancel();
        let remove = Plan {
            changes: vec![],
            releases: BTreeMap::new(),
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            archive_issues: Vec::new(),
            profile_versions: None,
            profile_instances: None,
            supported_components: None,
            compatibility_releases: BTreeMap::new(),
            ownership: Some(OwnershipChange {
                product: "yog.idle".into(),
                selection: None,
                external: Vec::new(),
            }),
        };
        assert_eq!(
            apply(&catalog, &remove, Mode::default(), false, &ctx).unwrap_err(),
            CANCELLED
        );
        assert_eq!(Ownership::read(&home).unwrap(), read);
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;
    use crate::machine::detect::{self, RealSystem};
    use crate::plans::progress::Cancel;
    use crate::plans::selection::Selection;
    use crate::plans::versioned::Planning;
    use crate::sources::releases::{Asset, SOURCE_ARCHIVE};
    use sha2::{Digest, Sha256};
    use std::fs;

    const SDK: &str = "some.sdk";
    const STABLE: &str = "editor.stable";
    const NIGHTLY: &str = "editor.nightly";

    const CATALOG: &str = r#"
[[group]]
id = "sdk"
name = "SDKs"
[[product]]
id = "editor.stable"
name = "Editor"
description = ""
program = "editor"
workloads = []
source = { kind = "github", repo = "owner/editor", assets = {}, channel = { kind = "stable" } }
[[product]]
id = "editor.nightly"
name = "Editor Nightly"
description = ""
program = "editor-nightly"
workloads = []
source = { kind = "github", repo = "owner/editor", assets = {}, channel = { kind = "prerelease-prefix", prefix = "nightly-" } }
[[component]]
id = "some.sdk"
name = "Development kit"
description = ""
group = "sdk"
parallel_versions = true
source = { kind = "git", repo = "owner/sdk" }
"#;

    fn select_sdk(version: &str) -> Selection {
        Selection {
            checked: [SDK.into()].into(),
            versions: [(SDK.into(), [version.into()].into())].into(),
            ..Default::default()
        }
    }

    fn cached_release(ctx: &Context, version: &str, supplied: Option<&std::path::Path>) -> Release {
        let asset = Asset {
            name: SOURCE_ARCHIVE.into(),
            url: "offline://no-network".into(),
            size: 0,
            sha256: None,
        };
        let mut release = Release::bare(version);
        release.assets.push(asset);
        let path = cache_path(ctx, SDK, &release, SOURCE_ARCHIVE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if let Some(supplied) = supplied {
            fs::copy(supplied, &path).unwrap();
        } else {
            let file = fs::File::create(&path).unwrap();
            let writer = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut tar = tar::Builder::new(writer);
            let mut header = tar::Header::new_gnu();
            header.set_size(version.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, "sdk/version", version.as_bytes())
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let bytes = fs::read(&path).unwrap();
        release.assets[0].size = bytes.len() as u64;
        release.assets[0].sha256 = Some(crate::sources::http::hex(&Sha256::digest(&bytes)));
        release
    }

    fn marker_bytes(ctx: &Context, release: &Release, marker: &str) -> Vec<u8> {
        use std::io::Read;
        let file = fs::File::open(cache_path(ctx, SDK, release, SOURCE_ARCHIVE)).unwrap();
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let path = entry.path().unwrap();
            let rest: PathBuf = path.components().skip(1).collect();
            if rest == std::path::Path::new(marker) {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                return bytes;
            }
        }
        panic!("missing marker from fixture archive");
    }

    fn planned(
        catalog: &Catalog,
        ctx: &Context,
        product: &str,
        selection: &Selection,
        releases: &[Release],
    ) -> Plan {
        let installed = detect::installed(
            catalog,
            &Components::read(&ctx.home.components_file()).unwrap(),
            &RealSystem,
        );
        let latest = [(SDK.to_owned(), releases.last().unwrap().clone())].into();
        let parallel = [(SDK.to_owned(), releases.to_vec())].into();
        Planning {
            catalog,
            installed: &installed,
            newest: &latest,
            parallel: &parallel,
            ownership: &Ownership::read(ctx.home).unwrap(),
        }
        .build(product, selection)
        .unwrap()
    }

    fn setup_legacy(catalog: &Catalog, ctx: &Context, release: &Release) -> PathBuf {
        let home = ctx.home;
        let mut legacy_catalog = catalog.clone();
        legacy_catalog.components[0].parallel_versions = false;
        let old_archive = cache_path(ctx, SDK, release, SOURCE_ARCHIVE);
        let old = install::install(
            &item(&legacy_catalog, SDK).unwrap(),
            release,
            Some(&old_archive),
            None,
            ctx,
        )
        .unwrap();
        let mut receipts = Components::default();
        receipts.put(Installed {
            id: SDK.into(),
            version: release.version.clone(),
            path: old.clone(),
        });
        for (product, version) in [(STABLE, "2.8.0"), (NIGHTLY, "nightly-20261223-000000")] {
            let path = home.product_dir(product, version);
            fs::create_dir_all(&path).unwrap();
            receipts.put(Installed {
                id: product.into(),
                version: version.into(),
                path,
            });
        }
        receipts.write(&home.components_file()).unwrap();
        // Old format without version pins, and a second product with no receipt at all.
        fs::write(
            home.root().join("component-ownership.toml"),
            r#"
[selections."editor.stable"]
workloads = []
unchecked = []
checked = ["some.sdk"]
"#,
        )
        .unwrap();
        old
    }

    fn migrate(versions: [&str; 2], supplied: [Option<&std::path::Path>; 2], marker: &str) {
        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: temp.path().join("bin"),
        };
        let catalog = Catalog::parse(CATALOG).unwrap();
        let [previous, next] = versions;
        let releases = [
            cached_release(&ctx, previous, supplied[0]),
            cached_release(&ctx, next, supplied[1]),
        ];
        let expected = [
            marker_bytes(&ctx, &releases[0], marker),
            marker_bytes(&ctx, &releases[1], marker),
        ];
        let old = setup_legacy(&catalog, &ctx, &releases[0]);
        let receipts = Components::read(&home.components_file()).unwrap();
        let installed = detect::installed(&catalog, &receipts, &RealSystem);
        let before = Ownership::read(&home).unwrap();
        let stable = before.selection(&catalog, STABLE, &installed);
        assert_eq!(stable, select_sdk(previous));
        let plan = planned(&catalog, &ctx, STABLE, &stable, &releases);
        assert!(plan.changes.is_empty());
        apply(&catalog, &plan, Mode::default(), true, &ctx).unwrap();
        let nightly = planned(&catalog, &ctx, NIGHTLY, &select_sdk(next), &releases);
        assert_eq!(
            nightly.changes,
            [Change::Install {
                id: SDK.into(),
                version: next.into()
            }]
        );
        apply(&catalog, &nightly, Mode::DownloadAllThenInstall, true, &ctx).unwrap();
        let new = home.component_dir(SDK, next);
        assert_eq!(fs::read(old.join(marker)).unwrap(), expected[0]);
        assert_eq!(fs::read(new.join(marker)).unwrap(), expected[1]);
        // Stable now joins Nightly on the newer SDK. Only then can old files go.
        let upgrade = planned(&catalog, &ctx, STABLE, &select_sdk(next), &releases);
        assert_eq!(
            upgrade.changes,
            [Change::Remove {
                id: SDK.into(),
                version: previous.into()
            }]
        );
        apply(&catalog, &upgrade, Mode::default(), true, &ctx).unwrap();
        assert!(!old.exists());
        assert_eq!(fs::read(new.join(marker)).unwrap(), expected[1]);
        let inventory = Components::read(&home.components_file()).unwrap();
        let installed = detect::installed(&catalog, &inventory, &RealSystem);
        let ownership = Ownership::read(&home).unwrap();
        assert_eq!(
            ownership.selection(&catalog, STABLE, &installed),
            select_sdk(next)
        );
        assert_eq!(
            ownership.selection(&catalog, NIGHTLY, &installed),
            select_sdk(next)
        );
        assert_eq!(inventory.installed.len(), 3); // two products, one shared SDK
        let remove = planned(&catalog, &ctx, NIGHTLY, &Selection::default(), &releases);
        assert!(remove.changes.is_empty()); // Stable still needs it
        apply(&catalog, &remove, Mode::default(), true, &ctx).unwrap();
        assert!(new.exists());
    }

    #[test]
    fn migrate_legacy_selection_with_two_delivery_channels_then_remove_only_unshared_versions() {
        migrate(["1.0.0", "2.0.0"], [None, None], "version");
    }

    #[test]
    #[ignore = "requires two genuine SDK release archives"]
    fn migrate_two_public_sdk_release_archives() {
        let dir = PathBuf::from(std::env::var("YOG_REAL_SDK_ARCHIVES").unwrap());
        let old = dir.join("0.7.0-beta.6.tar.gz");
        let new = dir.join("0.7.0-beta.7.tar.gz");
        migrate(
            ["0.7.0-beta.6", "0.7.0-beta.7"],
            [Some(&old), Some(&new)],
            "rust/Cargo.toml",
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod native_package_tests {
    use super::*;
    use crate::plans::progress::Cancel;
    use crate::sources::releases::Asset;
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path, process::Command};

    fn package_release(ctx: &Context, id: &str, version: &str, package: &Path) -> Release {
        let bytes = fs::read(package).unwrap();
        let asset = Asset {
            name: "editor.deb".into(),
            url: "offline://no-network".into(),
            size: bytes.len() as u64,
            sha256: Some(crate::sources::http::hex(&Sha256::digest(&bytes))),
        };
        let mut release = Release::bare(version);
        let dest = cache_path(ctx, id, &release, &asset.name);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, bytes).unwrap();
        release.assets.push(asset);
        release
    }

    fn plan(changes: Vec<Change>, releases: BTreeMap<(String, String), Release>) -> Plan {
        Plan {
            changes,
            releases,
            rust_toolchains: BTreeMap::new(),
            compiler_conflicts: Vec::new(),
            archive_issues: Vec::new(),
            profile_versions: Some(BTreeMap::new()),
            profile_instances: None,
            supported_components: None,
            compatibility_releases: BTreeMap::new(),
            ownership: None,
        }
    }

    fn package_version(package: &Path, nightly: bool) -> String {
        let metadata = Command::new("dpkg-deb")
            .args(["-f"])
            .arg(package)
            .arg("Version")
            .output()
            .unwrap();
        assert!(metadata.status.success());
        let version = std::str::from_utf8(&metadata.stdout).unwrap().trim();
        if !nightly {
            return version.to_owned();
        }
        let (_, stamp) = version
            .split_once("-nightly.")
            .expect("Nightly package version must carry its release stamp");
        let (day, time) = stamp.split_once('.').unwrap();
        assert_eq!(day.len(), 8);
        format!("nightly-{day}-{:06}", time.parse::<u32>().unwrap())
    }

    fn reference_program(package: &Path, product: &str, program: &str, root: &Path) -> Vec<u8> {
        let metadata = Command::new("dpkg-deb")
            .args(["-f"])
            .arg(package)
            .arg("Package")
            .output()
            .unwrap();
        assert!(metadata.status.success());
        assert_eq!(String::from_utf8_lossy(&metadata.stdout).trim(), program);
        let directory = root.join(product);
        let output = Command::new("dpkg-deb")
            .arg("-x")
            .arg(package)
            .arg(&directory)
            .output()
            .unwrap();
        assert!(output.status.success());
        fs::read(directory.join("usr/bin").join(program)).unwrap()
    }

    const CLI: &str = "yog.cli";
    const ANALYZER: &str = "yog.script.analyzer";
    const COMPILER: &str = "rust.toolchain";

    struct NativeTools {
        cli: crate::machine::detect::Found,
        analyzer: Option<crate::machine::detect::Found>,
        workers: Vec<crate::machine::detect::Found>,
        manifest: crate::plans::compat::ReleaseManifest,
    }

    fn external_tool(catalog: &Catalog, id: &str, path: &Path) -> crate::machine::detect::Found {
        let path = fs::canonicalize(path).unwrap();
        let Source::Crate {
            executable: Some(executable),
            ..
        } = &catalog.component(id).unwrap().source
        else {
            panic!("native tool must declare an executable identity");
        };
        let output = Command::new(&path).arg("--version").output().unwrap();
        assert!(output.status.success());
        let version = executable
            .version(std::str::from_utf8(&output.stdout).unwrap())
            .unwrap();
        crate::machine::detect::Found {
            id: id.into(),
            version,
            path: Some(path),
            managed: false,
        }
    }

    fn native_tools(catalog: &Catalog) -> Option<NativeTools> {
        use crate::plans::compat::ReleaseManifest;
        let cli = std::env::var_os("YOG_NATIVE_CLI");
        let analyzer = std::env::var_os("YOG_NATIVE_ANALYZER");
        if cli.is_none() {
            assert!(
                analyzer.is_none(),
                "YOG_NATIVE_ANALYZER requires YOG_NATIVE_CLI"
            );
            return None;
        }
        let cli = external_tool(catalog, CLI, Path::new(&cli.unwrap()));
        let analyzer = analyzer.map(|path| external_tool(catalog, ANALYZER, Path::new(&path)));
        let manifest = std::env::var_os("YOG_NATIVE_MANIFEST").map_or_else(
            || {
                assert!(
                    analyzer.is_none(),
                    "Standalone native smoke requires the candidate release manifest"
                );
                // Legacy published acceptance fixture (2.9.0) is deliberately kept
                // on the compatible old CLI; no legacy path in production.
                serde_json::from_str::<ReleaseManifest>(
                    r#"{"requires":{"yog.cli":">=0.60.0, <0.61.0","rust.toolchain":">=1.100.0"}}"#,
                )
                .unwrap()
            },
            |path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap(),
        );
        assert!(manifest.requires.contains_key(CLI) && manifest.requires.contains_key(COMPILER));
        assert_eq!(manifest.requires.contains_key(ANALYZER), analyzer.is_some());
        if analyzer.is_none() {
            assert!(crate::plans::compat::meets(
                &cli.version,
                ">=0.60.0, <0.61.0"
            ));
        } else {
            assert!(
                !Command::new(cli.path.as_ref().unwrap())
                    .args(["lsp", "--help"])
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "The new CLI must not expose the legacy LSP subcommand"
            );
        }
        // A new release may require independently published worker packages.
        // The native acceptance checkout installs each executable into one
        // test Cargo root; bind its actual binary rather than inferring a
        // worker from the coordinator version.
        let mut workers = Vec::new();
        for (id, program) in [
            ("yog.script.generator", "yog-script-generator"),
            ("yog.script.compiler", "yog-script-compiler"),
        ] {
            if manifest.requires.contains_key(id) {
                let path = cli
                    .path
                    .as_ref()
                    .unwrap()
                    .with_file_name(format!("{program}{}", std::env::consts::EXE_SUFFIX));
                workers.push(external_tool(catalog, id, &path));
            }
        }
        Some(NativeTools {
            cli,
            analyzer,
            workers,
            manifest,
        })
    }

    fn native_catalog() -> Catalog {
        if std::env::var_os("YOG_NATIVE_ANALYZER").is_some() {
            let idle =
                std::env::var_os("YOG_NATIVE_IDLE_CATALOG").expect("Missing exact IDLE catalog");
            let loader = std::env::var_os("YOG_NATIVE_LOADER_CATALOG")
                .expect("Missing exact Loader catalog");
            crate::sources::registry::native_owner_catalog(Path::new(&idle), Path::new(&loader))
                .unwrap()
        } else {
            Catalog::parse(include_str!(
                "../../../../catalog/test-current-fixture.toml"
            ))
            .unwrap()
        }
    }

    fn bind_native_profiles(
        catalog: &Catalog,
        ctx: &Context,
        inventory: &Components,
        tools: &NativeTools,
    ) {
        use crate::machine::detect::Found;
        use crate::plans::{compat::check, selection::Selection, versioned::Planning};
        let rust = Command::new("rustc").arg("--version").output().unwrap();
        assert!(rust.status.success());
        let rust_version = String::from_utf8_lossy(&rust.stdout)
            .split_whitespace()
            .nth(1)
            .unwrap()
            .to_owned();
        let mut installed = inventory
            .installed
            .iter()
            .map(|record| Found {
                id: record.id.clone(),
                version: record.version.clone(),
                path: Some(record.path.clone()),
                managed: true,
            })
            .collect::<Vec<_>>();
        let compiler = Found {
            id: COMPILER.into(),
            version: rust_version,
            path: Some(crate::machine::detect::cargo_bin(
                &crate::machine::detect::RealSystem,
            )),
            managed: false,
        };
        installed.extend([tools.cli.clone(), compiler.clone()]);
        installed.extend(tools.analyzer.clone());
        installed.extend(tools.workers.clone());

        // The pre-versioned Stable receipt knows only its old CLI/compiler.
        // The actual target manifest is what adds the standalone analyzer to
        // the migrated profile, exactly as the production Modify planner does.
        fs::write(
            ctx.home.root().join("component-ownership.toml"),
            r#"
[selections."yog.idle"]
workloads = []
unchecked = []
checked = ["yog.cli", "rust.toolchain"]
"#,
        )
        .unwrap();
        for product in ["yog.idle", "yog.idle.nightly"] {
            let ownership = Ownership::read(ctx.home).unwrap();
            let chosen = if product == "yog.idle" {
                ownership.selection(catalog, product, &installed)
            } else {
                Selection::default()
            };
            let mut needs = tools.manifest.needs(product);
            let product_version = installed
                .iter()
                .find(|f| f.id == product)
                .unwrap()
                .version
                .clone();
            if let Some(historical) = catalog
                .product(product)
                .unwrap()
                .historical_requirements
                .get(&product_version)
            {
                needs.refine(historical);
            }
            let (plan, _) = Planning {
                catalog,
                installed: &installed,
                newest: &BTreeMap::new(),
                parallel: &BTreeMap::new(),
                ownership: &ownership,
            }
            .build_with_needs(product, &chosen, &needs)
            .unwrap();
            assert!(plan.changes.is_empty());
            let versions = plan.profile_versions.as_ref().unwrap();
            assert!(check(&[(product.into(), product_version, needs)], versions).is_empty());
            let receipt = plan.ownership.as_ref().unwrap();
            for tool in [&tools.cli, &compiler]
                .into_iter()
                .chain(tools.analyzer.as_ref())
                .chain(&tools.workers)
            {
                assert!(receipt.external.iter().any(|binding| binding.id == tool.id
                    && binding.version == tool.version
                    && Some(&binding.path) == tool.path.as_ref()));
            }
            apply(catalog, &plan, Mode::default(), true, ctx).unwrap();
            let persisted = Ownership::read(ctx.home).unwrap();
            assert!(!persisted.external_changed(product, &receipt.external));
            let selection = persisted.selection(catalog, product, &installed);
            for tool in [&tools.cli, &compiler]
                .into_iter()
                .chain(tools.analyzer.as_ref())
                .chain(&tools.workers)
            {
                assert_eq!(selection.versions[&tool.id], [tool.version.clone()].into());
            }
        }
    }

    /// The published historical editors still use their original transport.
    /// This test-only distinction must not become a production compatibility shim.
    fn managed_lsp(tools: &NativeTools) -> bool {
        crate::plans::compat::meets(&tools.cli.version, ">=0.62.0")
    }

    struct StopNativeService<'a> {
        tools: &'a NativeTools,
        home: &'a yog_home::Home,
        product: &'a str,
    }

    impl Drop for StopNativeService<'_> {
        fn drop(&mut self) {
            if managed_lsp(self.tools) {
                let _ = Command::new(self.tools.cli.path.as_ref().unwrap())
                    .args(["services", "stop"])
                    .env(yog_ids::env::HOME, self.home.root())
                    .env("YOG_PRODUCT_ID", self.product)
                    .output();
            }
        }
    }

    fn exchange_installed_lsp(
        executable: &Path,
        product: &str,
        home: &yog_home::Home,
        tools: &NativeTools,
    ) {
        let cli = Command::new(executable)
            .args(["--yog-profile-tool", "yog", "--version"])
            .env(yog_ids::env::HOME, home.root())
            .env("YOG_PRODUCT_ID", product)
            .output()
            .unwrap();
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&cli.stdout).trim(),
            format!("yog {}", tools.cli.version)
        );
        let _stop = StopNativeService {
            tools,
            home,
            product,
        };
        let (args, version): (&[&str], &str) = if let Some(analyzer) = &tools.analyzer {
            let args = if managed_lsp(tools) {
                &["--yog-profile-tool", "yog", "services", "lsp"][..]
            } else {
                &["--yog-profile-tool", "yog-script-analyzer"][..]
            };
            (args, &analyzer.version)
        } else {
            (&["--yog-profile-tool", "yog", "lsp"], &tools.cli.version)
        };
        exchange_lsp(executable, args, version, home, product);
    }

    fn exchange_lsp(
        executable: &Path,
        args: &[&str],
        version: &str,
        home: &yog_home::Home,
        product: &str,
    ) {
        use serde_json::json;
        use std::{
            io::{BufRead, BufReader, Write},
            process::Stdio,
        };
        let uri = "file:///virtual-yog-package/Probe.ys";
        let requests = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
            json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
                "uri":uri,"languageId":"yog-script","version":1,"text":"public class Probe {\n public i32 Read(i32 value) => value + 1;\n}\n"
            }}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"shutdown","params":null}),
            json!({"jsonrpc":"2.0","method":"exit","params":null}),
        ];
        let mut child = Command::new(executable)
            .args(args)
            .env(yog_ids::env::HOME, home.root())
            .env("YOG_PRODUCT_ID", product)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut responses = BTreeMap::new();
        // The standalone server analyzes on a worker. Do not send shutdown
        // or EOF until the semantic response was actually received.
        for request in requests {
            let body = serde_json::to_vec(&request).unwrap();
            write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
            stdin.write_all(&body).unwrap();
            stdin.flush().unwrap();
            if let Some(id) = request["id"].as_u64() {
                let response = read_lsp_response(&mut stdout, id);
                responses.insert(id, response);
            }
        }
        drop(stdin);
        assert!(child.wait().unwrap().success());
        assert_eq!(responses[&1]["serverInfo"]["version"], version);
        assert!(!responses[&2]["data"].as_array().unwrap().is_empty());
        assert!(responses[&3].is_null());

        fn read_lsp_response(stdout: &mut impl BufRead, id: u64) -> serde_json::Value {
            loop {
                let mut size = None;
                loop {
                    let mut line = String::new();
                    assert!(
                        stdout.read_line(&mut line).unwrap() > 0,
                        "LSP exited before response {id}"
                    );
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(length) = line.strip_prefix("Content-Length:") {
                        size = Some(length.trim().parse::<usize>().unwrap());
                    }
                }
                let mut bytes = vec![0; size.unwrap()];
                stdout.read_exact(&mut bytes).unwrap();
                let message: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                if let Some(response_id) = message["id"].as_u64() {
                    assert_eq!(response_id, id);
                    assert!(message.get("error").is_none(), "{message}");
                    return message["result"].clone();
                }
            }
        }
    }

    #[test]
    #[ignore = "requires actual CLI and matching release metadata; standalone mode also requires analyzer and owner catalogs"]
    fn native_profiles_bind_actual_tools() {
        // Headless profile regression: use the real external binaries and
        // real owner manifest, but do not claim a native editor package ran.
        let catalog = native_catalog();
        let tools = native_tools(&catalog).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        fs::create_dir_all(home.root()).unwrap();
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: temp.path().join("bin"),
        };
        let fixtures = if tools.analyzer.is_some() {
            [
                (
                    "yog.idle",
                    if managed_lsp(&tools) {
                        "2.11.0"
                    } else {
                        "2.10.0"
                    },
                ),
                ("yog.idle.nightly", "nightly-20261224-000001"),
            ]
        } else {
            [
                ("yog.idle", "2.9.0"),
                ("yog.idle.nightly", "nightly-20261223-092102"),
            ]
        };
        let inventory = Components {
            installed: fixtures
                .into_iter()
                .map(|(id, version)| Installed {
                    id: id.into(),
                    version: version.into(),
                    path: temp.path().join(id),
                })
                .collect(),
        };
        inventory.write(&home.components_file()).unwrap();
        bind_native_profiles(&catalog, &ctx, &inventory, &tools);
        for product in &inventory.installed {
            let _stop = StopNativeService {
                tools: &tools,
                home: &home,
                product: &product.id,
            };
            if let Some(analyzer) = &tools.analyzer {
                let (program, args): (&Path, &[&str]) = if managed_lsp(&tools) {
                    (tools.cli.path.as_ref().unwrap(), &["services", "lsp"])
                } else {
                    (analyzer.path.as_ref().unwrap(), &[])
                };
                exchange_lsp(program, args, &analyzer.version, &home, &product.id);
            } else {
                exchange_lsp(
                    tools.cli.path.as_ref().unwrap(),
                    &["lsp"],
                    &tools.cli.version,
                    &home,
                    &product.id,
                );
            }
        }
    }

    #[test]
    #[ignore = "requires Stable/Nightly packages and an isolated XDG_DATA_HOME"]
    fn native_editor_packages_install_and_remove_independently() {
        let packages = PathBuf::from(std::env::var_os("YOG_NATIVE_PACKAGE_DIR").unwrap());
        // Never install launchers into the developer's desktop. The caller must
        // supply a new, empty temporary data directory for this specific test.
        let data = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap());
        assert!(data.starts_with(std::env::temp_dir()));
        assert!(data.is_dir() && fs::read_dir(&data).unwrap().next().is_none());

        let temp = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(temp.path().join("home"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: temp.path().join("bin"),
        };
        let mut catalog = native_catalog();
        let tools = native_tools(&catalog);
        let stable_version = package_version(&packages.join("stable.deb"), false);
        let nightly_version = package_version(&packages.join("nightly.deb"), true);
        let deliveries = [
            (
                "yog.idle",
                stable_version.as_str(),
                "yog-idle",
                "stable.deb",
            ),
            (
                "yog.idle.nightly",
                nightly_version.as_str(),
                "yog-idle-nightly",
                "nightly.deb",
            ),
        ];
        let mut releases = BTreeMap::new();
        let mut changes = Vec::new();
        let mut expected = Vec::new();
        for (id, version, program, name) in deliveries {
            let product = catalog.products.iter_mut().find(|p| p.id == id).unwrap();
            assert_eq!(product.program, program);
            // Exercise the real deb extraction backend even on a headless test
            // host that has no system WebKitGTK. No online icon fetch in a test.
            product.icon = None;
            let Source::Github { assets, system, .. } = &mut product.source else {
                panic!("expected GitHub delivery");
            };
            *system = None;
            assets.insert(yog_ids::platform::host_tag(), ".deb".into());
            let package = packages.join(name);
            expected.push(reference_program(&package, id, program, temp.path()));
            releases.insert(
                (id.into(), version.into()),
                package_release(&ctx, id, version, &package),
            );
            changes.push(Change::Install {
                id: id.into(),
                version: version.into(),
            });
        }
        apply(
            &catalog,
            &plan(changes, releases),
            Mode::DownloadAllThenInstall,
            true,
            &ctx,
        )
        .unwrap();
        let inventory = Components::read(&home.components_file()).unwrap();
        for ((id, version, program, _), bytes) in deliveries.iter().zip(&expected) {
            let installed = inventory
                .installed
                .iter()
                .find(|item| item.id == *id)
                .unwrap();
            let executable = home.product_dir(id, version).join("usr/bin").join(program);
            assert_eq!(installed.version, *version);
            assert_eq!(installed.path, executable);
            assert_eq!(fs::read(&executable).unwrap(), *bytes);
            let desktop =
                fs::read_to_string(data.join("applications").join(format!("{id}.desktop")))
                    .unwrap();
            assert!(desktop.contains(executable.to_str().unwrap()));
        }
        if let Some(tools) = &tools {
            bind_native_profiles(&catalog, &ctx, &inventory, tools);
            for product in &inventory.installed {
                exchange_installed_lsp(&product.path, &product.id, &home, tools);
            }
        }
        let (nightly, version, _, _) = deliveries[1];
        let mut removal = plan(
            vec![Change::Remove {
                id: nightly.into(),
                version: version.into(),
            }],
            BTreeMap::new(),
        );
        removal.ownership = Some(OwnershipChange {
            product: nightly.into(),
            selection: None,
            external: Vec::new(),
        });
        apply(&catalog, &removal, Mode::default(), true, &ctx).unwrap();
        assert!(!home.product_dir(nightly, version).exists());
        assert!(!data.join("applications/yog.idle.nightly.desktop").exists());
        let inventory = Components::read(&home.components_file()).unwrap();
        assert_eq!(inventory.installed.len(), 1);
        assert_eq!(inventory.installed[0].id, "yog.idle");
        assert_eq!(fs::read(&inventory.installed[0].path).unwrap(), expected[0]);
        assert!(data.join("applications/yog.idle.desktop").exists());
        if let Some(tools) = tools {
            assert!(tools.cli.path.as_ref().unwrap().is_file());
            let receipt = fs::read_to_string(home.root().join("component-ownership.toml")).unwrap();
            assert!(receipt.contains("[selections.\"yog.idle\"]"));
            assert!(!receipt.contains("yog.idle.nightly"));
            exchange_installed_lsp(&inventory.installed[0].path, "yog.idle", &home, &tools);
        }
    }
}
