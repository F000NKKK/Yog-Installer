//! The desktop host imports and serializes only the credential status.
use yog_installer_core::github_auth::{self, Status};

#[test]
fn desktop_host_can_read_only_the_public_non_secret_status_contract() {
    let _refresh: fn() -> Status = github_auth::status;
    for (status, expected) in [
        (Status::Environment, "environment"),
        (Status::Connected, "connected"),
        (Status::Anonymous, "anonymous"),
        (Status::CliMissing, "cliMissing"),
        (Status::Unverified, "unverified"),
        (Status::Insecure, "insecure"),
    ] {
        assert_eq!(serde_json::to_value(status).unwrap(), expected);
    }
}
