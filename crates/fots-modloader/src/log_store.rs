//! Thread-safe live log ring buffer (1,024 entries), filter/search helpers, and runtime
//! `Mods\data\sdk\config.toml` management shared between `fots-loader`, `HostApi::log`,
//! and the DX11 F9 overlay's `Logs` tab.

use fots_modloader_sdk::logging::{self, Level, SdkLogConfig};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

/// Maximum number of log entries retained in the live overlay ring buffer.
pub const LOG_RING_CAPACITY: usize = 1024;

/// Numeric severity levels stored in [`LogEntry::level`] (`0=TRACE..4=ERROR`).
pub const LVL_TRACE: u8 = 0;
pub const LVL_DEBUG: u8 = 1;
pub const LVL_INFO: u8 = 2;
pub const LVL_WARN: u8 = 3;
pub const LVL_ERROR: u8 = 4;

/// Single structured log record retained in the live ring buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub seq: u64,
    pub ts_ms: u64,
    pub tid: u32,
    pub level: u8,
    pub source: String,
    pub message: String,
}

impl LogEntry {
    /// Short uppercase severity label for UI display and clipboard copy.
    pub fn level_label(level: u8) -> &'static str {
        match level {
            LVL_TRACE => "TRACE",
            LVL_DEBUG => "DEBUG",
            LVL_INFO => "INFO",
            LVL_WARN => "WARN",
            LVL_ERROR => "ERROR",
            _ => "INFO",
        }
    }

    /// Format this entry into a single monospace display / clipboard line.
    pub fn format_line(&self) -> String {
        format!(
            "[{:08}ms][tid={}][{:5}][{}] {}",
            self.ts_ms,
            self.tid,
            Self::level_label(self.level),
            self.source,
            self.message
        )
    }
}

/// Filter specification for the live `Logs` tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter {
    /// `None` = All sources; `Some(src)` = case-insensitive exact match on `entry.source`.
    pub source: Option<String>,
    /// Minimum severity (`0=TRACE..4=ERROR`).
    pub min_level: u8,
    /// Case-insensitive substring query matching `source` or `message`.
    pub search: String,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self {
            source: None,
            min_level: LVL_TRACE,
            search: String::new(),
        }
    }
}

/// Thread-safe bounded ring buffer with a lock-free sequence/revision counter.
pub struct LogRing {
    capacity: usize,
    entries: Mutex<VecDeque<LogEntry>>,
    next_seq: AtomicU64,
    revision: AtomicU64,
}

impl LogRing {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: Mutex::new(VecDeque::with_capacity(cap.min(1024))),
            next_seq: AtomicU64::new(0),
            revision: AtomicU64::new(0),
        }
    }

    /// Push a new entry into the ring buffer, evicting the oldest entry if full.
    pub fn push(
        &self,
        ts_ms: u64,
        tid: u32,
        level: u8,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> u64 {
        let seq = self.next_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let entry = LogEntry {
            seq,
            ts_ms,
            tid,
            level: level.min(LVL_ERROR),
            source: source.into(),
            message: message.into(),
        };
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= self.capacity {
            guard.pop_front();
        }
        guard.push_back(entry);
        self.revision.fetch_add(1, Ordering::Release);
        seq
    }

    /// Remove all buffered entries and bump the revision counter so the UI refreshes.
    pub fn clear(&self) {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Monotonic count of entries ever pushed (useful for detecting newly arrived lines).
    pub fn latest_seq(&self) -> u64 {
        self.next_seq.load(Ordering::Acquire)
    }

    /// Monotonic mutation counter incremented on every push and clear.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Non-blocking snapshot for the DX11 render thread. Returns `None` if lock is contended.
    pub fn try_snapshot(&self) -> Option<(u64, Vec<LogEntry>)> {
        let guard = self.entries.try_lock().ok()?;
        let rev = self.revision.load(Ordering::Acquire);
        Some((rev, guard.iter().cloned().collect()))
    }

    /// Blocking snapshot of all buffered entries in chronological order.
    pub fn snapshot(&self) -> Vec<LogEntry> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }
}

/// Filter `entries` by source, minimum severity level, and Unicode case-insensitive substring search.
pub fn filter_entries<'a>(entries: &'a [LogEntry], filter: &LogFilter) -> Vec<&'a LogEntry> {
    let needle = filter.search.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| {
            if e.level < filter.min_level {
                return false;
            }
            if let Some(src) = filter.source.as_deref() {
                if !e.source.eq_ignore_ascii_case(src) {
                    return false;
                }
            }
            if !needle.is_empty() {
                let in_msg = e.message.to_lowercase().contains(&needle);
                let in_src = e.source.to_lowercase().contains(&needle);
                if !in_msg && !in_src {
                    return false;
                }
            }
            true
        })
        .collect()
}

/// Collect sorted distinct `source` values currently present in `entries`.
pub fn distinct_sources(entries: &[LogEntry]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for entry in entries {
        if !entry.source.is_empty() {
            set.insert(entry.source.clone());
        }
    }
    set.into_iter().collect()
}

/// Format filtered entries as newline-separated text suitable for clipboard copy.
pub fn format_entries_for_copy(entries: &[&LogEntry]) -> String {
    let mut out = String::with_capacity(entries.len() * 80);
    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&entry.format_line());
    }
    out
}

/// Map a plugin/loader log tag to its canonical mod key in `Mods\data\sdk\config.toml`.
pub fn infer_mod_name(tag: &str) -> String {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return "sdk".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "loader" | "bootstrap" | "plugins" | "overlay" | "hooks" | "lifecycle" | "host-api"
        | "hook-api" | "guard_ffi" | "veh" | "sdk" => "sdk".to_string(),
        "portable" | "fots_portable" => "portable".to_string(),
        "profiler" | "fots_profiler" => "profiler".to_string(),
        "multiplayer" | "mp" => "multiplayer".to_string(),
        s if s.starts_with("mp-") => "multiplayer".to_string(),
        _ => {
            let prefix = lower.split([':', '/']).next().unwrap_or(&lower).trim();
            if prefix.is_empty() {
                "plugin".to_string()
            } else {
                prefix.to_string()
            }
        }
    }
}

/// Convert a [`Level`] to the `0=TRACE..4=ERROR` ring level scale.
pub fn level_to_u8(level: Level) -> u8 {
    match level {
        Level::TRACE => LVL_TRACE,
        Level::DEBUG => LVL_DEBUG,
        Level::INFO => LVL_INFO,
        Level::WARN => LVL_WARN,
        Level::ERROR => LVL_ERROR,
    }
}

/// Convert a `0=TRACE..4=ERROR` value back to a [`Level`].
pub fn u8_to_level(v: u8) -> Level {
    match v {
        LVL_TRACE => Level::TRACE,
        LVL_DEBUG => Level::DEBUG,
        LVL_INFO => Level::INFO,
        LVL_WARN => Level::WARN,
        _ => Level::ERROR,
    }
}

// --- Process-Wide Live Ring & SDK Config Store ---

static GLOBAL_RING: OnceLock<LogRing> = OnceLock::new();
static MODS_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static ACTIVE_CONFIG: OnceLock<Mutex<SdkLogConfig>> = OnceLock::new();

pub fn global_ring() -> &'static LogRing {
    GLOBAL_RING.get_or_init(|| LogRing::new(LOG_RING_CAPACITY))
}

fn mods_dir_cell() -> &'static Mutex<Option<PathBuf>> {
    MODS_DIR.get_or_init(|| Mutex::new(None))
}

fn active_config_cell() -> &'static Mutex<SdkLogConfig> {
    ACTIVE_CONFIG.get_or_init(|| Mutex::new(SdkLogConfig::default()))
}

/// Store the resolved `Mods` directory and loaded [`SdkLogConfig`] at loader startup.
pub fn init(mods_dir: &Path, cfg: SdkLogConfig) {
    {
        let mut dir = mods_dir_cell().lock().unwrap_or_else(|e| e.into_inner());
        *dir = Some(mods_dir.to_path_buf());
    }
    {
        let mut stored = active_config_cell()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *stored = cfg;
    }
}

/// Return a clone of the currently active [`SdkLogConfig`].
pub fn current_config() -> SdkLogConfig {
    active_config_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Update the active [`SdkLogConfig`] in memory and apply it live to `fots_modloader_sdk::logging`.
pub fn update_config(cfg: SdkLogConfig) {
    logging::apply_sdk_config(&cfg);
    let mut stored = active_config_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *stored = cfg;
}

/// Apply `cfg` live and persist it to `Mods\data\sdk\config.toml`.
pub fn save_current_config(cfg: &SdkLogConfig) -> Result<PathBuf, String> {
    update_config(cfg.clone());
    let maybe_dir = mods_dir_cell()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(dir) = maybe_dir else {
        return Err("Mods directory not initialized".to_string());
    };
    logging::save_sdk_config(&dir, cfg)?;
    Ok(logging::sdk_config_path(&dir))
}

/// Push a log record directly into the global live ring buffer.
pub fn push_entry(level: u8, source: &str, message: &str) -> u64 {
    let ts_ms = logging::elapsed_ms();
    let tid = unsafe { GetCurrentThreadId() };
    global_ring().push(ts_ms, tid, level, source, message)
}

/// External sink passed to [`fots_modloader_sdk::logging::LogConfig::external_sink`].
pub fn external_log_sink(level: u32, mod_name: &str, target: &str, message: &str) {
    let source = if !target.is_empty() {
        target
    } else if !mod_name.is_empty() {
        mod_name
    } else {
        "sdk"
    };
    let ts_ms = logging::elapsed_ms();
    let tid = unsafe { GetCurrentThreadId() };
    global_ring().push(
        ts_ms,
        tid,
        (level.min(LVL_ERROR as u32)) as u8,
        source,
        message,
    );
}

/// Return the monotonic mutation counter of the global live ring buffer.
pub fn revision() -> u64 {
    global_ring().revision()
}

/// Return the total count of entries pushed into the global live ring buffer.
pub fn latest_seq() -> u64 {
    global_ring().latest_seq()
}

/// Non-blocking snapshot of the global live ring buffer for the DX11 render thread.
pub fn try_snapshot() -> Option<(u64, Vec<LogEntry>)> {
    global_ring().try_snapshot()
}

/// Clear all entries in the global live ring buffer.
pub fn clear() {
    global_ring().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_enforces_capacity_and_tracks_sequence_and_clear() {
        let ring = LogRing::new(1024);
        assert_eq!(ring.latest_seq(), 0);
        assert_eq!(ring.revision(), 0);

        for i in 0..1200u64 {
            let seq = ring.push(i * 10, 42, LVL_INFO, "loader", format!("msg-{i}"));
            assert_eq!(seq, i + 1);
        }

        assert_eq!(ring.latest_seq(), 1200);
        assert_eq!(ring.revision(), 1200);

        let snap = ring.snapshot();
        assert_eq!(snap.len(), 1024);
        // Oldest 176 entries (seq 1..=176) evicted; first remaining is seq 177 ("msg-176").
        assert_eq!(snap.first().unwrap().seq, 177);
        assert_eq!(snap.first().unwrap().message, "msg-176");
        assert_eq!(snap.last().unwrap().seq, 1200);
        assert_eq!(snap.last().unwrap().message, "msg-1199");

        ring.clear();
        assert!(ring.snapshot().is_empty());
        assert_eq!(ring.revision(), 1201);
        assert_eq!(ring.latest_seq(), 1200);
    }

    #[test]
    fn filter_by_source_min_level_and_case_insensitive_search() {
        let ring = LogRing::new(16);
        ring.push(10, 1, LVL_TRACE, "loader", "fine trace");
        ring.push(20, 1, LVL_DEBUG, "portable", "Redirected SavePath");
        ring.push(30, 2, LVL_INFO, "profiler", "FPS stable at 120");
        ring.push(40, 2, LVL_WARN, "multiplayer", "Packet timeout on peer 3");
        ring.push(50, 3, LVL_ERROR, "portable", "Failed to open SAVEPATH");

        let all = ring.snapshot();
        assert_eq!(
            distinct_sources(&all),
            vec!["loader", "multiplayer", "portable", "profiler"]
        );

        // Min level WARN -> 2 entries
        let warn_filter = LogFilter {
            source: None,
            min_level: LVL_WARN,
            search: String::new(),
        };
        let warns = filter_entries(&all, &warn_filter);
        assert_eq!(warns.len(), 2);
        assert_eq!(warns[0].source, "multiplayer");
        assert_eq!(warns[1].source, "portable");

        // Source filter "portable" + case-insensitive search "savepath"
        let combined = LogFilter {
            source: Some("portable".to_string()),
            min_level: LVL_DEBUG,
            search: "savepath".to_string(),
        };
        let hits = filter_entries(&all, &combined);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].level, LVL_DEBUG);
        assert_eq!(hits[1].level, LVL_ERROR);

        // Search also matches source name
        let src_search = LogFilter {
            source: None,
            min_level: LVL_TRACE,
            search: "PROFILER".to_string(),
        };
        let src_hits = filter_entries(&all, &src_search);
        assert_eq!(src_hits.len(), 1);
        assert_eq!(src_hits[0].source, "profiler");

        let copied = format_entries_for_copy(&hits);
        assert!(copied.contains("[DEBUG][portable] Redirected SavePath"));
        assert!(copied.contains("[ERROR][portable] Failed to open SAVEPATH"));
    }

    #[test]
    fn infer_mod_name_maps_loader_and_plugin_tags() {
        assert_eq!(infer_mod_name("loader"), "sdk");
        assert_eq!(infer_mod_name("bootstrap"), "sdk");
        assert_eq!(infer_mod_name("overlay"), "sdk");
        assert_eq!(infer_mod_name("portable"), "portable");
        assert_eq!(infer_mod_name("profiler"), "profiler");
        assert_eq!(infer_mod_name("multiplayer"), "multiplayer");
        assert_eq!(infer_mod_name("mp-sync"), "multiplayer");
        assert_eq!(infer_mod_name("mp-avatar"), "multiplayer");
        assert_eq!(infer_mod_name("MyMod:net"), "mymod");
    }

    #[test]
    fn filter_entries_supports_case_insensitive_cyrillic_search() {
        let ring = LogRing::new(8);
        ring.push(10, 1, LVL_INFO, "multiplayer", "Привет, мир! Ёж");
        let all = ring.snapshot();
        let filter = LogFilter {
            source: None,
            min_level: LVL_INFO,
            search: "ПРИВЕТ".to_string(),
        };
        let hits = filter_entries(&all, &filter);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].message.contains("Ёж"));
    }

    #[test]
    fn save_current_config_updates_runtime_and_writes_toml() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let mods_dir = std::env::temp_dir().join(format!(
            "fots_loader_log_cfg_test_{}_{}",
            std::process::id(),
            stamp
        ));
        let _ = std::fs::remove_dir_all(&mods_dir);

        let mut cfg = logging::load_or_create_sdk_config(&mods_dir);
        init(&mods_dir, cfg.clone());

        cfg.format = logging::LogFormat::PlainText;
        cfg.dedup = false;
        cfg.default_level = Level::DEBUG;
        cfg.levels.insert("profiler".to_string(), Level::TRACE);

        let saved_path = save_current_config(&cfg).expect("save_current_config");
        assert!(saved_path.is_file());
        assert_eq!(logging::log_format(), logging::LogFormat::PlainText);
        assert!(!logging::dedup_enabled());
        assert_eq!(logging::effective_level("profiler"), Level::TRACE);

        let reloaded = logging::load_or_create_sdk_config(&mods_dir);
        assert_eq!(reloaded, cfg);

        // Restore defaults for other tests in the process.
        update_config(SdkLogConfig::default());
        let _ = std::fs::remove_dir_all(&mods_dir);
    }
}
