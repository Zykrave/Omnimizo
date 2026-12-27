//! Windows build detection and compatibility classification.
//!
//! Omnimizo supports Windows 11 24H2 (build 26100) and 25H2 (build 26200) as tested
//! baselines. Builds newer than 25H2 are treated as "newer, feature checks required":
//! the application can start, but each shell feature must probe compatibility itself.

/// Windows 11 24H2 base build number.
pub const BUILD_24H2: u32 = 26_100;
/// Windows 11 25H2 base build number.
pub const BUILD_25H2: u32 = 26_200;

/// Windows version information read from the registry on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsVersion {
    /// Major version (10 for Windows 11).
    pub major: u32,
    /// Minor version (0 for Windows 11).
    pub minor: u32,
    /// Build number, for example 26100.
    pub build: u32,
    /// Update build revision (UBR) when available.
    pub revision: Option<u32>,
    /// Release label such as "24H2" when available.
    pub display_version: Option<String>,
}

impl WindowsVersion {
    /// Full version string such as `10.0.26100.1234`.
    pub fn number(&self) -> String {
        match self.revision {
            Some(revision) => format!("{}.{}.{}.{}", self.major, self.minor, self.build, revision),
            None => format!("{}.{}.{}", self.major, self.minor, self.build),
        }
    }
}

/// High-level support classification for the current machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupportTier {
    /// A tested baseline release.
    Supported {
        /// Human-readable release label.
        release: &'static str,
    },
    /// Newer than the newest baseline; features must probe compatibility individually.
    NewerBuild {
        /// Newest tested baseline build.
        baseline: u32,
    },
    /// Requirements are not met.
    Unsupported {
        /// Plain-language reason shown to the user.
        reason: String,
    },
}

impl SupportTier {
    /// Short status label for the UI.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Supported { .. } => "Supported",
            Self::NewerBuild { .. } => "Newer build - feature checks required",
            Self::Unsupported { .. } => "Unsupported",
        }
    }

    /// Whether Omnimizo may start and offer features on this machine.
    pub fn is_supported(&self) -> bool {
        !matches!(self, Self::Unsupported { .. })
    }

    /// Extra explanation for the UI.
    pub fn detail(&self) -> String {
        match self {
            Self::Supported { release } => format!("{release} is a tested baseline."),
            Self::NewerBuild { baseline } => format!(
                "This Windows build is newer than the tested baseline (build {baseline}). Individual shell features will check compatibility before changing anything."
            ),
            Self::Unsupported { reason } => reason.clone(),
        }
    }
}

/// Result of checking the operating system and architecture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatibilityReport {
    /// Detected Windows version, or `None` when not running on Windows.
    pub version: Option<WindowsVersion>,
    /// Architecture the executable was built for.
    pub architecture: &'static str,
    /// Support classification.
    pub tier: SupportTier,
}

impl CompatibilityReport {
    /// Whether the OS and architecture are acceptable for Omnimizo.
    pub fn is_supported(&self) -> bool {
        self.tier.is_supported()
    }

    /// Compact environment description such as `Windows 11 24H2 (10.0.26100.1234) · x86_64`.
    pub fn environment_label(&self) -> String {
        match &self.version {
            Some(version) => {
                let family = if version.major == 10 && version.minor == 0 && version.build >= 22_000
                {
                    "Windows 11"
                } else {
                    "Windows"
                };
                let release = version
                    .display_version
                    .as_deref()
                    .map(|label| format!(" {label}"))
                    .unwrap_or_default();
                format!(
                    "{family}{release} (build {}) · {}",
                    version.number(),
                    self.architecture
                )
            }
            None => format!("Not running on Windows · {}", self.architecture),
        }
    }
}

/// Classify a detected version. Split from detection so every branch is unit-testable.
pub fn classify(
    version: Option<&WindowsVersion>,
    arch_supported: bool,
    architecture: &'static str,
) -> CompatibilityReport {
    let tier = if !arch_supported {
        SupportTier::Unsupported {
            reason: format!("Windows x64 is required; this build targets {architecture}."),
        }
    } else {
        match version {
            None => SupportTier::Unsupported {
                reason:
                    "Windows 11 is required; this platform does not provide Windows shell APIs."
                        .into(),
            },
            Some(version) if version.major != 10 || version.minor != 0 => {
                SupportTier::Unsupported {
                    reason: format!(
                        "Windows 11 is required (detected Windows {}.{} build {}).",
                        version.major, version.minor, version.build
                    ),
                }
            }
            Some(version) if version.build < BUILD_24H2 => SupportTier::Unsupported {
                reason: format!(
                    "Windows 11 24H2 (build {BUILD_24H2}) or newer is required; build {} is not supported.",
                    version.build
                ),
            },
            Some(version) if version.build == BUILD_24H2 => SupportTier::Supported {
                release: "Windows 11 24H2",
            },
            Some(version) if version.build == BUILD_25H2 => SupportTier::Supported {
                release: "Windows 11 25H2",
            },
            Some(_) => SupportTier::NewerBuild {
                baseline: BUILD_25H2,
            },
        }
    };

    CompatibilityReport {
        version: version.cloned(),
        architecture,
        tier,
    }
}

/// Detect the current environment and classify it.
pub fn detect_compatibility() -> CompatibilityReport {
    let architecture = std::env::consts::ARCH;
    let arch_supported = cfg!(target_arch = "x86_64");

    #[cfg(windows)]
    let version = read_windows_version();
    #[cfg(not(windows))]
    let version = None;

    classify(version.as_ref(), arch_supported, architecture)
}

#[cfg(windows)]
fn read_windows_version() -> Option<WindowsVersion> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RegGetValueW};
    use windows::core::{PCWSTR, w};

    const KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");

    let major = read_reg_dword(KEY, w!("CurrentMajorVersionNumber"))?;
    let minor = read_reg_dword(KEY, w!("CurrentMinorVersionNumber")).unwrap_or(0);
    let build: u32 = read_reg_string(KEY, w!("CurrentBuildNumber"))?
        .trim()
        .parse()
        .ok()?;
    let revision = read_reg_dword(KEY, w!("UBR"));
    let display_version = read_reg_string(KEY, w!("DisplayVersion"));

    Some(WindowsVersion {
        major,
        minor,
        build,
        revision,
        display_version,
    })
}

#[cfg(windows)]
fn read_reg_string(subkey: windows::core::PCWSTR, value: windows::core::PCWSTR) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    let mut size: u32 = 0;
    // SAFETY: The registry key and value names are static NUL-terminated strings. A null data
    // pointer with a valid size pointer asks RegGetValueW for the required byte count.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size == 0 {
        return None;
    }

    let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut capacity = u32::try_from(buffer.len().checked_mul(2)?).ok()?;
    // SAFETY: `buffer` is writable for `capacity` bytes and lives for the duration of the
    // call. `capacity` is passed by pointer so the API can report the bytes written.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut capacity),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }

    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..len]).ok()
}

#[cfg(windows)]
fn read_reg_dword(subkey: windows::core::PCWSTR, value: windows::core::PCWSTR) -> Option<u32> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};

    let mut data: u32 = 0;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).ok()?;
    // SAFETY: `data` is a valid writable u32 and `size` correctly describes its size.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(build: u32) -> WindowsVersion {
        WindowsVersion {
            major: 10,
            minor: 0,
            build,
            revision: Some(1),
            display_version: None,
        }
    }

    #[test]
    fn build_before_24h2_is_unsupported() {
        let report = classify(Some(&version(22_631)), true, "x86_64");
        assert!(matches!(report.tier, SupportTier::Unsupported { .. }));
        assert!(!report.is_supported());
    }

    #[test]
    fn build_26100_is_supported_as_24h2() {
        let report = classify(Some(&version(BUILD_24H2)), true, "x86_64");
        assert_eq!(
            report.tier,
            SupportTier::Supported {
                release: "Windows 11 24H2"
            }
        );
    }

    #[test]
    fn build_26200_is_supported_as_25h2() {
        let report = classify(Some(&version(BUILD_25H2)), true, "x86_64");
        assert_eq!(
            report.tier,
            SupportTier::Supported {
                release: "Windows 11 25H2"
            }
        );
    }

    #[test]
    fn newer_build_requires_feature_checks() {
        let report = classify(Some(&version(27_000)), true, "x86_64");
        assert_eq!(
            report.tier,
            SupportTier::NewerBuild {
                baseline: BUILD_25H2
            }
        );
        assert!(report.is_supported());
    }

    #[test]
    fn non_x64_architecture_is_unsupported() {
        let report = classify(Some(&version(BUILD_25H2)), false, "aarch64");
        assert!(matches!(report.tier, SupportTier::Unsupported { .. }));
    }

    #[test]
    fn missing_windows_version_is_unsupported() {
        let report = classify(None, true, "x86_64");
        assert!(matches!(report.tier, SupportTier::Unsupported { .. }));
    }

    #[test]
    fn environment_label_contains_build_and_architecture() {
        let report = classify(Some(&version(BUILD_24H2)), true, "x86_64");
        let label = report.environment_label();
        assert!(label.contains("26100"));
        assert!(label.contains("x86_64"));
    }
}
