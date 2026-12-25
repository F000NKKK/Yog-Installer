use super::*;

fn reply(success: bool, stdout: impl Into<Vec<u8>>) -> Reply {
    Reply {
        success,
        stdout: stdout.into(),
        stderr: Vec::new(),
    }
}

fn report(source: &str, state: &str, error: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"hosts":{"github.com":[{"active":true,"host":"github.com","login":"fixture-user","state":state,"tokenSource":source,"error":error}]}})).unwrap()
}

#[test]
fn modern_only_reads_verified_active_keyring_without_refresh() {
    let mut calls = vec![];
    let (status, token) = resolve_with(None, |args| {
        calls.push(args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        match args {
            ["--version"] => Ok(reply(true, b"gh version 2.103.0".to_vec())),
            MODERN_STATUS => Ok(reply(true, report("keyring", "success", ""))),
            _ => Ok(reply(true, b"fixture-token\n".to_vec())),
        }
    });
    assert_eq!(status, Status::Connected);
    assert!(token.is_some());
    assert_eq!(calls[1], MODERN_STATUS);
    assert_eq!(
        calls[2],
        [
            "auth",
            "token",
            "--hostname",
            HOST,
            "--user",
            "fixture-user",
            "--secure-storage",
            "--no-refresh"
        ]
    );
    for source in [
        "hosts.yml",
        "/home/example/.config/gh/hosts.yml",
        "GH_TOKEN",
        "unknown",
    ] {
        let (status, token) = resolve_with(None, |args| {
            if args == ["--version"] {
                return Ok(reply(true, b"gh version 2.108.0".to_vec()));
            }
            assert_eq!(args, MODERN_STATUS);
            Ok(reply(true, report(source, "success", "")))
        });
        assert_eq!(status, Status::Insecure);
        assert!(token.is_none());
    }
}

#[test]
fn gh_246_uses_legacy_status_and_secure_named_keyring_only() {
    let legacy = b"github.com\n  \xe2\x9c\x93 Logged in to github.com account fixture-user (keyring)\n  - Active account: true\n  - Token: masked\n  \xe2\x9c\x93 Logged in to github.com account secondary (/home/fixture/hosts.yml)\n  - Active account: false\n";
    let mut calls = 0;
    let (status, token) = resolve_with(None, |args| {
        calls += 1;
        if args == ["--version"] {
            return Ok(reply(
                true,
                b"gh version 2.46.0 (2025-01-13 Debian)\n".to_vec(),
            ));
        }
        if args == LEGACY_STATUS {
            return Ok(reply(true, legacy.to_vec()));
        }
        assert_eq!(
            args,
            [
                "auth",
                "token",
                "--hostname",
                HOST,
                "--user",
                "fixture-user",
                "--secure-storage"
            ]
        );
        Ok(reply(true, b"fixture-token\n".to_vec()))
    });
    assert_eq!(status, Status::Connected);
    assert!(token.is_some());
    assert_eq!(calls, 3);
}

#[test]
fn legacy_parser_rejects_plaintext_wrong_host_ambiguous_and_unknown_reports() {
    for report in [
        "github.com\n  ✓ Logged in to github.com account fixture-user (/home/fixture/hosts.yml)\n  - Active account: true",
        "github.com\n  ✓ Logged in to github.com account fixture-user (GH_TOKEN)\n  - Active account: true",
    ] {
        assert_eq!(
            legacy_account(report.as_bytes(), &[]),
            Err(Status::Insecure)
        );
    }
    for report in [
        "enterprise.example\n ✓ Logged in to enterprise.example account fixture-user (keyring)\n - Active account: true",
        "github.com\n ✓ Logged in to github.com account fixture-user (keyring)\n - Active account: true\n ✓ Logged in to github.com account second (keyring)\n - Active account: true",
        "github.com\n ✓ Logged in to github.com account fixture-user (keyring)\n Other account\n - Active account: true",
    ] {
        assert_eq!(
            legacy_account(report.as_bytes(), &[]),
            Err(Status::Unverified)
        );
    }
    assert_eq!(legacy_account(b"github.com\n X Failed to log in to github.com account fixture-user (keyring)\n - Active account: true", &[]), Err(Status::Reauthenticate));
    assert_eq!(legacy_account(b"github.com\n X Timeout trying to log in to github.com account fixture-user (keyring)\n - Active account: true", &[]), Err(Status::CheckFailed));
    assert_eq!(
        legacy_account(
            &[],
            b"You are not logged into any GitHub hosts. To log in, run: gh auth login"
        ),
        Err(Status::Anonymous)
    );
}

#[test]
fn distinguishes_unsupported_cli_missing_account_reauthentication_and_store_failure() {
    assert_eq!(
        resolve_with(None, |_| Err(io::Error::from(io::ErrorKind::NotFound))).0,
        Status::CliMissing
    );
    for version in ["2.39.0", "3.0.0", "2.103.0-rc.1", "unknown"] {
        assert_eq!(
            resolve_with(None, |args| {
                assert_eq!(args, ["--version"]);
                Ok(reply(true, format!("gh version {version}").into_bytes()))
            })
            .0,
            Status::UnsupportedCli
        );
    }
    assert_eq!(
        secure_account(&report("keyring", "error", "HTTP 401")),
        Err(Status::Reauthenticate)
    );
    assert_eq!(
        secure_account(&report("keyring", "refresh_expired", "")),
        Err(Status::Reauthenticate)
    );
    assert_eq!(
        secure_account(&report("keyring", "timeout", "")),
        Err(Status::CheckFailed)
    );
    assert_eq!(secure_account(br#"{"hosts":{}}"#), Err(Status::Anonymous));
    assert_eq!(
        resolve_with(None, |args| {
            if args == ["--version"] {
                return Ok(reply(true, b"gh version 2.108.0".to_vec()));
            }
            if args == MODERN_STATUS {
                return Ok(reply(true, report("keyring", "success", "")));
            }
            Ok(reply(false, Vec::new()))
        })
        .0,
        Status::StoreUnavailable
    );
    assert_eq!(
        resolve_with(Some("fixture-token".into()), |_| panic!(
            "Environment mode must not run gh"
        ))
        .0,
        Status::Environment
    );
}

#[cfg(unix)]
#[test]
fn absolute_desktop_paths_are_used_before_fallback_and_relative_entries_ignored() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let temp = tempfile::tempdir().unwrap();
    let fallback = temp.path().join("bin");
    fs::create_dir(&fallback).unwrap();
    let gh = fallback.join("gh");
    fs::write(&gh, "fixture").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(locate(Some(".:relative".into()), vec![fallback]), Some(gh));
}
