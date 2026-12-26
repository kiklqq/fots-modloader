//! SDK logging configuration types and zero-dependency TOML parser/serializer.

use crate::mod_dir::{current_mod_log_file, DEFAULT_LOG_FILENAME};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::Level;

use super::{
    ExternalLogSink, LOG_LEVEL_DEBUG, LOG_LEVEL_ERROR, LOG_LEVEL_INFO, LOG_LEVEL_TRACE,
    LOG_LEVEL_WARN,
};

/// Log output format controlled by `Mods\data\sdk\config.toml`.
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub enum LogFormat {
    /// Single-line structured JSON Lines (`{"ts_ms":...,"tid":...,"lvl":...}`). Default.
    #[default]
    JsonLines,
    /// Human-readable bracketed plain text.
    PlainText,
}

impl LogFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::JsonLines => "jsonl",
            Self::PlainText => "text",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "jsonl" | "json" | "jsonlines" | "json_lines" => Some(Self::JsonLines),
            "text" | "plain" | "plaintext" | "plain_text" => Some(Self::PlainText),
            _ => None,
        }
    }

    pub(super) fn to_u8(self) -> u8 {
        match self {
            Self::JsonLines => 0,
            Self::PlainText => 1,
        }
    }

    pub(super) fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::PlainText,
            _ => Self::JsonLines,
        }
    }
}

/// Log rotation policy controlled by `fots-sdk`.
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub enum LogRotation {
    /// Keep only `latest.log` (truncate on startup). Default policy.
    #[default]
    LatestOnly,
    /// Rotate previous `latest.log` to `prev.log` before truncating `latest.log`.
    KeepPrev,
}

impl LogRotation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LatestOnly => "latest_only",
            Self::KeepPrev => "keep_prev",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "latest_only" | "latest" | "truncate" => Some(Self::LatestOnly),
            "keep_prev" | "prev" | "rotate" => Some(Self::KeepPrev),
            _ => None,
        }
    }
}

/// SDK-wide logging configuration persisted at `Mods\data\sdk\config.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkLogConfig {
    pub format: LogFormat,
    pub rotation: LogRotation,
    pub dedup: bool,
    pub default_level: Level,
    pub levels: BTreeMap<String, Level>,
}

impl Default for SdkLogConfig {
    fn default() -> Self {
        let mut levels = BTreeMap::new();
        levels.insert("sdk".to_string(), Level::INFO);
        levels.insert("portable".to_string(), Level::INFO);
        levels.insert("profiler".to_string(), Level::INFO);
        levels.insert("multiplayer".to_string(), Level::INFO);
        Self {
            format: LogFormat::JsonLines,
            rotation: LogRotation::LatestOnly,
            dedup: true,
            default_level: Level::INFO,
            levels,
        }
    }
}

/// Configuration for [`super::init_tracing`].
#[derive(Clone)]
pub struct LogConfig {
    pub mod_name: String,
    pub file_path: PathBuf,
    pub rotation: LogRotation,
    pub format: LogFormat,
    pub dedup: bool,
    pub max_level: Level,
    pub levels: BTreeMap<String, Level>,
    pub external_sink: Option<ExternalLogSink>,
}

impl LogConfig {
    /// Build default config for the calling plugin (`Mods\logs\<stem>\latest.log`, `LatestOnly`).
    pub fn for_current_mod(mod_name: impl Into<String>) -> Result<Self, String> {
        Ok(Self {
            mod_name: mod_name.into(),
            file_path: current_mod_log_file(Some(DEFAULT_LOG_FILENAME))?,
            rotation: LogRotation::LatestOnly,
            format: LogFormat::JsonLines,
            dedup: true,
            max_level: Level::INFO,
            levels: BTreeMap::new(),
            external_sink: None,
        })
    }

    /// Build default config for `Mods\logs\sdk\latest.log`.
    pub fn for_sdk(mods_dir: &Path) -> Self {
        Self {
            mod_name: "sdk".to_string(),
            file_path: mods_dir.join("logs").join("sdk").join(DEFAULT_LOG_FILENAME),
            rotation: LogRotation::LatestOnly,
            format: LogFormat::JsonLines,
            dedup: true,
            max_level: Level::INFO,
            levels: BTreeMap::new(),
            external_sink: None,
        }
    }

    /// Build SDK log configuration from a loaded [`SdkLogConfig`] targeting `Mods\logs\sdk\latest.log`.
    pub fn from_sdk_config(
        mods_dir: &Path,
        cfg: &SdkLogConfig,
        external_sink: Option<ExternalLogSink>,
    ) -> Self {
        Self {
            mod_name: "sdk".to_string(),
            file_path: mods_dir.join("logs").join("sdk").join(DEFAULT_LOG_FILENAME),
            rotation: cfg.rotation,
            format: cfg.format,
            dedup: cfg.dedup,
            max_level: cfg.default_level,
            levels: cfg.levels.clone(),
            external_sink,
        }
    }
}

/// Return the canonical SDK config path (`<mods_dir>\data\sdk\config.toml`).
pub fn sdk_config_path(mods_dir: &Path) -> PathBuf {
    mods_dir.join("data").join("sdk").join("config.toml")
}

/// Parse a level name (case-insensitive: `trace`, `debug`, `info`, `warn`/`warning`, `error`/`err`).
pub fn parse_level(s: &str) -> Option<Level> {
    match s.trim().to_ascii_lowercase().as_str() {
        "trace" => Some(Level::TRACE),
        "debug" => Some(Level::DEBUG),
        "info" => Some(Level::INFO),
        "warn" | "warning" => Some(Level::WARN),
        "error" | "err" => Some(Level::ERROR),
        _ => None,
    }
}

/// Lowercase string representation of [`Level`] for TOML serialization.
pub fn level_to_lower(level: Level) -> &'static str {
    match level {
        Level::TRACE => "trace",
        Level::DEBUG => "debug",
        Level::INFO => "info",
        Level::WARN => "warn",
        Level::ERROR => "error",
    }
}

/// Uppercase string representation of [`Level`] for log lines.
pub fn level_to_upper(level: Level) -> &'static str {
    match level {
        Level::TRACE => "TRACE",
        Level::DEBUG => "DEBUG",
        Level::INFO => "INFO",
        Level::WARN => "WARN",
        Level::ERROR => "ERROR",
    }
}

/// Convert a [`Level`] to the `0=TRACE..4=ERROR` external sink severity scale.
pub fn level_to_sink_u32(level: Level) -> u32 {
    match level {
        Level::TRACE => LOG_LEVEL_TRACE,
        Level::DEBUG => LOG_LEVEL_DEBUG,
        Level::INFO => LOG_LEVEL_INFO,
        Level::WARN => LOG_LEVEL_WARN,
        Level::ERROR => LOG_LEVEL_ERROR,
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

fn unquote_toml_token(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() < 2 {
        return trimmed.to_string();
    }
    if trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        return out;
    }
    if trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    trimmed.to_string()
}

fn parse_toml_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// Parse an [`SdkLogConfig`] from a TOML string. Missing or invalid fields fall back to defaults.
pub fn parse_sdk_config(text: &str) -> SdkLogConfig {
    let mut cfg = SdkLogConfig::default();
    let mut saw_levels_section = false;
    let mut parsed_levels: BTreeMap<String, Level> = BTreeMap::new();
    let mut section = String::new();

    let clean = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for raw_line in clean.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            if section == "levels" {
                saw_levels_section = true;
            }
            continue;
        }
        let Some((k_raw, v_raw)) = line.split_once('=') else {
            continue;
        };
        let key = unquote_toml_token(k_raw).trim().to_ascii_lowercase();
        let val = unquote_toml_token(v_raw);
        if key.is_empty() {
            continue;
        }

        if section.is_empty() {
            match key.as_str() {
                "format" => {
                    if let Some(f) = LogFormat::parse(&val) {
                        cfg.format = f;
                    }
                }
                "rotation" => {
                    if let Some(r) = LogRotation::parse(&val) {
                        cfg.rotation = r;
                    }
                }
                "dedup" => {
                    if let Some(b) = parse_toml_bool(&val) {
                        cfg.dedup = b;
                    }
                }
                "default_level" => {
                    if let Some(lvl) = parse_level(&val) {
                        cfg.default_level = lvl;
                    }
                }
                _ => {}
            }
        } else if section == "levels" {
            if let Some(lvl) = parse_level(&val) {
                parsed_levels.insert(key, lvl);
            }
        }
    }

    if saw_levels_section {
        cfg.levels = parsed_levels;
    }
    cfg
}

fn format_toml_key(key: &str) -> String {
    let bare_ok = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if bare_ok {
        key.to_string()
    } else {
        let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    }
}

/// Render an [`SdkLogConfig`] into a clean, documented TOML string.
pub fn format_sdk_config(cfg: &SdkLogConfig) -> String {
    let mut out = String::with_capacity(512);
    out.push_str("# FoTS SDK Logging Configuration\n");
    out.push_str("# Managed by fots-sdk and modloader.dll\n\n");
    out.push_str("# Output format: \"jsonl\" (default) or \"text\"\n");
    let _ = writeln!(out, "format = \"{}\"", cfg.format.as_str());
    out.push_str("# Rotation policy: \"latest_only\" (default) or \"keep_prev\"\n");
    let _ = writeln!(out, "rotation = \"{}\"", cfg.rotation.as_str());
    out.push_str("# Deduplicate consecutive identical log messages\n");
    let _ = writeln!(out, "dedup = {}", cfg.dedup);
    out.push_str(
        "# Global default level: \"trace\" | \"debug\" | \"info\" | \"warn\" | \"error\"\n",
    );
    let _ = writeln!(
        out,
        "default_level = \"{}\"",
        level_to_lower(cfg.default_level)
    );
    out.push_str("\n[levels]\n");
    out.push_str("# Per-mod minimum log level overrides\n");
    for (mod_name, level) in &cfg.levels {
        let _ = writeln!(
            out,
            "{} = \"{}\"",
            format_toml_key(mod_name),
            level_to_lower(*level)
        );
    }
    out
}

/// Save `cfg` to `<mods_dir>\data\sdk\config.toml`, creating parent directories as needed.
pub fn save_sdk_config(mods_dir: &Path, cfg: &SdkLogConfig) -> Result<(), String> {
    let path = sdk_config_path(mods_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create sdk config dir {}: {e}", parent.display()))?;
    }
    let body = format_sdk_config(cfg);
    fs::write(&path, body)
        .map_err(|e| format!("failed to write sdk config {}: {e}", path.display()))
}

/// Load `<mods_dir>\data\sdk\config.toml`, or create it with documented defaults if missing.
pub fn load_or_create_sdk_config(mods_dir: &Path) -> SdkLogConfig {
    let path = sdk_config_path(mods_dir);
    if path.exists() {
        if let Ok(text) = fs::read_to_string(&path) {
            return parse_sdk_config(&text);
        }
    }
    let defaults = SdkLogConfig::default();
    let _ = save_sdk_config(mods_dir, &defaults);
    defaults
}
