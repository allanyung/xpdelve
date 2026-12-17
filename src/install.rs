//! Replace the running binary with a published release.
//!
//! The archive and its `.sha256` come from the project's GitHub release, the
//! checksum must match before anything is unpacked, and the new binary is renamed
//! over the old one so a failure leaves the old one in place. Only the project's
//! own release assets are fetched: a redirect is followed only to GitHub hosts.

use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use flate2::read::GzDecoder;
use http_body_util::Full;
use hyper::body::Bytes;
use sha2::{Digest, Sha256};

use crate::update::Release;

const DOWNLOAD_URL: &str = "https://github.com/allanyung/xpdelve/releases/download";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const ARCHIVE_LIMIT: usize = 64 * 1024 * 1024;
const BINARY_LIMIT: u64 = 256 * 1024 * 1024;
const CHECKSUM_LIMIT: usize = 4 * 1024;
const MAX_REDIRECTS: usize = 5;

/// Replaces the running executable with `release`, returning the path written.
pub async fn self_update(release: &Release) -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("finding the running executable")?;
    install(release, &exe, download).await?;
    Ok(exe)
}

/// Why this executable should not be overwritten, if something else manages it.
fn managed_by(exe: &Path) -> Option<&'static str> {
    let path = exe.to_string_lossy();
    if path.contains("/Cellar/") {
        Some("it was installed by Homebrew; run `brew upgrade xpdelve`")
    } else if path.contains("/nix/store/") {
        Some("it lives in the Nix store; update it through Nix")
    } else if path.contains("/target/debug/") || path.contains("/target/release/") {
        Some("it is a local cargo build; rebuild it instead")
    } else if path.starts_with("/usr/bin/") || path.starts_with("/usr/sbin/") {
        Some("it is managed by the system package manager")
    } else {
        None
    }
}

async fn install<F, Fut>(release: &Release, exe: &Path, fetch: F) -> Result<()>
where
    F: Fn(String, usize) -> Fut,
    Fut: Future<Output = Result<Vec<u8>>>,
{
    if let Some(reason) = managed_by(exe) {
        bail!("not replacing {}: {reason}", exe.display());
    }
    let archive = archive_name(
        &release.version,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )?;
    let base = format!("{DOWNLOAD_URL}/v{}/{archive}", release.version);
    let checksum = fetch(format!("{base}.sha256"), CHECKSUM_LIMIT)
        .await
        .context("downloading the checksum")?;
    let expected = parse_checksum(&String::from_utf8_lossy(&checksum))?;
    let bytes = fetch(base, ARCHIVE_LIMIT)
        .await
        .context("downloading the release")?;
    verify(&bytes, &expected)?;
    let binary = extract_binary(&bytes)?;
    crate::atomicfile::write_executable(exe, &binary)
        .with_context(|| format!("replacing {}", exe.display()))?;
    Ok(())
}

/// `xpdelve_<version>_<OS>_<arch>.tar.gz`, the names the release workflow publishes.
fn archive_name(version: &str, os: &str, arch: &str) -> Result<String> {
    let os = match os {
        "linux" => "Linux",
        "macos" => "Darwin",
        other => bail!("no release is published for {other}"),
    };
    let arch = match arch {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        other => bail!("no release is published for {other}"),
    };
    Ok(format!("xpdelve_{version}_{os}_{arch}.tar.gz"))
}

/// The digest from `shasum -a 256` output: `<64 hex digits>  <file name>`.
fn parse_checksum(text: &str) -> Result<String> {
    let digest = text.split_whitespace().next().unwrap_or_default();
    if digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(digest.to_ascii_lowercase())
    } else {
        Err(anyhow!("the release checksum file is malformed"))
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn verify(bytes: &[u8], expected: &str) -> Result<()> {
    let actual = hex_digest(bytes);
    if actual == expected {
        Ok(())
    } else {
        bail!("checksum mismatch: expected {expected}, got {actual}")
    }
}

fn extract_binary(archive: &[u8]) -> Result<Vec<u8>> {
    let mut archive = tar::Archive::new(GzDecoder::new(archive));
    for entry in archive.entries().context("reading the release archive")? {
        let entry = entry.context("reading the release archive")?;
        if entry.path()?.as_ref() == Path::new("xpdelve") {
            let mut binary = Vec::new();
            entry.take(BINARY_LIMIT + 1).read_to_end(&mut binary)?;
            if binary.is_empty() || binary.len() as u64 > BINARY_LIMIT {
                bail!("the binary in the release archive has an unusable size");
            }
            return Ok(binary);
        }
    }
    bail!("the release archive has no xpdelve binary")
}

/// Where a redirect may lead: GitHub's own hosts over HTTPS, nowhere else.
fn redirect_target(location: &str) -> Result<http::Uri> {
    let uri: http::Uri = location.parse().context("reading a redirect")?;
    let host = uri.host().unwrap_or_default();
    let github = host == "github.com" || host.ends_with(".githubusercontent.com");
    if uri.scheme_str() == Some("https") && github {
        Ok(uri)
    } else {
        bail!("refusing a redirect to {location}")
    }
}

async fn download(url: String, limit: usize) -> Result<Vec<u8>> {
    tokio::time::timeout(DOWNLOAD_TIMEOUT, download_inner(url, limit))
        .await
        .map_err(|_| anyhow!("download timed out after {}s", DOWNLOAD_TIMEOUT.as_secs()))?
}

async fn download_inner(url: String, limit: usize) -> Result<Vec<u8>> {
    let mut uri: http::Uri = url.parse().context("building the download address")?;
    for _ in 0..=MAX_REDIRECTS {
        let request = http::Request::get(uri.clone())
            .header(
                http::header::USER_AGENT,
                concat!("xpdelve/", env!("CARGO_PKG_VERSION")),
            )
            .body(Full::new(Bytes::new()))
            .context("building request")?;
        let response = crate::update::client()?
            .request(request)
            .await
            .with_context(|| format!("requesting {uri}"))?;
        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(http::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| anyhow!("HTTP {status} without a location"))?;
            uri = redirect_target(location)?;
            continue;
        }
        if !status.is_success() {
            bail!("HTTP {status} from {}", uri.host().unwrap_or_default());
        }
        return crate::update::read_limited(response.into_body(), limit).await;
    }
    bail!("too many redirects")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const VERSION: &str = "9.9.9";

    fn release() -> Release {
        Release {
            version: VERSION.into(),
            url: String::new(),
        }
    }

    fn archive_of(name: &str, contents: &[u8]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, contents).unwrap();
        let tarball = builder.into_inner().unwrap();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&tarball).unwrap();
        encoder.finish().unwrap()
    }

    /// The archive name for the machine running the tests, `None` where no release exists.
    fn host_archive() -> Option<String> {
        archive_name(VERSION, std::env::consts::OS, std::env::consts::ARCH).ok()
    }

    #[test]
    fn archive_names_match_the_release_workflow() {
        assert_eq!(
            archive_name("1.2.3", "macos", "aarch64").unwrap(),
            "xpdelve_1.2.3_Darwin_arm64.tar.gz"
        );
        assert_eq!(
            archive_name("1.2.3-rc1", "linux", "x86_64").unwrap(),
            "xpdelve_1.2.3-rc1_Linux_x86_64.tar.gz"
        );
        assert!(archive_name("1.2.3", "windows", "x86_64").is_err());
        assert!(archive_name("1.2.3", "linux", "riscv64").is_err());
    }

    #[test]
    fn a_checksum_file_yields_its_digest() {
        let digest = "a".repeat(64);
        assert_eq!(
            parse_checksum(&format!("{}  xpdelve_1.tar.gz\n", digest.to_uppercase())).unwrap(),
            digest
        );
        assert!(parse_checksum("<html>").is_err());
        assert!(parse_checksum("abc  file").is_err());
    }

    #[test]
    fn redirects_stay_on_github_over_https() {
        assert!(redirect_target("https://release-assets.githubusercontent.com/x?y=1").is_ok());
        assert!(redirect_target("https://github.com/a/b").is_ok());
        assert!(redirect_target("http://github.com/a").is_err());
        assert!(redirect_target("https://evil.example/githubusercontent.com").is_err());
        assert!(redirect_target("https://githubusercontent.com.evil.example/").is_err());
        assert!(redirect_target("/relative").is_err());
    }

    #[test]
    fn package_managed_installs_are_left_alone() {
        for path in [
            "/opt/homebrew/Cellar/xpdelve/1.0.0/bin/xpdelve",
            "/nix/store/abc-xpdelve/bin/xpdelve",
            "/work/xpdelve/target/release/xpdelve",
            "/usr/bin/xpdelve",
        ] {
            assert!(managed_by(Path::new(path)).is_some(), "{path}");
        }
        assert!(managed_by(Path::new("/home/me/.local/bin/xpdelve")).is_none());
        assert!(managed_by(Path::new("/usr/local/bin/xpdelve")).is_none());
    }

    #[test]
    fn the_binary_is_found_in_the_archive() {
        let archive = archive_of("xpdelve", b"binary");
        assert_eq!(extract_binary(&archive).unwrap(), b"binary");
        assert!(extract_binary(&archive_of("README", b"text")).is_err());
        assert!(extract_binary(b"not gzip").is_err());
    }

    async fn run_install(exe: &Path, checksum: &str, archive: &[u8]) -> (Result<()>, Vec<String>) {
        let urls = std::sync::Mutex::new(Vec::new());
        let result = install(&release(), exe, |url, _| {
            urls.lock().unwrap().push(url.clone());
            let body = if url.ends_with(".sha256") {
                checksum.as_bytes().to_vec()
            } else {
                archive.to_vec()
            };
            async move { Ok(body) }
        })
        .await;
        (result, urls.into_inner().unwrap())
    }

    #[tokio::test]
    async fn a_verified_release_replaces_the_binary() {
        let Some(name) = host_archive() else { return };
        let directory = tempfile::tempdir().unwrap();
        let exe = directory.path().join("xpdelve");
        std::fs::write(&exe, "old").unwrap();
        let archive = archive_of("xpdelve", b"new binary");
        let checksum = format!("{}  {name}\n", hex_digest(&archive));
        let (result, urls) = run_install(&exe, &checksum, &archive).await;
        result.unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new binary");
        assert_eq!(
            urls,
            [
                format!("{DOWNLOAD_URL}/v{VERSION}/{name}.sha256"),
                format!("{DOWNLOAD_URL}/v{VERSION}/{name}"),
            ]
        );
    }

    #[tokio::test]
    async fn a_checksum_mismatch_leaves_the_binary_untouched() {
        if host_archive().is_none() {
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let exe = directory.path().join("xpdelve");
        std::fs::write(&exe, "old").unwrap();
        let archive = archive_of("xpdelve", b"new binary");
        let (result, _) = run_install(&exe, &"0".repeat(64), &archive).await;
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("checksum mismatch")
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    }

    #[tokio::test]
    async fn a_managed_install_is_refused_before_any_download() {
        let (result, urls) = run_install(Path::new("/usr/bin/xpdelve"), "", &[]).await;
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("system package manager")
        );
        assert!(urls.is_empty());
    }
}
