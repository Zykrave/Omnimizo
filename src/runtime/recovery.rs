//! Crash-recovery journal for pending native shell modifications.
//!
//! Before Omnimizo modifies the taskbar or shell it records the captured original values and
//! the active feature IDs in a small JSON journal under local application data. A clean exit
//! marks the journal clean; if the process dies unexpectedly, the next launch sees an
//! unclean journal, force-restores the recorded originals, disables the formerly active
//! features, and enters session safe mode.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::platform::shell_settings::ShellSettingsSnapshot;
use crate::platform::taskbar::TaskbarSnapshot;
use crate::platform::taskbar_behavior::BehaviorSnapshot;

/// Schema version written into the recovery journal.
pub const RECOVERY_JOURNAL_VERSION: u32 = 1;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors produced while reading or writing the recovery journal.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecoveryError {
    /// Filesystem operation failed.
    #[error("recovery journal I/O failed: {0}")]
    Io(String),
    /// Journal JSON could not be parsed.
    #[error("recovery journal failed to parse: {0}")]
    Parse(String),
    /// Journal could not be serialized.
    #[error("recovery journal could not be serialized: {0}")]
    Serialize(String),
}

/// Identity of the Omnimizo session that wrote the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionInfo {
    /// Process identifier that owned the session.
    pub pid: u32,
    /// Omnimizo version that owned the session.
    pub app_version: String,
    /// Unix timestamp in seconds when the session started.
    pub started_unix_secs: u64,
}

/// Serializable engine state captured for crash recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EngineSnapshots {
    /// Taskbar appearance modifications.
    pub taskbar: TaskbarSnapshot,
    /// Taskbar behavior registry and appbar modifications.
    pub behavior: BehaviorSnapshot,
    /// Start menu and File Explorer registry modifications.
    pub shell_settings: ShellSettingsSnapshot,
}

impl EngineSnapshots {
    /// Whether no engine reported any applied modification.
    pub fn is_empty(&self) -> bool {
        self.taskbar.is_empty() && self.behavior.is_empty() && self.shell_settings.is_empty()
    }
}

/// Journal record used to detect unclean shutdowns and restore captured originals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryJournal {
    /// Journal schema version.
    pub journal_version: u32,
    /// Set to `true` only after an orderly restore during shutdown.
    pub clean_shutdown: bool,
    /// Session metadata for diagnostics.
    pub session: SessionInfo,
    /// Feature IDs that were active when the journal was last written.
    pub active_features: Vec<String>,
    /// Captured original values for every engine that may have modified Windows.
    pub engines: EngineSnapshots,
}

impl Default for RecoveryJournal {
    fn default() -> Self {
        Self {
            journal_version: RECOVERY_JOURNAL_VERSION,
            clean_shutdown: false,
            session: SessionInfo::default(),
            active_features: Vec::new(),
            engines: EngineSnapshots::default(),
        }
    }
}

impl RecoveryJournal {
    /// Start a new unclean session journal for the current process.
    pub fn begin_session(active_features: Vec<String>, engines: EngineSnapshots) -> Self {
        let started_unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        Self {
            journal_version: RECOVERY_JOURNAL_VERSION,
            clean_shutdown: false,
            session: SessionInfo {
                pid: std::process::id(),
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                started_unix_secs,
            },
            active_features,
            engines,
        }
    }

    /// Replace the tracked state while keeping the session identity.
    pub fn update(&mut self, active_features: Vec<String>, engines: EngineSnapshots) {
        self.active_features = active_features;
        self.engines = engines;
        self.clean_shutdown = false;
    }

    /// Mark the journal as cleanly shut down.
    pub fn mark_clean(&mut self) {
        self.clean_shutdown = true;
    }
}

/// Why the current session is running in safe mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeModeOrigin {
    /// The user launched Omnimizo with `--safe-mode`.
    CommandLine,
    /// The previous session ended without cleaning up its shell modifications.
    CrashRecovery,
}

/// Session-level safe-mode state shown in the interface and enforced by the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeModeInfo {
    /// Why safe mode is active.
    pub origin: SafeModeOrigin,
    /// Short explanation shown in the banner and diagnostics.
    pub message: String,
    /// Feature IDs that were disabled while recovering from an unclean shutdown.
    pub recovered_features: Vec<String>,
}

impl SafeModeInfo {
    /// Safe mode requested with the `--safe-mode` command-line flag.
    pub fn command_line() -> Self {
        Self {
            origin: SafeModeOrigin::CommandLine,
            message: "Omnimizo was started with --safe-mode. Shell modifications are suppressed and feature changes are locked until you leave safe mode.".into(),
            recovered_features: Vec::new(),
        }
    }

    /// Safe mode entered because the previous session ended unexpectedly.
    pub fn crash_recovery(recovered_features: Vec<String>) -> Self {
        Self {
            origin: SafeModeOrigin::CrashRecovery,
            message: "The previous session ended before Omnimizo could restore Windows. Captured original values were restored where possible, previously active features were disabled, and shell modifications are locked for this session.".into(),
            recovered_features,
        }
    }

    /// Whether this safe mode was triggered automatically by crash recovery.
    pub fn is_crash_recovery(&self) -> bool {
        self.origin == SafeModeOrigin::CrashRecovery
    }
}

/// Persistent store for the recovery journal with atomic replacement.
#[derive(Debug, Clone)]
pub struct RecoveryJournalStore {
    path: PathBuf,
}

impl RecoveryJournalStore {
    /// Create a store for the given journal path.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Journal file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read the journal, or `None` when the file does not exist.
    pub fn load(&self) -> Result<Option<RecoveryJournal>, RecoveryError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => {
                let journal: RecoveryJournal = serde_json::from_str(&text)
                    .map_err(|error| RecoveryError::Parse(error.to_string()))?;
                Ok(Some(journal))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(RecoveryError::Io(error.to_string())),
        }
    }

    /// Atomically write the journal, creating its parent directory when needed.
    pub fn write(&self, journal: &RecoveryJournal) -> Result<(), RecoveryError> {
        let mut text = serde_json::to_string_pretty(journal)
            .map_err(|error| RecoveryError::Serialize(error.to_string()))?;
        text.push('\n');
        write_atomic(&self.path, text.as_bytes())
            .map_err(|error| RecoveryError::Io(error.to_string()))
    }

    /// Remove the journal if it exists.
    pub fn clear(&self) -> Result<(), RecoveryError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(RecoveryError::Io(error.to_string())),
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("recovery-journal.json");
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".{file_name}.tmp-{}-{counter}", std::process::id()));

    let result = (|| -> io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_round_trips_through_store() {
        let dir = std::env::temp_dir().join(format!(
            "omnimizo-recovery-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let store = RecoveryJournalStore::new(dir.join("recovery-journal.json"));

        assert!(store.load().expect("missing journal loads").is_none());

        let journal = RecoveryJournal::begin_session(
            vec!["taskbar.appearance".into()],
            EngineSnapshots::default(),
        );
        assert!(!journal.clean_shutdown);
        assert_eq!(journal.journal_version, RECOVERY_JOURNAL_VERSION);
        assert_eq!(journal.session.pid, std::process::id());

        store.write(&journal).expect("write journal");
        let loaded = store.load().expect("load journal").expect("journal exists");
        assert_eq!(loaded, journal);

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_shutdown_can_be_marked_and_observed() {
        let mut journal = RecoveryJournal::begin_session(Vec::new(), EngineSnapshots::default());
        journal.mark_clean();
        assert!(journal.clean_shutdown);
    }

    #[test]
    fn corrupted_journal_reports_parse_error() {
        let dir = std::env::temp_dir().join(format!(
            "omnimizo-recovery-corrupt-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("recovery-journal.json");
        fs::write(&path, "{ not json").expect("write corrupted journal");
        let store = RecoveryJournalStore::new(&path);

        let error = store.load().expect_err("corrupted journal must fail");
        assert!(matches!(error, RecoveryError::Parse(_)));
        store.clear().expect("clear corrupted journal");
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
