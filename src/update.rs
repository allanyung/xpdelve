// Adapted from Sofka's src/update.rs and the GET helper in src/plugin_catalog.rs.
// Copyright 2026 Nikola Milojević. Licensed under Apache-2.0.
// Translated and modified for xpdelve in 2026. See NOTICE.
//! Release update checks: is a newer xpdelve published?
//!
//! The check only reports the latest release; replacing the binary is
//! [`crate::install`]. A prerelease build also hears about newer prereleases; a
//! stable build only hears about stable releases. The check runs at most once per `CHECK_INTERVAL` and its
//! result is cached under the state directory, so sessions in between read the
//! cache without touching the network.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use serde::{Deserialize, Serialize};

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/allanyung/xpdelve/releases?per_page=10";
const RELEASES_URL: &str = "https://github.com/allanyung/xpdelve/releases";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_LIMIT: usize = 1024 * 1024;

/// The latest published release, as GitHub reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Version without the leading `v`, e.g. `0.9.0`.
    pub version: String,
    /// The release notes page.
    pub url: String,
}

impl Release {
    /// Whether this release is newer than the running build.
    pub fn is_newer(&self) -> bool {
        is_newer(env!("CARGO_PKG_VERSION"), &self.version)
    }
}

/// The last network attempt and the last release any attempt found. A failed
/// attempt still updates `checked_at`, so an offline machine or a rate limit
/// does not turn every startup into another request.
#[derive(Serialize, Deserialize)]
struct Cache {
    checked_at: u64,
    release: Option<Release>,
}

/// Where the last check result lives: `<state-dir>/update-check.toml`.
pub fn cache_path() -> PathBuf {
    crate::config::state_dir().join("update-check.toml")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn read_cache(path: &Path) -> Option<Cache> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
}

/// The last release any check found, however old.
pub fn cached(path: &Path) -> Option<Release> {
    read_cache(path).and_then(|cache| cache.release)
}

/// A timestamp in the future (a clock that moved back) counts as stale.
fn is_fresh(cache: &Cache, now: u64) -> bool {
    now.checked_sub(cache.checked_at)
        .is_some_and(|age| age < CHECK_INTERVAL.as_secs())
}

fn store(path: &Path, now: u64, release: Option<&Release>) -> Result<()> {
    let cache = Cache {
        checked_at: now,
        release: release.cloned(),
    };
    let text = toml::to_string(&cache).context("serializing update cache")?;
    crate::atomicfile::write(path, &text)
        .with_context(|| format!("writing update cache {}", path.display()))
}

/// `latest` > `current` as semantic versions. Anything that does not parse is
/// never newer, so a malformed tag cannot produce a notification. A prerelease
/// is never newer than a stable build.
fn is_newer(current: &str, latest: &str) -> bool {
    match (
        semver::Version::parse(current),
        semver::Version::parse(latest),
    ) {
        (Ok(current), Ok(latest)) => {
            latest > current && (latest.pre.is_empty() || !current.pre.is_empty())
        }
        _ => false,
    }
}

fn is_prerelease(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|version| !version.pre.is_empty())
}

/// The highest version in a GitHub release list, skipping drafts and tags that
/// are not versions. Prereleases count only when `include_prerelease` is set.
pub fn parse_release(bytes: &[u8], include_prerelease: bool) -> Result<Release> {
    #[derive(Deserialize)]
    struct Response {
        tag_name: String,
        html_url: String,
        #[serde(default)]
        draft: bool,
    }
    let responses: Vec<Response> =
        serde_json::from_slice(bytes).context("reading release response")?;
    responses
        .into_iter()
        .filter(|response| !response.draft)
        .filter_map(|response| {
            let version = response
                .tag_name
                .strip_prefix('v')
                .unwrap_or(&response.tag_name)
                .to_string();
            let parsed = semver::Version::parse(&version).ok()?;
            (include_prerelease || parsed.pre.is_empty()).then(|| {
                let url = if response.html_url.starts_with("https://github.com/") {
                    response.html_url
                } else {
                    format!("{RELEASES_URL}/tag/v{version}")
                };
                (parsed, Release { version, url })
            })
        })
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, release)| release)
        .ok_or_else(|| anyhow!("no published release has a version tag"))
}

/// The latest release: from the cache while it is fresh, otherwise from
/// GitHub, refreshing the cache.
pub async fn check() -> Result<Release> {
    check_at(&cache_path(), now(), || {
        get(RELEASES_API_URL, RESPONSE_LIMIT)
    })
    .await
}

/// The latest release straight from GitHub, ignoring the cache's freshness. For
/// an explicit request; the cache is refreshed with the answer.
pub async fn latest() -> Result<Release> {
    let bytes = get(RELEASES_API_URL, RESPONSE_LIMIT).await?;
    let release = parse_release(&bytes, is_prerelease(env!("CARGO_PKG_VERSION")))?;
    let _ = store(&cache_path(), now(), Some(&release));
    Ok(release)
}

async fn check_at<F, Fut>(path: &Path, now: u64, fetch: F) -> Result<Release>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Vec<u8>>>,
{
    let previous = read_cache(path);
    if let Some(cache) = previous.as_ref().filter(|cache| is_fresh(cache, now)) {
        return cache
            .release
            .clone()
            .ok_or_else(|| anyhow!("the last update check failed; retrying within a day"));
    }
    let include_prerelease = is_prerelease(env!("CARGO_PKG_VERSION"));
    let result = fetch()
        .await
        .and_then(|bytes| parse_release(&bytes, include_prerelease));
    // Read again after a failure: another session may have saved a release
    // while this request was in flight.
    let known = match &result {
        Ok(release) => Some(release.clone()),
        Err(_) => read_cache(path)
            .and_then(|cache| cache.release)
            .or_else(|| previous.and_then(|cache| cache.release)),
    };
    // A cache that cannot be written only costs a repeat request next launch.
    let _ = store(path, now, known.as_ref());
    result
}

pub(crate) type HttpClient = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Full<Bytes>,
>;

pub(crate) fn client() -> Result<&'static HttpClient> {
    static CLIENT: OnceLock<HttpClient> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let https = hyper_rustls::HttpsConnectorBuilder::new()
        .with_native_roots()
        .context("loading system TLS roots")?
        .https_only()
        .enable_http1()
        .build();
    Ok(CLIENT.get_or_init(|| {
        hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
            .build(https)
    }))
}

/// The whole body, failing as soon as it passes `limit` bytes.
pub(crate) async fn read_limited(mut body: hyper::body::Incoming, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.context("reading response")?;
        if let Ok(data) = frame.into_data() {
            if bytes.len().saturating_add(data.len()) > limit {
                bail!("response exceeds {} KiB", limit / 1024);
            }
            bytes.extend_from_slice(&data);
        }
    }
    Ok(bytes)
}

/// One HTTPS GET. Redirects are not followed, the body is capped at `limit`
/// bytes, and the whole request is bounded by [`REQUEST_TIMEOUT`].
async fn get(url: &'static str, limit: usize) -> Result<Vec<u8>> {
    tokio::time::timeout(REQUEST_TIMEOUT, get_inner(url, limit))
        .await
        .map_err(|_| anyhow!("request timed out after {}s", REQUEST_TIMEOUT.as_secs()))?
}

async fn get_inner(url: &str, limit: usize) -> Result<Vec<u8>> {
    let request = http::Request::get(url)
        .header(
            http::header::USER_AGENT,
            concat!("xpdelve/", env!("CARGO_PKG_VERSION")),
        )
        .header(http::header::ACCEPT, "application/vnd.github+json")
        .body(Full::new(Bytes::new()))
        .context("building request")?;
    let response = client()?
        .request(request)
        .await
        .context("requesting latest release")?;
    let status = response.status();
    let rate_limited = status == http::StatusCode::FORBIDDEN
        && response.headers().contains_key("x-ratelimit-remaining");
    let bytes = read_limited(response.into_body(), limit).await?;
    if rate_limited {
        bail!("GitHub API rate limit reached; retry later");
    }
    if !status.is_success() {
        bail!("HTTP {status} from GitHub");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            url: format!("https://github.com/allanyung/xpdelve/releases/tag/v{version}"),
        }
    }

    fn body(version: &str) -> Vec<u8> {
        format!(
            r#"[{{"tag_name":"v{version}","html_url":"https://github.com/allanyung/xpdelve/releases/tag/v{version}"}}]"#
        )
        .into_bytes()
    }

    #[test]
    fn newer_compares_semantic_versions() {
        assert!(is_newer("0.8.0", "0.9.0"));
        assert!(is_newer("0.9.0", "0.10.0"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("0.8.0", "0.8.0"));
        assert!(!is_newer("0.9.0", "0.8.0"));
        assert!(!is_newer("0.8.0", "nightly"));
        assert!(!is_newer("garbage", "0.9.0"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0-rc.2"));
        assert!(is_newer("1.0.0-rc.2", "1.0.0"));
        assert!(is_newer("1.0.0-rc.2", "1.1.0"));
        assert!(!is_newer("1.0.0", "1.1.0-rc.1"));
        assert!(!is_newer("1.0.0-rc.2", "1.0.0-rc.1"));
    }

    #[test]
    fn release_is_newer_uses_the_running_version() {
        assert!(!release(env!("CARGO_PKG_VERSION")).is_newer());
        assert!(release("999.0.0").is_newer());
    }

    #[test]
    fn parse_release_strips_the_tag_prefix() {
        assert_eq!(
            parse_release(&body("0.9.0"), false).unwrap(),
            release("0.9.0")
        );
    }

    fn list(tags: &[&str]) -> Vec<u8> {
        let items: Vec<String> = tags
            .iter()
            .map(|tag| {
                let (tag, draft) = tag.strip_prefix("draft:").map_or((*tag, false), |t| (t, true));
                format!(
                    r#"{{"tag_name":"{tag}","draft":{draft},"html_url":"https://github.com/allanyung/xpdelve/releases/tag/{tag}"}}"#
                )
            })
            .collect();
        format!("[{}]", items.join(",")).into_bytes()
    }

    #[test]
    fn a_stable_build_only_sees_stable_releases() {
        let releases = list(&["v1.1.0-rc.1", "v1.0.0", "v0.9.0"]);
        assert_eq!(parse_release(&releases, false).unwrap(), release("1.0.0"));
    }

    #[test]
    fn a_prerelease_build_sees_the_highest_of_prereleases_and_stable_releases() {
        let newer_prerelease = list(&["v1.0.0-rc.6", "v1.0.0-rc.5", "v0.9.0"]);
        assert_eq!(
            parse_release(&newer_prerelease, true).unwrap(),
            release("1.0.0-rc.6")
        );
        let stable_wins = list(&["v1.0.0-rc.6", "v1.0.0", "v0.9.0"]);
        assert_eq!(parse_release(&stable_wins, true).unwrap(), release("1.0.0"));
    }

    #[test]
    fn drafts_and_non_version_tags_are_skipped() {
        let releases = list(&["draft:v2.0.0", "nightly", "v0.9.0"]);
        assert_eq!(parse_release(&releases, true).unwrap(), release("0.9.0"));
    }

    #[test]
    fn parse_release_rejects_a_tag_that_is_not_a_version() {
        let body = br#"[{"tag_name":"nightly","html_url":"https://github.com/x"}]"#;
        assert!(parse_release(body, true).is_err());
        assert!(parse_release(b"[]", true).is_err());
        assert!(parse_release(b"not json", true).is_err());
    }

    #[test]
    fn parse_release_ignores_a_notes_link_off_github() {
        let body = br#"[{"tag_name":"v1.0.0","html_url":"https://example.com/evil"}]"#;
        assert_eq!(
            parse_release(body, false).unwrap().url,
            "https://github.com/allanyung/xpdelve/releases/tag/v1.0.0"
        );
    }

    #[tokio::test]
    async fn checks_reach_the_network_once_a_day() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state/update-check.toml");
        let calls = Cell::new(0);
        let fetch = |version: &'static str| {
            let calls = &calls;
            move || async move {
                calls.set(calls.get() + 1);
                Ok(body(version))
            }
        };
        let first = check_at(&path, 1_000, fetch("0.9.0")).await.unwrap();
        assert_eq!(first, release("0.9.0"));
        assert_eq!(cached(&path), Some(release("0.9.0")));
        let again = check_at(&path, 1_000 + 3_600, fetch("0.10.0"))
            .await
            .unwrap();
        assert_eq!(again, release("0.9.0"));
        assert_eq!(calls.get(), 1);
        let later = check_at(&path, 1_000 + 86_400, fetch("0.10.0"))
            .await
            .unwrap();
        assert_eq!(later, release("0.10.0"));
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn a_failed_check_waits_a_day_with_or_without_a_known_release() {
        for known in [Some("0.9.0"), None] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("update-check.toml");
            let start = if known.is_some() { 86_400 } else { 10 };
            if known.is_some() {
                check_at(&path, 0, || async { Ok(body("0.9.0")) })
                    .await
                    .unwrap();
            }
            let calls = Cell::new(0);
            let failing = || async {
                calls.set(calls.get() + 1);
                Err::<Vec<u8>, _>(anyhow!("offline"))
            };
            let error = check_at(&path, start, failing).await.unwrap_err();
            assert_eq!(error.to_string(), "offline");
            assert_eq!(cached(&path), known.map(release));
            let again = check_at(&path, start + 60, failing).await;
            match known {
                Some(version) => assert_eq!(again.unwrap(), release(version)),
                None => assert!(again.is_err()),
            }
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn unreadable_cache_is_no_cache() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("update-check.toml");
        assert_eq!(cached(&path), None);
        std::fs::write(&path, "garbage = [").unwrap();
        assert_eq!(cached(&path), None);
        assert!(read_cache(&path).is_none());
    }

    #[test]
    fn a_cache_from_the_future_is_stale() {
        let cache = Cache {
            checked_at: 5_000,
            release: None,
        };
        assert!(!is_fresh(&cache, 1_000));
        assert!(is_fresh(&cache, 5_001));
    }
}
