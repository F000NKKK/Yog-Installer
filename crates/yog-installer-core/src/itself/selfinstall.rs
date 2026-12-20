//! Yog Installer putting itself in its place, as Visual Studio Installer
//! does: started from anywhere (a download), it copies itself where it
//! lives — Yog's home on Linux (with a desktop entry), ~/Applications on
//! macOS; Windows' setup already put it there — records itself in
//! `components.ydata`, and is started again from there. Its updates replace
//! that copy (`selfupdate`).

use crate::install::launcher::{self, APP_EXT};
use crate::sources::http::hex;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use yog_home::Home;
use yog_home::components::id::INSTALLER;
use yog_home::components::{Components, Installed};

/// The variable an AppImage is told its own path in.
pub const APPIMAGE_ENV: &str = "APPIMAGE";
/// The installed AppImage's extension.
const APPIMAGE_EXT: &str = "AppImage";
/// What macOS copies an application bundle with.
const DITTO: &str = "ditto";
/// What the desktop entry says it is.
const COMMENT: &str =
    "Installs and updates Yog IDLE, the Yog CLI, the loader SDK, JDKs and the Rust toolchain.";

/// Where the running Installer is now.
pub enum Placed {
    /// In its place.
    Here,
    /// Copied into its place: start that one and quit.
    Moved(PathBuf),
}

/// Puts the running Installer (`name`, `program`, at `version`, its `icon` a PNG) in its place.
pub fn ensure(
    home: &Home,
    name: &str,
    program: &str,
    version: &str,
    icon: &[u8],
) -> Result<Placed, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(app) = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|x| x == APP_EXT))
    {
        return place_app(home, app, version);
    }
    let Some(image) = std::env::var_os(APPIMAGE_ENV).map(PathBuf::from) else {
        // Windows (its setup chose the place), or a program not packaged at all.
        record(home, version, exe)?;
        return Ok(Placed::Here);
    };
    let dest = home
        .installer_dir()
        .join(format!("{program}.{APPIMAGE_EXT}"));
    let moved = image != dest;
    if moved {
        std::fs::create_dir_all(home.installer_dir()).map_err(|e| e.to_string())?;
        let staged = dest.with_extension("new");
        std::fs::copy(&image, &staged).map_err(|e| format!("{}: {e}", staged.display()))?;
        crate::install::make_executable(&staged)?;
        std::fs::rename(&staged, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    let icon_file = install_icon(&home.installer_dir(), icon)?;
    launcher::add(INSTALLER, name, COMMENT, &dest, Some(&icon_file))?;
    record(home, version, dest.clone())?;
    Ok(if moved {
        Placed::Moved(dest)
    } else {
        Placed::Here
    })
}

/// Use a new path when the logo changes (including the move away from
/// the old icon.png). Desktops can cache old or missing icons by path.
fn install_icon(dir: &Path, icon: &[u8]) -> Result<PathBuf, String> {
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let hash = hex(&Sha256::digest(icon));
    let path = dir.join(format!("yog-installer-{hash}.png"));
    if std::fs::read(&path).is_ok_and(|existing| existing == icon) {
        return Ok(path);
    }

    // Publish the whole PNG before letting the desktop entry refer to it.
    let write = || -> std::io::Result<()> {
        let mut staged = tempfile::NamedTempFile::new_in(&dir)?;
        staged.write_all(icon)?;
        staged.persist(&path).map_err(|e| e.error)?;
        Ok(())
    };
    write().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// macOS: the bundle, copied into ~/Applications.
fn place_app(home: &Home, app: &Path, version: &str) -> Result<Placed, String> {
    let dir = dirs::home_dir()
        .ok_or("no home folder")?
        .join("Applications");
    let dest = dir.join(app.file_name().ok_or("the .app has no name")?);
    if app == dest {
        record(home, version, dest)?;
        return Ok(Placed::Here);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dest);
    let status = substrate_process::command(DITTO)
        .arg(app)
        .arg(&dest)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "copying {} into {}: {status}",
            app.display(),
            dir.display()
        ));
    }
    record(home, version, dest.clone())?;
    Ok(Placed::Moved(dest))
}

/// Records the Installer at `path` in `components.ydata` (for Yog IDLE's Tools menu).
fn record(home: &Home, version: &str, path: PathBuf) -> Result<(), String> {
    let file = home.components_file();
    let mut components = Components::read(&file)?;
    components.installed.retain(|c| c.id != INSTALLER);
    components.put(Installed {
        id: INSTALLER.into(),
        version: version.into(),
        path,
    });
    components.write(&file)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn installed_appimage_repairs_its_launcher() {
        const CHILD: &str = "YOG_INSTALLER_ICON_TEST_DATA";
        const ICON: &[u8] = include_bytes!("../../../../src-tauri/icons/128x128@2x.png");

        // Child-process environment isolates this test from the running user's desktop
        // and from other tests without mutating environment variables in this process.
        let Some(data) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "itself::selfinstall::tests::installed_appimage_repairs_its_launcher",
                ])
                .env(CHILD, root.join("data"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("HOME", root)
                .env("PATH", "")
                .env(APPIMAGE_ENV, root.join("installer/yog-installer.AppImage"))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };

        let home = Home::at(data.parent().unwrap().to_path_buf());
        let installed = home.installer_dir().join("yog-installer.AppImage");
        let legacy_icon = home.installer_dir().join("icon.png");
        let applications = data.join("applications");
        let entry = applications.join("yog.installer.desktop");
        let other_entry = applications.join("another-app.desktop");
        fs::create_dir_all(&applications).unwrap();
        fs::create_dir_all(home.installer_dir()).unwrap();
        fs::write(&installed, b"existing AppImage").unwrap();
        fs::write(&entry, format!("Icon={}\n", legacy_icon.display())).unwrap();
        fs::write(&other_entry, "another app").unwrap();

        let repair = || {
            assert!(matches!(
                ensure(&home, "Yog Installer", "yog-installer", "1.6.0", ICON).unwrap(),
                Placed::Here
            ));
        };
        repair();

        let text = fs::read_to_string(&entry).unwrap();
        let icon = PathBuf::from(
            text.lines()
                .find_map(|line| line.strip_prefix("Icon="))
                .unwrap(),
        );
        assert_ne!(icon, legacy_icon);
        assert!(icon.is_absolute());
        assert_eq!(fs::read(&icon).unwrap(), ICON);
        assert!(text.contains(&format!("Exec=\"{}\" %U", installed.display())));
        assert_eq!(fs::read(&installed).unwrap(), b"existing AppImage");
        assert_eq!(fs::read_to_string(&other_entry).unwrap(), "another app");

        fs::write(&icon, b"truncated").unwrap();
        repair();
        assert_eq!(fs::read(&icon).unwrap(), ICON);
        assert_eq!(fs::read_to_string(&entry).unwrap(), text);
    }
}
