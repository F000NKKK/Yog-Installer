use crate::install::Context;
use crate::plans::progress::Event;
use crate::sources::catalog::{Component, Source};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use yog_home::components::Components;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(50);

pub(super) fn expected(home: &yog_home::Home, component: &Component, version: &str) -> PathBuf {
    let executable = component
        .lifecycle
        .as_ref()
        .map(|l| l.executable.as_str())
        .unwrap_or_default();
    home.component_dir(&component.id, version)
        .join("bin")
        .join(crate::platform::exe(executable))
}

pub(super) fn verify(
    home: &yog_home::Home,
    component: &Component,
    version: &str,
    receipts: &Components,
) -> Result<PathBuf, String> {
    let path = expected(home, component, version);
    let managed = receipts.installed.iter().any(|receipt| {
        receipt.id == component.id && receipt.version == version && receipt.path == path
    });
    let relative = path.strip_prefix(home.root()).map_err(|e| e.to_string())?;
    if !managed
        || !path.is_absolute()
        || !path.is_file()
        || path
            .symlink_metadata()
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        || path.canonicalize().map_err(|e| e.to_string())?
            != home
                .root()
                .canonicalize()
                .map_err(|e| e.to_string())?
                .join(relative)
    {
        return Err(format!(
            "{} {}: service control requires its exact managed isolated executable",
            component.id, version
        ));
    }
    Ok(path)
}

pub(super) fn invoke(
    ctx: &Context,
    component: &Component,
    version: &str,
    product: &str,
    phase: &str,
    args: &[String],
) -> Result<(), String> {
    let receipts = Components::read(&ctx.home.components_file())?;
    let program = verify(ctx.home, component, version, &receipts)?;
    let Source::Crate {
        executable: Some(identity),
        ..
    } = &component.source
    else {
        return Err("Invalid service executable identity.".into());
    };
    let mut command = scoped(&program, ctx.home.root(), product);
    // Verify the exact version before any lifecycle command; do not rely on
    // a receipt alone. Read only a bounded amount of output into a temp file.
    let output = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut version_check = scoped(&program, ctx.home.root(), product);
    version_check
        .arg("--version")
        .stdout(Stdio::from(output.try_clone().map_err(|e| e.to_string())?));
    wait(&mut version_check, "version verification", Some(&output))?;
    use std::io::{Read, Seek, SeekFrom};
    let mut read = output;
    if read.metadata().map_err(|e| e.to_string())?.len() > 4096 {
        return Err("service version verification: excessive output".into());
    }
    read.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut reported = String::new();
    read.take(4096)
        .read_to_string(&mut reported)
        .map_err(|e| e.to_string())?;
    if identity.version(&reported).as_deref() != Some(version) {
        return Err(format!(
            "{} {version}: service executable version verification failed",
            component.id
        ));
    }
    ctx.sink.event(Event::Output {
        component: component.id.clone(),
        line: format!("Service {phase}: {product} / {version}"),
    });
    command.args(args);
    wait(&mut command, phase, None)
        .map_err(|e| format!("{} {version}, profile {product}: {e}", component.id))
}

fn scoped(program: &Path, home: &Path, product: &str) -> std::process::Command {
    let mut command = substrate_process::command(program);
    command
        .env(yog_ids::env::HOME, home)
        .env("YOG_PRODUCT_ID", product)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Do not interrupt an intentional shutdown half-way on cancellation; the
/// installer checks cancellation before and after each bounded control call.
/// A timed-out control process is reaped, never a daemon found by process name.
fn wait(
    command: &mut std::process::Command,
    phase: &str,
    output: Option<&std::fs::File>,
) -> Result<(), String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("service {phase}: {e}"))?;
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    loop {
        if output.is_some_and(|f| f.metadata().is_ok_and(|metadata| metadata.len() > 4096)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("service version verification: excessive output".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("service {phase}: {status}")),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(e) => format!("service {phase}: {e}"),
                    _ => format!("service {phase}: timed out, outcome unknown"),
                });
            }
        }
    }
}
