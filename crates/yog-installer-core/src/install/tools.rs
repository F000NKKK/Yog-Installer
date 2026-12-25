//! What's installed through rustup and cargo: the Rust toolchain, its
//! targets, `cargo install`ed tools. rustup itself is fetched when missing.

use super::{Context, run};
use crate::machine::platform;
use std::path::PathBuf;

/// rustup-init for a host triple.
fn rustup_init_url(host: &str) -> String {
    format!(
        "https://static.rust-lang.org/rustup/dist/{host}/{}",
        platform::exe("rustup-init")
    )
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

/// rustup, installed first when the machine has none.
fn rustup(id: &str, ctx: &Context) -> Result<PathBuf, String> {
    rustup_with_download(id, ctx, |url, destination| {
        crate::sources::download::download(url, destination, None, ctx.cancel, &|_, _| {})
    })
}

fn rustup_with_download(
    id: &str,
    ctx: &Context,
    download: impl FnOnce(&str, &std::path::Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let rustup = ctx.cargo_bin.join(platform::exe("rustup"));
    if rustup.is_file() {
        return Ok(rustup);
    }
    let host = platform::rustup_host().ok_or("Rust has no toolchain for this platform")?;
    let init = ctx.home.cache_dir().join(platform::exe("rustup-init"));
    download(&rustup_init_url(host), &init)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&init, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    // Just rustup: the toolchain comes next, as its own step.
    run::tool(
        &init,
        &args(&[
            "-y",
            "--default-toolchain",
            "none",
            "--profile",
            "minimal",
            "--no-modify-path",
        ]),
        ctx.cancel,
        &ctx.output(id),
    )?;
    let _ = std::fs::remove_file(&init);
    if !rustup.is_file() || !ctx.cargo_bin.join(platform::exe("cargo")).is_file() {
        return Err(
            "Rustup bootstrap did not install rustup and cargo in the selected Cargo home.".into(),
        );
    }
    Ok(rustup)
}

pub fn toolchain(id: &str, toolchain: &str, ctx: &Context) -> Result<PathBuf, String> {
    let rustup = rustup(id, ctx)?;
    run::tool(
        &rustup,
        &args(&["toolchain", "install", toolchain, "--profile", "minimal"]),
        ctx.cancel,
        &ctx.output(id),
    )?;
    Ok(ctx.cargo_bin.clone())
}

pub fn toolchain_uninstall(id: &str, toolchain: &str, ctx: &Context) -> Result<(), String> {
    run::tool(
        &rustup(id, ctx)?,
        &args(&["toolchain", "uninstall", toolchain]),
        ctx.cancel,
        &ctx.output(id),
    )
}

pub fn component(
    id: &str,
    toolchain: &str,
    component: &str,
    ctx: &Context,
) -> Result<PathBuf, String> {
    run::tool(
        &rustup(id, ctx)?,
        &args(&["component", "add", "--toolchain", toolchain, component]),
        ctx.cancel,
        &ctx.output(id),
    )?;
    Ok(ctx.cargo_bin.clone())
}

pub fn component_remove(
    id: &str,
    toolchain: &str,
    component: &str,
    ctx: &Context,
) -> Result<(), String> {
    run::tool(
        &rustup(id, ctx)?,
        &args(&["component", "remove", "--toolchain", toolchain, component]),
        ctx.cancel,
        &ctx.output(id),
    )
}

pub fn targets(
    id: &str,
    toolchain: &str,
    targets: &[String],
    ctx: &Context,
) -> Result<PathBuf, String> {
    let mut a = args(&["target", "add", "--toolchain", toolchain]);
    a.extend(targets.iter().cloned());
    run::tool(&rustup(id, ctx)?, &a, ctx.cancel, &ctx.output(id))?;
    Ok(ctx.cargo_bin.clone())
}

pub fn targets_remove(
    id: &str,
    toolchain: &str,
    targets: &[String],
    ctx: &Context,
) -> Result<(), String> {
    let additional = targets
        .iter()
        .filter(|target| Some(target.as_str()) != platform::rustup_host());
    let mut a = args(&["target", "remove", "--toolchain", toolchain]);
    a.extend(additional.cloned());
    if a.len() == 4 {
        return Ok(());
    }
    run::tool(&rustup(id, ctx)?, &a, ctx.cancel, &ctx.output(id))
}

fn cargo_install_args(name: &str, version: &str, toolchain: Option<&str>) -> Vec<String> {
    let mut command = toolchain
        .map(|channel| format!("+{channel}"))
        .into_iter()
        .collect::<Vec<_>>();
    command.extend(args(&["install", "--locked", &format!("{name}@{version}")]));
    command
}

/// A Cargo invocation with an explicit destination root and executable identity.
struct CargoInstall<'a> {
    item_id: &'a str,
    executable: &'a str,
    identity: Option<&'a crate::sources::catalog::CrateExecutable>,
    version: &'a str,
    command: Vec<String>,
    ctx: &'a Context<'a>,
}

impl CargoInstall<'_> {
    fn at(&self, root: &std::path::Path) -> Result<PathBuf, String> {
        let cargo = self.ctx.cargo_bin.join(platform::exe("cargo"));
        let mut args = self.command.clone();
        args.extend(["--root".to_owned(), root.to_string_lossy().into_owned()]);
        run::tool(
            &cargo,
            &args,
            self.ctx.cancel,
            &self.ctx.output(self.item_id),
        )?;
        let executable = root.join("bin").join(platform::exe(self.executable));
        if !executable.is_file() {
            return Err(format!("Cargo did not install {}", executable.display()));
        }
        if let Some(identity) = self.identity {
            use crate::machine::detect::System;
            let reported = crate::machine::detect::RealSystem.run(&executable, &["--version"]);
            let expected = format!(
                "{}{version}",
                identity.version_prefix,
                version = self.version
            );
            if reported
                .as_deref()
                .and_then(|v| identity.version(v))
                .as_deref()
                != Some(self.version)
            {
                return Err(format!(
                    "{} did not report the expected {expected}",
                    executable.display()
                ));
            }
        }
        Ok(executable)
    }

    fn isolated(&self, destination: &std::path::Path) -> Result<PathBuf, String> {
        let parent = destination
            .parent()
            .ok_or("Cargo install root is missing")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        self.at(staging.path())?;
        self.ctx.cancel.check()?;
        super::files::replace_dir(staging.path(), destination)?;
        Ok(destination.join("bin").join(platform::exe(self.executable)))
    }
}

pub fn cargo_install(
    item: &super::Item<'_>,
    version: &str,
    toolchain: Option<&str>,
    ctx: &Context,
) -> Result<PathBuf, String> {
    let crate::sources::catalog::Source::Crate { name, executable } = item.source() else {
        return Err("Invalid Cargo component source.".into());
    };
    let install = CargoInstall {
        item_id: item.id(),
        executable: executable.as_ref().map_or(name, |e| &e.name),
        identity: executable.as_ref(),
        version,
        command: cargo_install_args(name, version, toolchain),
        ctx,
    };
    if item.parallel_versions() {
        return install.isolated(&ctx.home.component_dir(item.id(), version));
    }
    let bin = crate::machine::detect::cargo_install_bin(&crate::machine::detect::RealSystem);
    let root = bin.parent().ok_or("Cargo install root is missing")?;
    install.at(root)
}

pub fn cargo_uninstall(
    id: &str,
    name: &str,
    toolchain: Option<&str>,
    path: &std::path::Path,
    ctx: &Context,
) -> Result<(), String> {
    let cargo = ctx.cargo_bin.join(platform::exe("cargo"));
    let mut command = toolchain
        .map(|channel| format!("+{channel}"))
        .into_iter()
        .collect::<Vec<_>>();
    command.extend(args(&["uninstall", name]));
    let bin = path
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "bin"))
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| {
            crate::machine::detect::cargo_install_bin(&crate::machine::detect::RealSystem)
        });
    let root = bin.parent().ok_or("Cargo install root is missing")?;
    command.extend(["--root".to_owned(), root.to_string_lossy().into_owned()]);
    run::tool(&cargo, &command, ctx.cancel, &ctx.output(id))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cargo_installs_two_local_executable_versions_without_overwriting_either() {
        use super::*;
        use crate::machine::detect::{RealSystem, System};
        use crate::plans::progress::{Cancel, Event};
        use crate::sources::catalog::CrateExecutable;
        let dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(dir.path().join("home"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: std::path::Path::new(env!("CARGO"))
                .parent()
                .unwrap()
                .to_path_buf(),
        };
        let identity = CrateExecutable {
            name: "example-tool".into(),
            version_prefix: "example-tool ".into(),
        };
        let local = |version: &str| {
            let source = dir.path().join(version);
            std::fs::create_dir_all(source.join("src")).unwrap();
            std::fs::write(source.join("Cargo.toml"), format!("[package]\nname = \"example-tool\"\nversion = \"{version}\"\nedition = \"2024\"\n")).unwrap();
            std::fs::write(
                source.join("src/main.rs"),
                "fn main() { println!(\"example-tool {}\", env!(\"CARGO_PKG_VERSION\")); }",
            )
            .unwrap();
            source
        };
        let install = |source: &std::path::Path, version: &str| {
            CargoInstall {
                item_id: "example",
                executable: &identity.name,
                identity: Some(&identity),
                version,
                command: vec![
                    "install".into(),
                    "--offline".into(),
                    "--path".into(),
                    source.to_string_lossy().into_owned(),
                    "--target-dir".into(),
                    source.join("target").to_string_lossy().into_owned(),
                ],
                ctx: &ctx,
            }
            .isolated(&home.component_dir("example", version))
        };
        let old_source = local("1.0.0");
        let new_source = local("2.0.0");
        let old = install(&old_source, "1.0.0").unwrap();
        let new = install(&new_source, "2.0.0").unwrap();
        assert_eq!(
            identity
                .version(&RealSystem.run(&old, &["--version"]).unwrap())
                .as_deref(),
            Some("1.0.0")
        );
        assert_eq!(
            identity
                .version(&RealSystem.run(&new, &["--version"]).unwrap())
                .as_deref(),
            Some("2.0.0")
        );
        assert!(install(&old_source, "2.0.0").is_err());
        assert_eq!(
            identity
                .version(&RealSystem.run(&new, &["--version"]).unwrap())
                .as_deref(),
            Some("2.0.0")
        );
        let source = crate::sources::catalog::Source::Crate {
            name: "example-tool".into(),
            executable: Some(identity.clone()),
        };
        let item = super::super::Item::Component {
            id: "example",
            source: &source,
            parallel_versions: true,
            archive_required_files: &[],
        };
        super::super::remove(&item, "1.0.0", &old, None, &ctx).unwrap();
        assert!(!old.exists());
        assert!(new.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn missing_rust_bootstraps_absolute_tools_before_installing_exact_channel() {
        use super::*;
        use crate::plans::progress::{Cancel, Event};
        let dir = tempfile::tempdir().unwrap();
        let home = yog_home::Home::at(dir.path().join("home"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let bin = dir.path().join("cargo/bin");
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: bin.clone(),
        };
        assert!(!bin.exists());
        let installed = rustup_with_download("rust", &ctx, |url, init| {
            assert_eq!(url, rustup_init_url(platform::rustup_host().unwrap()));
            std::fs::create_dir_all(init.parent().unwrap()).unwrap();
            let script = format!(
                r#"#!/bin/sh
mkdir -p '{}'
printf '%s\n' "$*" > '{}/bootstrap'
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s/calls"\n' '{}' > '{}/rustup'
printf '#!/bin/sh\nexit 0\n' > '{}/cargo'
chmod +x '{}/rustup' '{}/cargo'
"#,
                bin.display(),
                bin.display(),
                bin.display(),
                bin.display(),
                bin.display(),
                bin.display(),
                bin.display()
            );
            std::fs::write(init, script).map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(installed, bin.join("rustup"));
        assert_eq!(
            std::fs::read_to_string(bin.join("bootstrap"))
                .unwrap()
                .trim(),
            "-y --default-toolchain none --profile minimal --no-modify-path"
        );
        toolchain("rust", "1.100.0", &ctx).unwrap();
        assert_eq!(
            std::fs::read_to_string(bin.join("calls")).unwrap().trim(),
            "toolchain install 1.100.0 --profile minimal"
        );
    }

    #[test]
    #[ignore = "downloads Rust into an explicitly isolated, empty Cargo/Rustup home"]
    fn fresh_machine_bootstraps_rust_and_installs_a_cargo_tool_without_path() {
        use super::*;
        use crate::plans::progress::{Cancel, Event};
        let root = PathBuf::from(std::env::var_os("YOG_RUSTUP_TEST_ROOT").expect("isolated root"));
        assert!(root.starts_with(std::env::temp_dir()));
        let cargo = root.join("cargo");
        assert_eq!(
            std::env::var_os("CARGO_HOME"),
            Some(cargo.clone().into_os_string())
        );
        assert_eq!(
            std::env::var_os("RUSTUP_HOME"),
            Some(root.join("rustup").into_os_string())
        );
        assert!(!cargo.join("bin").join(platform::exe("rustup")).exists());
        assert!(
            !std::process::Command::new("rustc")
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        );
        let home = yog_home::Home::at(root.join("installer"));
        let cancel = Cancel::default();
        let sink = |_: Event| {};
        let ctx = Context {
            home: &home,
            cancel: &cancel,
            sink: &sink,
            cargo_bin: cargo.join("bin"),
        };
        toolchain("rust.toolchain", "1.100.0", &ctx).unwrap();
        let source = root.join("example");
        std::fs::create_dir_all(source.join("src")).unwrap();
        std::fs::write(
            source.join("Cargo.toml"),
            r#"[package]
name = "example-tool"
version = "1.0.0"
edition = "2024"
"#,
        )
        .unwrap();
        std::fs::write(
            source.join("src/main.rs"),
            r#"fn main() { println!("example-tool 1.0.0"); }"#,
        )
        .unwrap();
        let tool = CargoInstall {
            item_id: "example",
            executable: "example-tool",
            identity: None,
            version: "1.0.0",
            command: vec![
                "+1.100.0".into(),
                "install".into(),
                "--offline".into(),
                "--path".into(),
                source.to_string_lossy().into_owned(),
                "--target-dir".into(),
                source.join("target").to_string_lossy().into_owned(),
            ],
            ctx: &ctx,
        }
        .isolated(&home.component_dir("example", "1.0.0"))
        .unwrap();
        let output = std::process::Command::new(tool).output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "example-tool 1.0.0"
        );
    }

    #[test]
    fn cargo_install_uses_catalog_channel_not_system_default() {
        assert_eq!(
            super::cargo_install_args("yog-cli", "0.58.0", Some("1.100.0")),
            ["+1.100.0", "install", "--locked", "yog-cli@0.58.0"]
        );
    }
}
