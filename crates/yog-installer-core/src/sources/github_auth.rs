//! Optional public GitHub API authentication via the user's official CLI.
//! The Installer never starts a login because gh can fall back to plaintext
//! storage. Existing keyring credentials are reused; no secrets are persisted.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, process::Stdio};

const HOST: &str = "github.com";
const STATUS: &[&str] = &[
    "auth",
    "status",
    "--hostname",
    HOST,
    "--active",
    "--json",
    "hosts",
    "--no-refresh",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Environment,
    Connected,
    Anonymous,
    CliMissing,
    Unverified,
    Insecure,
}

#[derive(Deserialize)]
struct Report {
    hosts: BTreeMap<String, Vec<Account>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    state: String,
    active: bool,
    host: String,
    login: String,
    token_source: String,
}

fn secure_account(json: &[u8]) -> Result<String, Status> {
    let report: Report = serde_json::from_slice(json).map_err(|_| Status::Unverified)?;
    let Some(accounts) = report.hosts.get(HOST) else {
        return Err(Status::Anonymous);
    };
    let mut active = accounts
        .iter()
        .filter(|account| account.active && account.host == HOST);
    let account = active.next().ok_or(Status::Anonymous)?;
    if active.next().is_some() || account.state != "success" {
        return Err(Status::Unverified);
    }
    if account.token_source != "keyring" {
        return Err(Status::Insecure);
    }
    if account.login.is_empty()
        || !account
            .login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(Status::Unverified);
    }
    Ok(account.login.clone())
}

fn output(args: &[&str]) -> io::Result<(bool, Vec<u8>)> {
    let out = substrate_process::command(crate::machine::platform::exe("gh"))
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env_remove("GH_DEBUG")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    Ok((out.status.success(), out.stdout))
}

fn resolve_with(
    environment: Option<String>,
    mut run: impl FnMut(&[&str]) -> io::Result<(bool, Vec<u8>)>,
) -> (Status, Option<String>) {
    if let Some(token) = environment {
        return if !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic()) {
            (Status::Environment, Some(token))
        } else {
            (Status::Unverified, None)
        };
    }
    let report = match run(STATUS) {
        Ok((true, report)) => report,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Status::CliMissing, None),
        _ => return (Status::Unverified, None),
    };
    let user = match secure_account(&report) {
        Ok(user) => user,
        Err(status) => return (status, None),
    };
    // Read only the account proven to be in the OS credential store.
    // No refresh is allowed here: gh may otherwise rotate and persist a token.
    let Ok((true, bytes)) = run(&[
        "auth",
        "token",
        "--hostname",
        HOST,
        "--user",
        &user,
        "--no-refresh",
    ]) else {
        return (Status::Unverified, None);
    };
    let token = String::from_utf8(bytes)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic()));
    if token.is_none() {
        return (Status::Unverified, None);
    }
    (Status::Connected, token)
}

pub(crate) fn resolve() -> (Status, Option<String>) {
    let configured = std::env::var("GITHUB_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    resolve_with(configured, output)
}

/// An explicit check replaces the process-local cached token (including a
/// previously cached absence) without relaunching the Installer.
pub fn status() -> Status {
    let (status, token) = resolve();
    super::http::replace_github_token(token);
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report(source: &str, state: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"hosts":{"github.com":[{"active":true,"host":"github.com","login":"fixture-user","state":state,"tokenSource":source}]}})).unwrap()
    }
    #[test]
    fn only_successful_github_keyring_account_is_used() {
        let mut calls = vec![];
        let (status, token) = resolve_with(None, |args| {
            calls.push(args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
            if args == STATUS {
                Ok((true, report("keyring", "success")))
            } else {
                Ok((true, b"fixture-token".to_vec()))
            }
        });
        assert_eq!(status, Status::Connected);
        assert!(token.is_some());
        assert_eq!(calls[0], STATUS);
        assert_eq!(
            calls[1],
            [
                "auth",
                "token",
                "--hostname",
                "github.com",
                "--user",
                "fixture-user",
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
                assert_eq!(args, STATUS);
                Ok((true, report(source, "success")))
            });
            assert_eq!(status, Status::Insecure);
            assert!(token.is_none());
        }
        assert!(!STATUS.contains(&"--show-token"));
    }
    #[test]
    fn missing_cli_network_failure_and_explicit_environment_are_distinct() {
        assert_eq!(
            resolve_with(None, |_| Err(io::Error::from(io::ErrorKind::NotFound))).0,
            Status::CliMissing
        );
        assert_eq!(
            resolve_with(None, |_| Ok((true, report("keyring", "timeout")))).0,
            Status::Unverified
        );
        assert_eq!(
            resolve_with(None, |_| Ok((true, br#"{"hosts":{}}"#.to_vec()))).0,
            Status::Anonymous
        );
        assert_eq!(
            resolve_with(Some("fixture-token".into()), |_| panic!(
                "Environment mode must not run gh"
            ))
            .0,
            Status::Environment
        );
    }
}
