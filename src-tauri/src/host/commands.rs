//! The Installer's commands — the window calls them as `installer.installer.<command>`.

use substrate_host_contract::commands::Domain;

pub const INSTALLER: Domain = Domain {
    key: "installer",
    plugin: "yog-installer",
    commands: &[
        "snapshot",
        "github_auth_status",
        "selection_of",
        "plan",
        "apply",
        "uninstall",
        "repair",
        "update_apt",
        "resume",
        "forget_pending",
        "cancel",
        "pause",
        "launch",
        "self_update",
    ],
};

/// Every domain.
pub const ALL: &[&Domain] = &[&INSTALLER];
