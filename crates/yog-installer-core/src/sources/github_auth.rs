//! Optional GitHub authentication through the official CLI, without login or
//! storage writes. The legacy protocol predates rotating credentials; newer
//! CLIs must explicitly disable refresh and read only their system keyring.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::{Output, Stdio},
};

const HOST: &str = "github.com";
const LEGACY_STATUS: &[&str] = &["auth", "status", "--hostname", HOST];
const MODERN_STATUS: &[&str] = &[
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
    UnsupportedCli,
    Unverified,
    Insecure,
    Reauthenticate,
    CheckFailed,
    StoreUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Legacy,
    Modern,
}

impl Protocol {
    fn from_version(stdout: &[u8]) -> Result<Self, Status> {
        let text = std::str::from_utf8(stdout).map_err(|_| Status::UnsupportedCli)?;
        let version = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("gh version "))
            .and_then(|line| line.split_whitespace().next())
            .and_then(|v| semver::Version::parse(v).ok())
            .ok_or(Status::UnsupportedCli)?;
        // v2.46 has named accounts and the secure-storage switch. v2.103
        // introduced rotating credentials, which may not be read without
        // --no-refresh. Unknown major/prerelease versions fail closed.
        if version.major != 2 || version.minor < 46 || !version.pre.is_empty() {
            return Err(Status::UnsupportedCli);
        }
        Ok(if version.minor < 103 {
            Self::Legacy
        } else {
            Self::Modern
        })
    }

    fn status_args(self) -> &'static [&'static str] {
        match self {
            Self::Legacy => LEGACY_STATUS,
            Self::Modern => MODERN_STATUS,
        }
    }

    fn token_args(self, user: &str) -> Vec<&str> {
        let mut args = vec![
            "auth",
            "token",
            "--hostname",
            HOST,
            "--user",
            user,
            "--secure-storage",
        ];
        if self == Self::Modern {
            args.push("--no-refresh");
        }
        args
    }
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
    #[serde(default)]
    error: String,
}

fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn account_result(login: &str, source: &str, state: Result<(), Status>) -> Result<String, Status> {
    if source != "keyring" {
        return Err(Status::Insecure);
    }
    state?;
    if !valid_login(login) {
        return Err(Status::Unverified);
    }
    Ok(login.to_owned())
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
    if active.next().is_some() {
        return Err(Status::Unverified);
    }
    let state = match account.state.as_str() {
        "success" => Ok(()),
        "refresh_expired" => Err(Status::Reauthenticate),
        "error" if account.error.contains("HTTP 401") => Err(Status::Reauthenticate),
        "timeout" | "error" => Err(Status::CheckFailed),
        _ => Err(Status::Unverified),
    };
    account_result(&account.login, &account.token_source, state)
}

struct LegacyEntry<'a> {
    login: &'a str,
    source: &'a str,
    state: Result<(), Status>,
}

impl<'a> LegacyEntry<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let (account, state) = if let Some(account) =
            line.strip_prefix("✓ Logged in to github.com account ")
        {
            (account, Ok(()))
        } else if let Some(account) = line.strip_prefix("X Failed to log in to github.com account ")
        {
            (account, Err(Status::Reauthenticate))
        } else {
            let account = line.strip_prefix("X Timeout trying to log in to github.com account ")?;
            (account, Err(Status::CheckFailed))
        };
        let (login, source) = account.strip_suffix(')')?.split_once(" (")?;
        Some(Self {
            login,
            source,
            state,
        })
    }
}

fn legacy_account(stdout: &[u8], stderr: &[u8]) -> Result<String, Status> {
    let stdout = std::str::from_utf8(stdout).map_err(|_| Status::Unverified)?;
    let stderr = std::str::from_utf8(stderr).map_err(|_| Status::Unverified)?;
    // gh's legacy status masks credentials. Only the exact github.com entry
    // and its own Active account marker are recognized. No token line or
    // raw output is ever returned to the frontend.
    let mut entry = None;
    let mut result = None;
    for line in stdout.lines().map(str::trim) {
        if let Some(found) = LegacyEntry::parse(line) {
            entry = Some(found);
        } else if line == "- Active account: false" {
            entry = None;
        } else if line == "- Active account: true" {
            let found = entry.take().ok_or(Status::Unverified)?;
            if result.is_some() {
                return Err(Status::Unverified);
            }
            result = Some(account_result(found.login, found.source, found.state));
        } else if line == HOST || (!line.starts_with('-') && !line.is_empty()) {
            // Never let another host, failed/unknown entry, or notice inherit
            // a previously seen authenticated account marker.
            entry = None;
        }
    }
    if let Some(result) = result {
        return result;
    }
    if anonymous_message(stderr) {
        return Err(Status::Anonymous);
    }
    Err(Status::Unverified)
}

fn anonymous_message(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        line.starts_with("You are not logged into any GitHub hosts.")
            || line.trim() == "You are not logged into any accounts on github.com"
    })
}

fn path_without_bundle() -> Option<OsString> {
    substrate_process::host_environment()
        .into_iter()
        .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case("PATH"))
        .map_or_else(|| std::env::var_os("PATH"), |(_, value)| value)
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn desktop_directories(home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(unix)]
    {
        if let Some(home) = home {
            paths.extend([home.join(".local/bin"), home.join("bin")]);
        }
        if cfg!(target_os = "macos") {
            paths.push(PathBuf::from("/opt/homebrew/bin"));
        }
        paths.extend(["/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"].map(PathBuf::from));
    }
    #[cfg(windows)]
    {
        let _ = home;
        if let Some(local) = dirs::data_local_dir() {
            paths.push(local.join("Microsoft/WinGet/Links"));
        }
        for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                paths.push(PathBuf::from(base).join("GitHub CLI"));
            }
        }
    }
    paths
}

fn locate(path: Option<OsString>, fallback: Vec<PathBuf>) -> Option<PathBuf> {
    let name = crate::machine::platform::exe("gh");
    path.iter()
        .flat_map(std::env::split_paths)
        .chain(fallback)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&name))
        .find(|file| is_executable(file))
}

fn output(program: &Path, args: &[&str]) -> io::Result<Output> {
    substrate_process::command(program)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .env("CLICOLOR", "0")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("GH_FORCE_TTY")
        .env_remove("GH_DEBUG")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .output()
}

struct Reply {
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl From<Output> for Reply {
    fn from(output: Output) -> Self {
        Self {
            success: output.status.success(),
            stdout: output.stdout,
            stderr: output.stderr,
        }
    }
}

fn token_value(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic()))
}

fn resolve_with(
    environment: Option<String>,
    mut run: impl FnMut(&[&str]) -> io::Result<Reply>,
) -> (Status, Option<String>) {
    if let Some(token) = environment {
        return if !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic()) {
            (Status::Environment, Some(token))
        } else {
            (Status::Unverified, None)
        };
    }
    let version = match run(&["--version"]) {
        Ok(reply) if reply.success => reply,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Status::CliMissing, None),
        _ => return (Status::CheckFailed, None),
    };
    let protocol = match Protocol::from_version(&version.stdout) {
        Ok(protocol) => protocol,
        Err(status) => return (status, None),
    };
    let report = match run(protocol.status_args()) {
        Ok(reply) => reply,
        Err(_) => return (Status::CheckFailed, None),
    };
    let account = match protocol {
        Protocol::Modern if report.success => secure_account(&report.stdout),
        Protocol::Modern if std::str::from_utf8(&report.stderr).is_ok_and(anonymous_message) => {
            Err(Status::Anonymous)
        }
        Protocol::Modern => Err(Status::CheckFailed),
        Protocol::Legacy => legacy_account(&report.stdout, &report.stderr),
    };
    let user = match account {
        Ok(user) if report.success => user,
        Ok(_) => return (Status::CheckFailed, None),
        Err(status) => return (status, None),
    };
    // --secure-storage is keyring-only, including older gh releases; on
    // modern gh the explicit --no-refresh is required as well to prohibit
    // refresh-token rotation and any fallback to plaintext configuration.
    let token = match run(&protocol.token_args(&user)) {
        Ok(reply) if reply.success => token_value(reply.stdout),
        _ => None,
    };
    if token.is_none() {
        return (Status::StoreUnavailable, None);
    }
    (Status::Connected, token)
}

pub(crate) fn resolve() -> (Status, Option<String>) {
    let configured = std::env::var("GITHUB_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let mut program = None;
    resolve_with(configured, |args| {
        let path = program.get_or_insert_with(|| {
            locate(
                path_without_bundle(),
                desktop_directories(dirs::home_dir().as_deref()),
            )
        });
        let path = path
            .as_deref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        output(path, args).map(Reply::from)
    })
}

/// Explicitly check/reconnect, replacing the cached in-memory credential.
pub fn status() -> Status {
    let (status, token) = resolve();
    super::http::replace_github_token(token);
    status
}

#[cfg(test)]
mod tests;
