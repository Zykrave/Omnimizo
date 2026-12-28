//! Manual update checks against the public GitHub releases API.
//!
//! Omnimizo never downloads or installs updates on its own. A check runs on a background
//! thread, compares the latest release tag with the running version, and reports either
//! "up to date" or a link the user can open in their browser. The default is off; startup
//! checks only run when the user opts in, and Settings always exposes a manual check.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use serde::Deserialize;

/// Public endpoint for the newest non-draft GitHub release.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Zykrave/Omnimizo/releases/latest";

/// A release returned by the GitHub API after validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRelease {
    /// Release tag without a leading `v`.
    pub version: String,
    /// Browser URL for the release notes.
    pub html_url: String,
    /// Optional release notes body.
    pub notes: String,
}

/// Result of comparing the running version with the latest published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// No check has been requested in this session.
    Idle,
    /// A background check is in progress.
    Checking,
    /// The running build is current (or newer than the published release).
    UpToDate {
        /// Running version.
        current: String,
        /// Newest published version.
        latest: String,
        /// Browser URL for the newest release.
        release_url: String,
    },
    /// A newer release is available. Nothing is downloaded automatically.
    Available {
        /// Running version.
        current: String,
        /// Newer published version.
        latest: String,
        /// Browser URL where the user can read notes and download.
        release_url: String,
        /// Release notes supplied by the release.
        notes: String,
    },
    /// The check could not complete.
    Failed {
        /// Human-readable failure reason.
        message: String,
    },
}

impl UpdateState {
    /// Whether a check is currently running.
    pub fn is_checking(&self) -> bool {
        matches!(self, Self::Checking)
    }

    /// Build the result of a successful network check.
    pub fn from_release(current: &str, release: LatestRelease) -> Self {
        let latest = normalize_version(&release.version);
        match (parse_semver(current), parse_semver(&latest)) {
            (Some(current_parts), Some(latest_parts)) if latest_parts > current_parts => {
                Self::Available {
                    current: current.to_owned(),
                    latest,
                    release_url: release.html_url,
                    notes: release.notes,
                }
            }
            (Some(_), Some(_)) => Self::UpToDate {
                current: current.to_owned(),
                latest,
                release_url: release.html_url,
            },
            _ => Self::Failed {
                message: format!(
                    "could not compare the running version ({current}) with release tag \"{}\"",
                    release.version
                ),
            },
        }
    }
}

#[derive(Debug, Deserialize)]
struct ReleasePayload {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
}

/// Start a background update check. The receiver yields the network result once.
pub fn check_in_background() -> Receiver<Result<LatestRelease, String>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(check_latest_release());
    });
    receiver
}

/// Fetch and parse the latest release using WinHTTP.
pub fn check_latest_release() -> Result<LatestRelease, String> {
    let body = http::get(LATEST_RELEASE_URL)?;
    parse_release(&body)
}

/// Parse the GitHub release JSON payload.
pub fn parse_release(body: &str) -> Result<LatestRelease, String> {
    let payload: ReleasePayload = serde_json::from_str(body)
        .map_err(|error| format!("the release service returned an unexpected response: {error}"))?;
    if payload.draft {
        return Err("the release service returned a draft release".into());
    }
    if payload.tag_name.trim().is_empty() {
        return Err("the latest release has no tag".into());
    }
    if payload.html_url.trim().is_empty() {
        return Err("the latest release has no page URL".into());
    }
    Ok(LatestRelease {
        version: normalize_version(&payload.tag_name),
        html_url: payload.html_url,
        notes: payload.body.unwrap_or_default(),
    })
}

fn normalize_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .split(['+', '-'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let normalized = normalize_version(raw);
    let mut parts = normalized.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[cfg(windows)]
mod http {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts,
    };
    use windows::core::{PCWSTR, w};

    const HOST: PCWSTR = w!("api.github.com");
    const PATH: PCWSTR = w!("/repos/Zykrave/Omnimizo/releases/latest");
    const AGENT: PCWSTR = w!("Omnimizo");
    const ACCEPT_HEADER: &str = "Accept: application/vnd.github+json\r\n";

    /// Minimal blocking HTTPS GET. The returned body is limited to 1 MiB.
    pub(super) fn get(url: &str) -> Result<String, String> {
        if url != super::LATEST_RELEASE_URL {
            return Err("only the Omnimizo release endpoint may be requested".into());
        }

        // SAFETY: `WinHttpOpen` takes static agent and null proxy strings and returns either a
        // valid session handle or null. Every non-null handle below is closed exactly once.
        let session = unsafe {
            WinHttpOpen(
                AGENT,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        if session.is_null() {
            return Err("could not initialize WinHTTP".into());
        }
        let result = request(session);
        // SAFETY: `session` was returned by WinHttpOpen and is closed once here.
        unsafe {
            let _ = WinHttpCloseHandle(session);
        }
        result
    }

    fn request(session: *mut c_void) -> Result<String, String> {
        // SAFETY: `session` is a live WinHTTP session handle.
        unsafe {
            let _ = WinHttpSetTimeouts(session, 5_000, 8_000, 8_000, 10_000);
        }
        // SAFETY: `session` is live, HOST is a static NUL-terminated string, and the port is
        // the standard HTTPS port.
        let connect = unsafe { WinHttpConnect(session, HOST, INTERNET_DEFAULT_HTTPS_PORT, 0) };
        if connect.is_null() {
            return Err("could not connect to GitHub for the update check".into());
        }
        let result = request_on_connection(connect);
        // SAFETY: `connect` was returned by WinHttpConnect and is closed once here.
        unsafe {
            let _ = WinHttpCloseHandle(connect);
        }
        result
    }

    fn request_on_connection(connect: *mut c_void) -> Result<String, String> {
        // SAFETY: `connect` is a live WinHTTP connection handle. Method and path are static
        // NUL-terminated strings; no accept-types array is supplied.
        let request = unsafe {
            WinHttpOpenRequest(
                connect,
                w!("GET"),
                PATH,
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if request.is_null() {
            return Err("could not create the update request".into());
        }
        let result = request_on_handle(request);
        // SAFETY: `request` was returned by WinHttpOpenRequest and is closed once here.
        unsafe {
            let _ = WinHttpCloseHandle(request);
        }
        result
    }

    fn request_on_handle(request: *mut c_void) -> Result<String, String> {
        // Ask WinHTTP to follow GitHub's normal redirects, for example if the repository is
        // renamed, while keeping the same short timeout budgets.
        let redirect = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS.to_le_bytes();
        // SAFETY: `request` is live and `redirect` is a valid 4-byte option buffer for the
        // duration of the call.
        unsafe {
            let _ = WinHttpSetOption(
                Some(request.cast_const()),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&redirect),
            );
        }

        let headers: Vec<u16> = ACCEPT_HEADER.encode_utf16().collect();
        // SAFETY: `request` is live and `headers` is a valid UTF-16 buffer for the duration
        // of the call.
        unsafe {
            let _ = WinHttpAddRequestHeaders(request, &headers, WINHTTP_ADDREQ_FLAG_ADD);
        }

        // SAFETY: `request` is live; no optional body or extra headers are provided.
        unsafe {
            WinHttpSendRequest(request, None, None, 0, 0, 0)
                .map_err(|error| format!("could not send the update request: {error}"))?;
            WinHttpReceiveResponse(request, null_mut())
                .map_err(|error| format!("could not read the update response: {error}"))?;
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        // SAFETY: `request` is live and `status` is a valid writable u32 buffer of the
        // declared length.
        unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut status_len,
                null_mut(),
            )
            .map_err(|error| format!("could not read the update response status: {error}"))?;
        }
        if status != 200 {
            return Err(match status {
                403 | 429 => "GitHub rate-limited the update check; try again later.".to_owned(),
                404 => "no published Omnimizo release was found on GitHub yet.".to_owned(),
                other => format!("the release service returned HTTP {other}"),
            });
        }

        let mut body = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let mut read: u32 = 0;
            // SAFETY: `request` is live and `buffer` is a valid writable array; `read`
            // receives the byte count.
            unsafe {
                WinHttpReadData(
                    request,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                )
                .map_err(|error| format!("could not read the update response body: {error}"))?;
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > 1024 * 1024 {
                return Err("the update response was unexpectedly large".into());
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }
        String::from_utf8(body).map_err(|_| "the update response was not valid UTF-8".into())
    }
}

#[cfg(not(windows))]
mod http {
    pub(super) fn get(_url: &str) -> Result<String, String> {
        Err("update checks require Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_payload_parses_and_normalizes_tag() {
        let body = r#"{
            "tag_name": "v1.2.3",
            "html_url": "https://github.com/Zykrave/Omnimizo/releases/tag/v1.2.3",
            "body": "Notes",
            "draft": false
        }"#;
        let release = parse_release(body).expect("parse release");
        assert_eq!(release.version, "1.2.3");
        assert_eq!(release.notes, "Notes");
        assert!(release.html_url.ends_with("/v1.2.3"));
    }

    #[test]
    fn draft_release_is_rejected() {
        let body = r#"{"tag_name":"v2.0.0","html_url":"https://example.test","draft":true}"#;
        assert!(parse_release(body).is_err());
    }

    #[test]
    fn newer_release_is_available_but_not_downloaded() {
        let release = LatestRelease {
            version: "1.4.0".into(),
            html_url: "https://example.test/release".into(),
            notes: "Changes".into(),
        };
        assert_eq!(
            UpdateState::from_release("1.0.0", release),
            UpdateState::Available {
                current: "1.0.0".into(),
                latest: "1.4.0".into(),
                release_url: "https://example.test/release".into(),
                notes: "Changes".into(),
            }
        );
    }

    #[test]
    fn same_or_older_release_is_up_to_date() {
        let release = LatestRelease {
            version: "v1.0.0".into(),
            html_url: "https://example.test/release".into(),
            notes: String::new(),
        };
        assert!(matches!(
            UpdateState::from_release("1.0.0", release.clone()),
            UpdateState::UpToDate { .. }
        ));
        assert!(matches!(
            UpdateState::from_release("1.1.0", release),
            UpdateState::UpToDate { .. }
        ));
    }

    #[test]
    fn malformed_versions_report_a_comparison_failure() {
        let release = LatestRelease {
            version: "nightly".into(),
            html_url: "https://example.test/release".into(),
            notes: String::new(),
        };
        assert!(matches!(
            UpdateState::from_release("1.0.0", release),
            UpdateState::Failed { .. }
        ));
    }
}
