//! HTTPS: JSON and text from APIs (GitHub's cached, with its token when
//! there is one). Files are [`crate::sources::download`]'s.

use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::OnceLock;

/// How the Installer introduces itself (GitHub's API wants one).
const USER_AGENT: &str = concat!("yog-installer/", env!("CARGO_PKG_VERSION"));
/// GitHub's REST API, and the media type it answers in.
const GITHUB_API: &str = "https://api.github.com/";
const GITHUB_JSON: &str = "application/vnd.github+json";

const NOT_MODIFIED: u16 = 304;
/// Where answers of GitHub's API are kept (with their ETags), under the cache.
const HTTP_CACHE: &str = "http";

pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            // Statuses are read, not raised: 304 and a rate limit are answers.
            .http_status_as_error(false)
            .build()
            .into()
    })
}

/// Where API answers are cached; set once by the app (`Home::cache_dir`).
static CACHE: OnceLock<PathBuf> = OnceLock::new();

/// Keeps API answers under `dir`, so a repeated question costs nothing (a
/// `304` isn't counted against GitHub's limit) and a rate limit isn't an error.
pub fn set_cache(dir: PathBuf) {
    let _ = CACHE.set(dir.join(HTTP_CACHE));
}

/// A GitHub token, when this machine has one: `GITHUB_TOKEN`, else the GitHub
/// CLI's (`gh auth token`). It lifts the limit from 60 requests an hour to 5000.
fn github_token() -> Option<&'static str> {
    static TOKEN: OnceLock<Option<String>> = OnceLock::new();
    TOKEN
        .get_or_init(|| {
            std::env::var("GITHUB_TOKEN")
                .ok()
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    let out = substrate_process::command(crate::machine::platform::exe("gh"))
                        .args(["auth", "token", "--hostname", "github.com"])
                        .output()
                        .ok()?;
                    let token = String::from_utf8(out.stdout).ok()?.trim().to_string();
                    (out.status.success() && !token.is_empty()).then_some(token)
                })
        })
        .as_deref()
}

/// A cached answer: its ETag and its body.
#[derive(yog_data::Schema)]
struct Cached {
    etag: Option<String>,
    body: String,
}

fn cache_file(url: &str) -> Option<PathBuf> {
    Some(CACHE.get()?.join(format!(
        "{}{}{}",
        hex(&Sha256::digest(url.as_bytes())),
        yog_ids::sep::DOT,
        yog_ids::Format::Data.ext()
    )))
}

/// `url`'s JSON.
pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let text = if url.starts_with(GITHUB_API) {
        github(url)?
    } else {
        get_text(url)?
    };
    serde_json::from_str(&text).map_err(|e| format!("{url}: {e}"))
}

/// A GitHub API answer: asked again only if it changed, the cached one when rate-limited.
fn github(url: &str) -> Result<String, String> {
    let file = cache_file(url);
    let cached: Option<Cached> = file
        .as_ref()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| yog_data::read_bytes(&b).ok());
    let mut req = agent().get(url).header("Accept", GITHUB_JSON);
    if let Some(token) = github_token() {
        req = req.header("Authorization", &format!("Bearer {token}"));
    }
    if let Some(etag) = cached.as_ref().and_then(|c| c.etag.as_deref()) {
        req = req.header("If-None-Match", etag);
    }
    let mut resp = req.call().map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    let mut limited = rate_limited(status, resp.headers());
    // GitHub may return a secondary limit as 403 without Retry-After.
    // Read only a bounded JSON error body; never echo it or credential data.
    if status == 403 && !limited {
        limited = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .ok()
            .is_some_and(|body| github_rate_limit_message(&body));
    }
    match cached {
        Some(c) if status == NOT_MODIFIED || limited => return Ok(c.body),
        _ => {}
    }
    if !resp.status().is_success() {
        return Err(status_error(url, resp.status(), resp.headers(), limited));
    }
    let etag = resp
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("{url}: {e}"))?;
    if let Some(file) = file {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let cached = Cached {
            etag,
            body: body.clone(),
        };
        let _ = std::fs::write(file, yog_data::to_bytes(&cached));
    }
    Ok(body)
}

fn number(headers: &ureq::http::HeaderMap, name: &str) -> Option<u64> {
    headers.get(name)?.to_str().ok()?.parse().ok()
}

fn rate_limited(status: u16, headers: &ureq::http::HeaderMap) -> bool {
    status == 429
        || (status == 403
            && (number(headers, "x-ratelimit-remaining") == Some(0)
                || headers.contains_key("retry-after")))
}

fn github_rate_limit_message(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .and_then(|message| message.as_str())
                .map(str::to_ascii_lowercase)
        })
        .is_some_and(|message| {
            message.contains("rate limit exceeded") || message.contains("secondary rate limit")
        })
}

fn retry_seconds(headers: &ureq::http::HeaderMap, unix_now: u64) -> Option<u64> {
    number(headers, "retry-after").or_else(|| {
        if number(headers, "x-ratelimit-remaining") == Some(0) {
            number(headers, "x-ratelimit-reset").map(|reset| reset.saturating_sub(unix_now))
        } else {
            None
        }
    })
}

fn status_error(
    url: &str,
    status: ureq::http::StatusCode,
    headers: &ureq::http::HeaderMap,
    limited: bool,
) -> String {
    if !limited {
        return format!("{url}: HTTP {status}");
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    match retry_seconds(headers, now) {
        Some(seconds) => {
            format!("{url}: HTTP {status}; rate limited, retry after {seconds} seconds")
        }
        None => format!("{url}: HTTP {status}; rate limited, retry later"),
    }
}

/// A response that has to have succeeded.
pub(crate) fn ok(
    url: &str,
    resp: ureq::http::Response<ureq::Body>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    if resp.status().is_success() {
        Ok(resp)
    } else {
        Err(status_error(
            url,
            resp.status(),
            resp.headers(),
            rate_limited(resp.status().as_u16(), resp.headers()),
        ))
    }
}

/// `url`'s bytes (a small file: an icon).
pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = ok(
        url,
        agent().get(url).call().map_err(|e| format!("{url}: {e}"))?,
    )?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut resp.into_body().into_reader(), &mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(bytes)
}

/// `url`'s text.
pub fn get_text(url: &str) -> Result<String, String> {
    let mut resp = ok(
        url,
        agent().get(url).call().map_err(|e| format!("{url}: {e}"))?,
    )?;
    resp.body_mut()
        .read_to_string()
        .map_err(|e| format!("{url}: {e}"))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::http::{HeaderMap, HeaderValue, StatusCode};

    #[test]
    fn permission_errors_are_not_rate_limits() {
        let headers = HeaderMap::new();
        assert!(!rate_limited(403, &headers));
        assert!(!rate_limited(401, &headers));
        assert!(!rate_limited(404, &headers));
        assert!(rate_limited(429, &headers));
        assert!(!github_rate_limit_message(
            r#"{"message":"Resource not accessible"}"#
        ));
        assert!(github_rate_limit_message(
            r#"{"message":"You have exceeded a secondary rate limit."}"#
        ));
        assert!(github_rate_limit_message(
            r#"{"message":"API rate limit exceeded for public IP."}"#
        ));
        assert_eq!(
            status_error(
                "https://example.invalid",
                StatusCode::FORBIDDEN,
                &headers,
                false
            ),
            "https://example.invalid: HTTP 403 Forbidden"
        );
    }

    #[test]
    fn primary_and_secondary_limits_use_only_verified_numeric_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        headers.insert("x-ratelimit-reset", HeaderValue::from_static("120"));
        assert!(rate_limited(403, &headers));
        assert_eq!(retry_seconds(&headers, 100), Some(20));
        assert_eq!(retry_seconds(&headers, 200), Some(0));
        headers.insert("retry-after", HeaderValue::from_static("42"));
        assert_eq!(retry_seconds(&headers, 100), Some(42));
        headers.remove("retry-after");
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("17"));
        assert!(!rate_limited(403, &headers));
        assert_eq!(retry_seconds(&headers, 100), None);
        headers.insert("retry-after", HeaderValue::from_static("invalid"));
        assert!(rate_limited(403, &headers));
        assert_eq!(retry_seconds(&headers, 100), None);
    }
}
