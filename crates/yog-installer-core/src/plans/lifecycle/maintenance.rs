//! Shared maintenance exclusion: the toolchain's auto-start acquires this
//! same per-product advisory lock before starting a supervisor. A crash
//! releases the kernel lock; the lock file itself is never deleted.
use std::fs::{File, OpenOptions};
use yog_home::Home;

pub(super) struct Lease(File);

impl Lease {
    pub(super) fn acquire(home: &Home, product: &str) -> Result<Self, String> {
        if product.is_empty()
            || product == "."
            || product == ".."
            || !product
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return Err("Invalid maintenance profile.".into());
        }
        let dir = home.root().join("maintenance").join(product);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let expected = home
            .root()
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join("maintenance")
            .join(product);
        if dir.canonicalize().map_err(|e| e.to_string())? != expected {
            return Err("Maintenance directory is not the selected profile directory.".into());
        }
        let path = dir.join("service.lock");
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err("Maintenance lock is not a regular file.".into());
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options.open(path).map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|e| format!("Profile {product} is busy: {e}"))?;
        Ok(Self(file))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Closing the handle also releases the kernel's advisory lock.
        let _ = self.0.unlock();
    }
}
