//! Catalogue-declared regular files that must exist in a healthy archive.

use std::{collections::BTreeSet, fs, path::Path};

pub fn valid_paths(paths: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    paths.iter().all(|path| {
        seen.insert(path.to_ascii_lowercase())
            && path.split('/').all(|segment| {
                let upper = segment.split('.').next().unwrap_or("").to_ascii_uppercase();
                !segment.is_empty()
                    && segment != "."
                    && segment != ".."
                    && !segment.ends_with('.')
                    && !matches!(upper.as_str(), "CON" | "NUL" | "PRN" | "AUX")
                    && !(upper.len() == 4
                        && (upper.starts_with("COM") || upper.starts_with("LPT"))
                        && upper.as_bytes()[3].is_ascii_digit())
                    && segment
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            })
    })
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reparse points include junctions and links to external directories.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

/// Verify regular files without following a link in any archive path component.
pub fn verify(root: Option<&Path>, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    if !valid_paths(paths) {
        return Err("Invalid required archive path".into());
    }
    let root = root.ok_or("Missing archive installation path")?;
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir() && !linked(&m)) {
        return Err("Missing or linked archive installation directory".into());
    }
    for path in paths {
        let segments: Vec<_> = path.split('/').collect();
        let mut current = root.to_path_buf();
        for (index, segment) in segments.iter().enumerate() {
            current.push(segment);
            if !fs::symlink_metadata(&current).is_ok_and(|m| {
                !linked(&m)
                    && if index + 1 == segments.len() {
                        m.is_file()
                    } else {
                        m.is_dir()
                    }
            }) {
                return Err(format!("Missing or unsafe required archive file: {path}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::Catalog,
        detect::Found,
        install,
        ownership::Ownership,
        plans::{
            engine, overview,
            selection::{Change, Selection},
            versioned::Planning,
        },
        releases::{Asset, Release},
    };
    use std::{collections::BTreeMap, io::Write};
    const FIXTURE: &str = r#"
[[group]]
id = "sdk"
name = "SDK"

[[product]]
id = "editor"
name = "Editor"
description = ""
workloads = []
program = "editor"
source = { kind = "crate", name = "editor" }

[[component]]
id = "example.sdk"
name = "Custom SDK"
description = ""
group = "sdk"
parallel_versions = true
archive_required_files = ["lib/api.jar"]
source = { kind = "github", repo = "owner/repo", assets = { "linux-x86_64" = "kit.zip", "linux-aarch64" = "kit.zip", "windows-x86_64" = "kit.zip", "macos-x86_64" = "kit.zip", "macos-aarch64" = "kit.zip" } }
"#;

    #[test]
    fn catalog_rejects_traversal_non_archive_and_non_github_sources() {
        assert!(Catalog::parse(FIXTURE).is_ok());
        for path in [
            "../secret",
            "/etc/passwd",
            "C:/file",
            "dir/../foo",
            "a//b",
            "foo.",
            "AUX.txt",
            "foo:bar",
            "CON",
            "dir\\\\api",
        ] {
            let text = FIXTURE.replace("lib/api.jar", path);
            assert!(Catalog::parse(&text).is_err(), "{path}");
        }
        let non_archive = FIXTURE.replace("kit.zip", "kit.exe");
        assert!(Catalog::parse(&non_archive).is_err());
        let git = FIXTURE.replace("kind = \"github\"", "kind = \"git\"");
        assert!(Catalog::parse(&git).is_err());
        assert!(
            Catalog::parse(&git.replace("archive_required_files = [\"lib/api.jar\"]", "")).is_ok()
        );
    }

    fn release(version: &str) -> Release {
        let mut release = Release::bare(version);
        release.assets.push(Asset {
            name: "kit.zip".into(),
            url: "https://example.invalid/kit.zip".into(),
            size: 12,
            sha256: None,
        });
        release
    }

    #[test]
    fn legacy_receipt_stays_visible_and_repair_or_upgrade_is_explicit() {
        let catalog = Catalog::parse(FIXTURE).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let found = Found {
            id: "example.sdk".into(),
            version: "1.0.0".into(),
            managed: true,
            path: Some(dir.path().into()),
        };
        let inventory = [found];
        let newest = BTreeMap::from([
            ("editor".into(), Release::bare("1.0.0")),
            ("example.sdk".into(), release("1.1.0")),
        ]);
        let parallel = BTreeMap::from([("example.sdk".into(), vec![release("1.1.0")])]);
        let ownership = Ownership::default();
        let planning = Planning {
            catalog: &catalog,
            installed: &inventory,
            newest: &newest,
            parallel: &parallel,
            ownership: &ownership,
        };
        let selection = Selection {
            checked: ["example.sdk".into()].into(),
            versions: [("example.sdk".into(), ["1.0.0".into()].into())].into(),
            ..Selection::default()
        };
        let plan = planning.build("editor", &selection).unwrap();
        assert_eq!(
            plan.profile_instances.as_ref().unwrap()["example.sdk"],
            selection.versions["example.sdk"]
        );
        assert!(
            overview::conflicts(&catalog, &plan, &inventory)
                .unwrap_err()
                .contains("Repair or choose an available version")
        );
        assert!(
            !plan
                .changes
                .iter()
                .any(|c| matches!(c, Change::Remove { .. }))
        );
        let rows = overview::components(&catalog, &inventory, &newest, &parallel);
        assert!(rows[0].versions.iter().any(|v| v.version == "1.0.0"
            && v.installed
            && !v.published
            && v.archive_issue.is_some()));
        let parallel = BTreeMap::from([(
            "example.sdk".into(),
            vec![release("1.1.0"), release("1.0.0")],
        )]);
        let planning = Planning {
            parallel: &parallel,
            ..planning
        };
        let repair = planning.build("editor", &selection).unwrap();
        assert!(repair.archive_issues.is_empty());
        assert!(repair.changes.iter().any(|c| matches!(c, Change::Install { id, version } if id == "example.sdk" && version == "1.0.0")));
        fs::create_dir(dir.path().join("lib")).unwrap();
        fs::write(dir.path().join("lib/api.jar"), b"jar").unwrap();
        let healthy = planning.build("editor", &selection).unwrap();
        assert!(!healthy.changes.iter().any(|c| c.id() == "example.sdk"));
        let rows = overview::components(&catalog, &inventory, &newest, &parallel);
        assert!(
            rows[0]
                .versions
                .iter()
                .any(|v| v.version == "1.0.0" && v.archive_issue.is_none())
        );
    }

    #[test]
    fn invalid_download_does_not_replace_existing_archive() {
        let catalog = Catalog::parse(FIXTURE).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(dir.path().join("home"));
        let cancel = crate::plans::progress::Cancel::default();
        let sink = |_event| {};
        let context = install::Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: dir.path().into(),
        };
        let item = engine::item(&catalog, "example.sdk").unwrap();
        let release = release("1.0.0");
        let archive = dir.path().join("fixture.zip");
        let write_zip = |name: &str, data: &[u8]| {
            let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
            writer.finish().unwrap();
        };
        write_zip("kit/lib/api.jar", b"good");
        let path = install::install(&item, &release, Some(&archive), None, &context).unwrap();
        assert_eq!(fs::read(path.join("lib/api.jar")).unwrap(), b"good");
        write_zip("kit/readme.txt", b"bad");
        assert!(
            install::install(&item, &release, Some(&archive), None, &context)
                .unwrap_err()
                .contains("lib/api.jar")
        );
        assert_eq!(fs::read(path.join("lib/api.jar")).unwrap(), b"good");
    }
    #[cfg(unix)]
    #[test]
    fn required_files_cannot_be_links_or_under_linked_directories() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("lib")).unwrap();
        assert!(verify(Some(dir.path()), &["lib/secret".into()]).is_err());
        fs::remove_file(dir.path().join("lib")).unwrap();
        fs::create_dir(dir.path().join("lib")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("lib/secret"))
            .unwrap();
        assert!(verify(Some(dir.path()), &["lib/secret".into()]).is_err());
    }
}
