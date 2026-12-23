//! What the Installer holds between commands: Yog's home, the catalog, the
//! newest releases last asked for, and the operation running (to cancel it).

use std::sync::{Arc, Mutex};
use substrate_lock::Locked;
use yog_home::Home;
use yog_installer_core::catalog::Catalog;
use yog_installer_core::channel_state::{ChannelSnapshot, ChannelState};
use yog_installer_core::detect::{self, Found, RealSystem};
use yog_installer_core::progress::Cancel;

pub struct AppState {
    /// Yog's home; why there's none (no home folder), shown by the window.
    home: Result<Home, String>,
    channel: ChannelState,
    /// What went wrong once (at start), kept through refreshes.
    pub notices: Mutex<Vec<String>>,
    /// The operation running, if one is.
    pub running: Mutex<Option<Cancel>>,
}

impl AppState {
    pub fn new() -> Self {
        let home = Home::locate();
        if let Ok(home) = &home {
            yog_installer_core::http::set_cache(home.cache_dir());
        }
        let catalog = home
            .as_ref()
            .map_or_else(|_| Catalog::built_in(), yog_installer_core::channel::cached);
        Self {
            home,
            notices: Mutex::new(Vec::new()),
            channel: ChannelState::new(catalog),
            running: Mutex::new(None),
        }
    }

    pub fn home(&self) -> Result<&Home, String> {
        self.home.as_ref().map_err(Clone::clone)
    }

    pub fn channel(&self) -> Arc<ChannelSnapshot> {
        self.channel.snapshot()
    }

    /// Detect with the same catalog as the caller's retained generation.
    pub fn installed(&self, catalog: &Catalog) -> Result<Vec<Found>, String> {
        Ok(detect::installed(
            catalog,
            &self.home()?.components()?,
            &RealSystem,
        ))
    }

    /// Asks the channel and every source again.
    pub fn refresh(&self) -> Result<(), String> {
        let home = self.home()?;
        self.channel.refresh(|| {
            let (catalog, problem) = yog_installer_core::channel::load(home);
            let mut latest = yog_installer_core::latest::fetch(&catalog);
            latest.problems.extend(problem);
            ChannelSnapshot { catalog, latest }
        });
        Ok(())
    }

    /// Starts an operation, unless one is running; its cancel.
    pub fn start(&self) -> Result<Cancel, String> {
        let mut running = self.running.locked();
        if running.is_some() {
            return Err("Another operation is running.".into());
        }
        let cancel = Cancel::default();
        *running = Some(cancel.clone());
        Ok(cancel)
    }

    pub fn finish(&self) {
        *self.running.locked() = None;
    }
}
