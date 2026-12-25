//! Retire obsolete managed dependencies only after the new profile is active.
use crate::install::{self, Context, Item};
use crate::machine::{detect, platform};
use crate::plans::{engine, ownership::Ownership, progress::Event, selection::Change};
use crate::sources::catalog::{Catalog, Source};
use std::path::{Path, PathBuf};
use yog_home::components::Components;

pub(super) fn retire(
    catalog: &Catalog,
    changes: &[Change],
    ctx: &Context,
    offset: usize,
    total: usize,
) -> Result<(), String> {
    for (index, change) in changes.iter().enumerate() {
        ctx.cancel.check()?;
        let Change::Remove { id, version } = change else {
            return Err("Only managed component removals can retire.".into());
        };
        let item = engine::item(catalog, id)
            .filter(|item| matches!(item, Item::Component { .. }))
            .ok_or("Only managed component removals can retire.")?;
        let file = ctx.home.components_file();
        let mut receipts = Components::read(&file)?;
        let Some(receipt) = receipts
            .installed
            .iter()
            .find(|r| &r.id == id && &r.version == version)
        else {
            continue;
        };
        let mut inventory = detect::installed(catalog, &receipts, &detect::RealSystem);
        // Keep even stale managed receipts visible to conservative legacy claims.
        for receipt in &receipts.installed {
            if !inventory
                .iter()
                .any(|found| found.id == receipt.id && found.version == receipt.version)
            {
                inventory.push(detect::Found {
                    id: receipt.id.clone(),
                    version: receipt.version.clone(),
                    path: Some(receipt.path.clone()),
                    managed: true,
                });
            }
        }
        if Ownership::read(ctx.home)?.claimed(catalog, &inventory, id, version) {
            continue;
        }
        if !isolated_receipt(&item, version, &receipt.path, ctx) {
            continue;
        }
        ctx.sink.event(Event::Installing {
            component: id.clone(),
            index: offset + index + 1,
            of: total,
        });
        install::remove(
            &item,
            version,
            &receipt.path,
            catalog.rust_toolchain_for(id),
            ctx,
        )?;
        receipts.remove(id, version);
        receipts.write(&file)?;
        ctx.sink.event(Event::Removed {
            component: id.clone(),
        });
    }
    Ok(())
}

fn isolated_receipt(item: &Item, version: &str, path: &Path, ctx: &Context) -> bool {
    let root = ctx.home.component_dir(item.id(), version);
    let managed_root: PathBuf = match item.source() {
        Source::Crate { name, executable } if item.parallel_versions() => {
            if path
                != root
                    .join("bin")
                    .join(platform::exe(executable.as_ref().map_or(name, |e| &e.name)))
            {
                return false;
            }
            root
        }
        Source::Git { .. } | Source::Github { .. } if path == root => root,
        Source::Adoptium { major } => {
            let expected = if item.parallel_versions() {
                root
            } else {
                ctx.home.jdk_dir(*major, version)
            };
            if path != expected && path != expected.join("Contents/Home") {
                return false;
            }
            expected
        }
        Source::Zig if path == ctx.home.tool_dir("zig", version) => path.to_path_buf(),
        // Shared or global tool installations require an explicit operation.
        _ => return false,
    };
    // A forged receipt or redirected ancestor must never authorize removal.
    if !managed_root.starts_with(ctx.home.root()) {
        return false;
    }
    let Ok(relative) = managed_root.strip_prefix(ctx.home.root()) else {
        return false;
    };
    let Ok(home) = ctx.home.root().canonicalize() else {
        return false;
    };
    managed_root
        .canonicalize()
        .is_ok_and(|actual| actual == home.join(relative))
}
