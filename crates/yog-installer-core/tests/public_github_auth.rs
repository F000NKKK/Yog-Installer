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
        (Status::UnsupportedCli, "unsupportedCli"),
        (Status::Reauthenticate, "reauthenticate"),
        (Status::CheckFailed, "checkFailed"),
        (Status::StoreUnavailable, "storeUnavailable"),
        (Status::Unverified, "unverified"),
        (Status::Insecure, "insecure"),
    ] {
        assert_eq!(serde_json::to_value(status).unwrap(), expected);
    }
}

#[cfg(unix)]
#[test]
fn desktop_entrypoint_uses_real_fixture_gh_without_reading_user_secrets() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    if let Ok(expected) = std::env::var("YOG_AUTH_FIXTURE_CHILD") {
        let expected = match expected.as_str() {
            "connected" => Status::Connected,
            "insecure" => Status::Insecure,
            _ => panic!("unknown fixture status"),
        };
        assert_eq!(github_auth::status(), expected);
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let safe = home.join(".local/bin");
    let bundle = temp.path().join("appimage");
    let fake_bundle = bundle.join("usr/bin");
    fs::create_dir_all(&safe).unwrap();
    fs::create_dir_all(&fake_bundle).unwrap();
    let executable = |path: &std::path::Path, script: &str| {
        fs::write(path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    executable(&fake_bundle.join("gh"), "#!/bin/sh\nexit 99\n");
    executable(
        &safe.join("gh"),
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$YOG_AUTH_FIXTURE_COMMANDS"
case "$*" in
 '--version') printf 'gh version 2.46.0 (fixture)\n';;
 'auth status --hostname github.com')
   printf 'github.com\n  ✓ Logged in to github.com account fixture-user (%s)\n  - Active account: true\n  - Token: masked\n' "$YOG_AUTH_FIXTURE_STORE";;
 'auth token --hostname github.com --user fixture-user --secure-storage')
   test "$YOG_AUTH_FIXTURE_STORE" = keyring || exit 98
   printf 'fixture-token\n';;
 *) exit 97;;
esac
"#,
    );
    for (store, expected, path) in [
        (
            "keyring",
            "connected",
            std::env::join_paths([&fake_bundle, &safe]).unwrap(),
        ),
        (
            "keyring",
            "connected",
            std::env::join_paths([&fake_bundle]).unwrap(),
        ),
        (
            "hosts.yml",
            "insecure",
            std::env::join_paths([&fake_bundle, &safe]).unwrap(),
        ),
    ] {
        let log = temp.path().join("calls");
        fs::write(&log, "").unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "desktop_entrypoint_uses_real_fixture_gh_without_reading_user_secrets",
            ])
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_TOKEN")
            .env("HOME", &home)
            .env("APPDIR", &bundle)
            .env("PATH", path)
            .env("YOG_AUTH_FIXTURE_CHILD", expected)
            .env("YOG_AUTH_FIXTURE_STORE", store)
            .env("YOG_AUTH_FIXTURE_COMMANDS", &log)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "fixture child failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let calls = fs::read_to_string(&log).unwrap();
        assert!(calls.starts_with("--version\nauth status --hostname github.com\n"));
        assert_eq!(calls.contains("auth token"), store == "keyring");
        assert!(!calls.contains("--show-token"));
    }
}
