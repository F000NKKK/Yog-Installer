//! Where the OS lists what can be started: a Linux desktop entry, a link in
//! macOS's ~/Applications. (Windows' setups make their own shortcuts.)

use std::path::{Path, PathBuf};

/// A macOS application bundle's extension.
pub const APP_EXT: &str = "app";
/// Where macOS keeps a user's applications, under the home folder.
const MAC_APPLICATIONS: &str = "Applications";
/// What a product's icon is kept as, beside it.
pub const ICON_FILE: &str = "icon.png";
/// Where Linux desktops look for a user's launcher entries.
const LINUX_APPLICATIONS: &str = "applications";

/// The Linux launcher entry named `id`.
fn desktop_entry(id: &str) -> Option<PathBuf> {
    cfg!(target_os = "linux").then(|| {
        Some(
            dirs::data_dir()?
                .join(LINUX_APPLICATIONS)
                .join(format!("{id}.desktop")),
        )
    })?
}

/// Lists `program` as `name` among the desktop's applications (Linux), with `icon` (a PNG).
pub fn add(
    id: &str,
    name: &str,
    comment: &str,
    program: &Path,
    icon: Option<&Path>,
) -> Result<(), String> {
    let Some(entry) = desktop_entry(id) else {
        return Ok(());
    };
    if let Some(dir) = entry.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let icon = icon
        .map(|i| format!("Icon={}\n", i.display()))
        .unwrap_or_default();
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={comment}\nExec=\"{}\" %U\n{icon}Terminal=false\nCategories=Development;\n",
        program.display()
    );
    std::fs::write(&entry, text).map_err(|e| format!("{}: {e}", entry.display()))?;
    refresh(dir_of(&entry));
    Ok(())
}

/// The folder an entry is in.
fn dir_of(entry: &Path) -> &Path {
    entry.parent().unwrap_or(entry)
}

/// The tools desktops read their entries' cache again with: the entries'
/// database, KDE's (Plasma 6, Plasma 5). Without it a desktop may start an
/// entry's old program — one an update removed.
const REFRESH: [(&str, &[&str]); 3] = [
    ("update-desktop-database", &[]),
    ("kbuildsycoca6", &[]),
    ("kbuildsycoca5", &[]),
];

/// The desktop's caches of entries read again from `dir`; the tools this
/// desktop hasn't got are passed over.
fn refresh(dir: &Path) {
    for (tool, args) in REFRESH {
        let mut cmd = std::process::Command::new(tool);
        cmd.args(args);
        if tool == REFRESH[0].0 {
            cmd.arg(dir);
        }
        let _ = cmd
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

pub fn remove(id: &str) {
    if let Some(entry) = desktop_entry(id) {
        let _ = std::fs::remove_file(&entry);
        refresh(dir_of(&entry));
    }
}

/// `app`'s link in ~/Applications, when it's a macOS application.
fn application_link(app: &Path) -> Option<PathBuf> {
    (app.extension()? == APP_EXT).then(|| {
        Some(
            dirs::home_dir()?
                .join(MAC_APPLICATIONS)
                .join(app.file_name()?),
        )
    })?
}

/// Links the macOS application `app` into ~/Applications.
#[cfg(unix)]
pub fn link_application(app: &Path) -> Result<(), String> {
    if let Some(link) = application_link(app) {
        let _ = std::fs::remove_file(&link);
        if let Some(dir) = link.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::os::unix::fs::symlink(app, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn link_application(_app: &Path) -> Result<(), String> {
    Ok(())
}

pub fn unlink_application(app: &Path) {
    if let Some(link) = application_link(app) {
        let _ = std::fs::remove_file(link);
    }
}
