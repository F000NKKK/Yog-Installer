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
    let rustup = ctx.cargo_bin.join(platform::exe("rustup"));
    if rustup.is_file() {
        return Ok(rustup);
    }
    let host = platform::rustup_host().ok_or("Rust has no toolchain for this platform")?;
    let init = ctx.home.cache_dir().join(platform::exe("rustup-init"));
    crate::sources::download::download(
        &rustup_init_url(host),
        &init,
        None,
        ctx.cancel,
        &|_, _| {},
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&init, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    // Just rustup: the toolchain comes next, as its own step.
    run::tool(
        &init,
        &args(&["-y", "--default-toolchain", "none", "--profile", "minimal"]),
        ctx.cancel,
        &ctx.output(id),
    )?;
    let _ = std::fs::remove_file(&init);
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
    let mut a = args(&["target", "remove", "--toolchain", toolchain]);
    a.extend(targets.iter().cloned());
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

pub fn cargo_install(
    id: &str,
    name: &str,
    identity: Option<&crate::sources::catalog::CrateExecutable>,
    version: &str,
    toolchain: Option<&str>,
    ctx: &Context,
) -> Result<PathBuf, String> {
    let cargo = ctx.cargo_bin.join(platform::exe("cargo"));
    let bin = crate::machine::detect::cargo_install_bin(&crate::machine::detect::RealSystem);
    let root = bin.parent().ok_or("Cargo install root is missing")?;
    let mut args = cargo_install_args(name, version, toolchain);
    args.extend(["--root".to_owned(), root.to_string_lossy().into_owned()]);
    run::tool(&cargo, &args, ctx.cancel, &ctx.output(id))?;
    let executable = bin.join(platform::exe(identity.map_or(name, |e| &e.name)));
    if !executable.is_file() {
        return Err(format!("Cargo did not install {}", executable.display()));
    }
    if let Some(identity) = identity {
        use crate::machine::detect::System;
        let reported = crate::machine::detect::RealSystem.run(&executable, &["--version"]);
        let expected = format!("{}{version}", identity.version_prefix);
        if reported
            .as_deref()
            .and_then(|v| identity.version(v))
            .as_deref()
            != Some(version)
        {
            return Err(format!(
                "{} did not report the expected {expected}",
                executable.display()
            ));
        }
    }
    Ok(executable)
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
    fn cargo_install_uses_catalog_channel_not_system_default() {
        assert_eq!(
            super::cargo_install_args("yog-cli", "0.58.0", Some("1.100.0")),
            ["+1.100.0", "install", "--locked", "yog-cli@0.58.0"]
        );
    }
}
