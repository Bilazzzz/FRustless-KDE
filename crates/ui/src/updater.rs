//! Check releases for this fork. The Linux package manager or install.sh owns installation.
use serde::{Deserialize, Serialize};

/// GitHub repository queried for official releases.
pub const GITHUB_REPO_OWNER: &str = "Bilazzzz";
/// GitHub repository name queried for official releases.
pub const GITHUB_REPO_NAME: &str = "FRustless-KDE";
/// Current compiled application version (`Cargo.toml`).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Result of checking GitHub Releases for a newer version.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    /// Currently running application version (e.g. `"1.0.0"`).
    pub current_version: String,
    /// Latest release tag reported by GitHub (e.g. `"v1.1.0"`).
    pub latest_version: Option<String>,
    /// True strictly when `latest_version > current_version`.
    pub update_available: bool,
    /// GitHub Release HTML page URL.
    pub release_url: Option<String>,
    /// Short human-readable summary of release notes.
    pub release_notes: String,
    /// Non-empty when the network check failed.
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

/// Parsed SemVer core + pre-release flag (`major.minor.patch[-pre]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemVer {
    /// Major version component.
    pub major: u32,
    /// Minor version component.
    pub minor: u32,
    /// Patch version component.
    pub patch: u32,
    /// True if a `-alpha`/`-beta`/`-rc` suffix was present.
    pub is_prerelease: bool,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch, !self.is_prerelease).cmp(&(
            other.major,
            other.minor,
            other.patch,
            !other.is_prerelease,
        ))
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Parses a SemVer string such as `"v1.0.0"`, `"0.2.1-beta"`, or `"1.2.3"`.
#[must_use]
pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, is_prerelease) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some(SemVer {
        major,
        minor,
        patch,
        is_prerelease,
    })
}

/// Queries GitHub Releases API for the latest official `frustless-kde` release.
#[must_use]
pub fn check_for_updates() -> UpdateCheckResult {
    let path = format!("/repos/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases/latest");
    match get_release(&path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            parse_github_release_json(&text, CURRENT_VERSION)
        }
        Err(err) => UpdateCheckResult {
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            update_available: false,
            release_url: Some(format!(
                "https://github.com/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases"
            )),
            release_notes: String::new(),
            error: (err != "GitHub returned HTTP 404").then_some(err),
        },
    }
}

/// What the update window shows of a release's notes: the summary they open with, or, if they
/// open with a heading, their first lines without headings.
fn summarize_notes(body: &str) -> String {
    const LINES: usize = 12;
    let lines = || body.lines().map(str::trim).filter(|line| !line.is_empty());
    let heading = |line: &str| line.starts_with('#');
    let mut summary: Vec<&str> = lines()
        .take_while(|line| !heading(line))
        .take(LINES)
        .collect();
    if summary.is_empty() {
        summary = lines().filter(|line| !heading(line)).take(LINES).collect();
    }
    summary.join("\n")
}

/// Parses a GitHub Releases API JSON payload and compares it against `current_version`.
#[must_use]
pub fn parse_github_release_json(json: &str, current_version: &str) -> UpdateCheckResult {
    let parsed: GithubRelease = match serde_json::from_str(json) {
        Ok(r) => r,
        Err(err) => {
            return UpdateCheckResult {
                current_version: current_version.to_string(),
                latest_version: None,
                update_available: false,
                release_url: Some(format!(
                    "https://github.com/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases"
                )),
                release_notes: String::new(),
                error: Some(format!("failed to parse GitHub release metadata: {err}")),
            };
        }
    };

    if parsed.draft {
        return UpdateCheckResult {
            current_version: current_version.to_string(),
            latest_version: None,
            update_available: false,
            release_url: Some(parsed.html_url),
            release_notes: String::new(),
            error: None,
        };
    }

    // The fork inherited upstream tags. Its own releases have a distinct Git
    // namespace, but the UI and version ordering still use ordinary vX.Y.Z.
    let version = parsed
        .tag_name
        .strip_prefix("frustless-")
        .unwrap_or(&parsed.tag_name);
    let current_sv = parse_semver(current_version);
    let latest_sv = parse_semver(version).map(|mut sv| {
        if parsed.prerelease {
            sv.is_prerelease = true;
        }
        sv
    });
    let update_available = match (current_sv, latest_sv) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    };

    let summary_notes = summarize_notes(&parsed.body);

    UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: Some(version.to_owned()),
        update_available,
        release_url: if !parsed.html_url.starts_with(&format!(
            "https://github.com/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases/"
        )) {
            Some(format!(
                "https://github.com/{GITHUB_REPO_OWNER}/{GITHUB_REPO_NAME}/releases"
            ))
        } else {
            Some(parsed.html_url)
        },
        release_notes: summary_notes,
        error: None,
    }
}

fn parse_trusted_github_https_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .ok_or_else(|| "update URL must use HTTPS".to_string())?;
    let (host, raw_path) = rest
        .split_once('/')
        .ok_or_else(|| "invalid update URL".to_string())?;
    let path = format!("/{raw_path}");
    let host_lc = host.to_ascii_lowercase();
    let trusted = if host_lc == "github.com" {
        let repo_prefix = format!(
            "/{}/{}/",
            GITHUB_REPO_OWNER.to_ascii_lowercase(),
            GITHUB_REPO_NAME.to_ascii_lowercase()
        );
        path.to_ascii_lowercase().starts_with(&repo_prefix)
    } else {
        host_lc == "objects.githubusercontent.com"
            || host_lc == "release-assets.githubusercontent.com"
    };
    if !trusted {
        return Err(format!("refusing untrusted update URL `{host}`"));
    }
    Ok((host.to_string(), path))
}

fn get_release(path: &str) -> Result<Vec<u8>, String> {
    use crate::linux::http::{self, HttpError};

    let options = http::Options {
        user_agent: concat!(
            "frustless-kde/",
            env!("CARGO_PKG_VERSION"),
            " (Linux; KDE Plasma)"
        ),
        accept: Some("application/vnd.github+json"),
        accept_on_redirect: false,
        max_bytes: 64 * 1024 * 1024,
        truncate: false,
        redirects: Some(parse_trusted_github_https_url),
    };
    let mut out = Vec::new();
    http::get("api.github.com", path, &options, |chunk, _| {
        out.extend_from_slice(chunk);
        Ok(())
    })
    .map_err(|err| match err {
        HttpError::Status(status) => format!("GitHub returned HTTP {status}"),
        HttpError::TooLarge => "downloaded update exceeded 64 MiB safety limit".to_string(),
        other => format!("HTTPS request failed: {other}"),
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_tag_is_compared_and_displayed_without_its_namespace() {
        let json = r#"{"tag_name":"frustless-v1.0.1","assets":[]}"#;
        let next = parse_github_release_json(json, "1.0.0");
        assert_eq!(next.latest_version.as_deref(), Some("v1.0.1"));
        assert!(next.update_available);
        assert!(!parse_github_release_json(json, "1.0.1").update_available);
        assert!(!parse_github_release_json(json, "1.0.2").update_available);
    }

    #[test]
    fn semver_ordering_handles_prerelease_and_major_bumps() {
        let beta = parse_semver("v0.2.1-beta").unwrap();
        let stable_same = parse_semver("0.2.1").unwrap();
        let v1 = parse_semver("v1.0.0").unwrap();
        let v1_1 = parse_semver("1.1.0").unwrap();

        assert!(stable_same > beta);
        assert!(v1 > stable_same);
        assert!(v1_1 > v1);
    }

    #[test]
    fn rejects_untrusted_update_hosts() {
        assert!(
            parse_trusted_github_https_url("https://github.com/Bilazzzz/FRustless-KDE/package.rpm")
                .is_ok()
        );
        assert!(
            parse_trusted_github_https_url(
                "https://release-assets.githubusercontent.com/github-production-release-asset/foo"
            )
            .is_ok()
        );
        assert!(
            parse_trusted_github_https_url("https://github.com/other-user/other-repo/package.rpm")
                .is_err()
        );
        assert!(parse_trusted_github_https_url("https://evil.example.com/package.rpm").is_err());
        assert!(parse_trusted_github_https_url("http://github.com/package.rpm").is_err());
    }

    #[test]
    fn only_links_to_the_fork_without_an_install_action() {
        let sample = r#"{"tag_name":"frustless-v1.1.0","html_url":"https://example.org/other","assets":[{"name":"package.rpm"}]}"#;
        let next = parse_github_release_json(sample, "1.0.0");
        assert!(next.update_available);
        assert_eq!(
            next.release_url.as_deref(),
            Some("https://github.com/Bilazzzz/FRustless-KDE/releases")
        );
        assert!(!parse_github_release_json(sample, "1.1.0").update_available);
    }
    #[test]
    fn the_notes_shown_end_before_the_first_section() {
        let notes = "Thanks all.\n\n- fades\n- playlists\n\n## New\n\n- details";
        assert_eq!(summarize_notes(notes), "Thanks all.\n- fades\n- playlists");
        assert_eq!(
            summarize_notes("## Fixed\n- a\n## Changed\n- b"),
            "- a\n- b"
        );
    }
}
