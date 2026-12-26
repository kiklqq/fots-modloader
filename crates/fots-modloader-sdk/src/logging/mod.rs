//! SDK-managed `tracing` logging, `Mods\data\sdk\config.toml` configuration, JSONL/text output,
//! rotation (`latest.log` default), non-blocking file writer, spam deduplication, per-mod runtime
//! level filtering, and emergency synchronous crash flush.

mod config;
mod format;
#[cfg(test)]
mod tests;

pub use config::{
    format_sdk_config, level_to_lower, level_to_sink_u32, level_to_upper,
    load_or_create_sdk_config, parse_level, parse_sdk_config, save_sdk_config, sdk_config_path,
    LogConfig, LogFormat, LogRotation, SdkLogConfig,
};
pub use format::format_jsonl_line;
pub use tracing::Level;

use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use format::{flush_repeats, write_record, WriterRecord};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

/// Numeric severity constants passed to [`ExternalLogSink`] (`0=TRACE..4=ERROR`).
pub const LOG_LEVEL_TRACE: u32 = 0;
pub const LOG_LEVEL_DEBUG: u32 = 1;
pub const LOG_LEVEL_INFO: u32 = 2;
pub const LOG_LEVEL_WARN: u32 = 3;
pub const LOG_LEVEL_ERROR: u32 = 4;

/// Optional external sink (e.g., F9 overlay live ring buffer).
///
/// `level` uses `0=TRACE, 1=DEBUG, 2=INFO, 3=WARN, 4=ERROR` ([`LOG_LEVEL_TRACE`]..[`LOG_LEVEL_ERROR`]).
pub type ExternalLogSink = fn(level: u32, mod_name: &str, target: &str, message: &str);

enum WriterMsg {
    Record(WriterRecord),
    Flush(Sender<()>),
}

struct RuntimePolicy {
    default_level: Level,
    levels: BTreeMap<String, Level>,
}

impl Default for RuntimePolicy {
    fn default() -> Self {
        Self {
            default_level: Level::INFO,
            levels: BTreeMap::new(),
        }
    }
}

struct LoggerState {
    mod_name: String,
    start: Instant,
    max_level: AtomicU8,
    tx: Sender<WriterMsg>,
    file_path: PathBuf,
    emergency_lock: Mutex<()>,
    external_sink: Option<ExternalLogSink>,
    dropped_lines: AtomicUsize,
}

static STATE: OnceLock<LoggerState> = OnceLock::new();
static POLICY: OnceLock<RwLock<RuntimePolicy>> = OnceLock::new();
static ACTIVE_FORMAT: AtomicU8 = AtomicU8::new(0); // 0 = JsonLines, 1 = PlainText
static ACTIVE_DEDUP: AtomicBool = AtomicBool::new(true);

fn policy() -> &'static RwLock<RuntimePolicy> {
    POLICY.get_or_init(|| RwLock::new(RuntimePolicy::default()))
}

fn level_to_u8(level: Level) -> u8 {
    match level {
        Level::ERROR => 1,
        Level::WARN => 2,
        Level::INFO => 3,
        Level::DEBUG => 4,
        Level::TRACE => 5,
    }
}

fn should_emit(level: Level, mod_name: &str) -> bool {
    level_to_u8(level) <= level_to_u8(effective_level(mod_name))
}

/// Return whether [`init_tracing`] has been initialized in this process.
pub fn is_initialized() -> bool {
    STATE.get().is_some()
}

/// Return elapsed milliseconds since [`init_tracing`] started (`0` if uninitialized).
pub fn elapsed_ms() -> u64 {
    STATE
        .get()
        .map(|s| s.start.elapsed().as_millis() as u64)
        .unwrap_or(0)
}

/// Apply the configured rotation policy and open/truncate `path`.
pub fn prepare_log_file(path: &Path, rotation: LogRotation) -> Result<File, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create log dir {}: {e}", parent.display()))?;
    }
    if rotation == LogRotation::KeepPrev && path.exists() {
        let prev = path.with_file_name("prev.log");
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(path, &prev);
    }
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|e| format!("failed to open log {}: {e}", path.display()))
}

fn writer_loop(mut file: File, rx: Receiver<WriterMsg>) {
    let mut last_rec: Option<WriterRecord> = None;
    let mut repeat_count: usize = 0;

    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(WriterMsg::Record(rec)) => {
                let dedup = dedup_enabled();
                if dedup {
                    if let Some(prev) = last_rec.as_mut() {
                        if prev.same_content(&rec) {
                            prev.ts_ms = rec.ts_ms;
                            prev.tid = rec.tid;
                            repeat_count += 1;
                            continue;
                        }
                    }
                }
                flush_repeats(&mut file, &last_rec, &mut repeat_count);
                write_record(&mut file, &rec, log_format());
                last_rec = if dedup { Some(rec) } else { None };
            }
            Ok(WriterMsg::Flush(ack)) => {
                flush_repeats(&mut file, &last_rec, &mut repeat_count);
                let _ = file.flush();
                let _ = file.sync_data();
                let _ = ack.send(());
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                flush_repeats(&mut file, &last_rec, &mut repeat_count);
                let _ = file.flush();
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                flush_repeats(&mut file, &last_rec, &mut repeat_count);
                let _ = file.flush();
                break;
            }
        }
    }
}

struct FieldCollector {
    message: String,
    fields: Vec<(String, String)>,
}

impl FieldCollector {
    fn new() -> Self {
        Self {
            message: String::new(),
            fields: Vec::new(),
        }
    }

    fn sink_message(&self) -> String {
        if self.fields.is_empty() {
            return self.message.clone();
        }
        let mut out = self.message.clone();
        if !out.is_empty() {
            out.push_str(" | ");
        }
        for (idx, (k, v)) in self.fields.iter().enumerate() {
            if idx > 0 {
                out.push(' ');
            }
            let _ = write!(out, "{k}={v}");
        }
        out
    }
}

impl Visit for FieldCollector {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(&mut self.message, "{value:?}");
        } else {
            self.fields
                .push((field.name().to_string(), format!("{value:?}")));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            self.fields
                .push((field.name().to_string(), value.to_string()));
        }
    }
}

fn dispatch_record(
    state: &LoggerState,
    level: Level,
    mod_name: &str,
    target: &str,
    msg: String,
    fields: Vec<(String, String)>,
    sink_msg: &str,
) {
    if let Some(sink) = state.external_sink {
        sink(level_to_sink_u32(level), mod_name, target, sink_msg);
    }

    let rec = WriterRecord {
        ts_ms: state.start.elapsed().as_millis(),
        tid: unsafe { GetCurrentThreadId() },
        level: level_to_upper(level),
        mod_name: mod_name.to_string(),
        target: target.to_string(),
        msg,
        fields,
    };

    match state.tx.try_send(WriterMsg::Record(rec)) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
            state.dropped_lines.fetch_add(1, Ordering::Relaxed);
        }
    }

    if level == Level::ERROR {
        flush_sync();
    }
}

struct SdkTracingSubscriber;

impl Subscriber for SdkTracingSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let Some(state) = STATE.get() else {
            return false;
        };
        should_emit(*metadata.level(), &state.mod_name)
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let Some(state) = STATE.get() else {
            return;
        };
        let meta = event.metadata();
        let level = *meta.level();
        if !should_emit(level, &state.mod_name) {
            return;
        }

        let mut collector = FieldCollector::new();
        event.record(&mut collector);
        let sink_msg = collector.sink_message();

        dispatch_record(
            state,
            level,
            &state.mod_name,
            meta.target(),
            collector.message,
            collector.fields,
            &sink_msg,
        );
    }

    fn enter(&self, _span: &Id) {}
    fn exit(&self, _span: &Id) {}
}

fn update_policy_levels(default_level: Level, levels: &BTreeMap<String, Level>) {
    let mut p = policy().write().unwrap_or_else(|e| e.into_inner());
    p.default_level = default_level;
    p.levels = levels
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), *v))
        .collect();
}

/// Initialize the SDK-managed `tracing` subscriber once for the current DLL.
pub fn init_tracing(cfg: LogConfig) -> Result<PathBuf, String> {
    ACTIVE_FORMAT.store(cfg.format.to_u8(), Ordering::Release);
    ACTIVE_DEDUP.store(cfg.dedup, Ordering::Release);
    update_policy_levels(cfg.max_level, &cfg.levels);

    if let Some(existing) = STATE.get() {
        existing
            .max_level
            .store(level_to_u8(cfg.max_level), Ordering::Release);
        return Ok(existing.file_path.clone());
    }

    let file = prepare_log_file(&cfg.file_path, cfg.rotation)?;
    let (tx, rx) = bounded::<WriterMsg>(2048);

    std::thread::Builder::new()
        .name(format!("fots-log-{}", cfg.mod_name))
        .spawn(move || writer_loop(file, rx))
        .map_err(|e| format!("failed to spawn log thread: {e}"))?;

    let path_out = cfg.file_path.clone();
    let _ = STATE.set(LoggerState {
        mod_name: cfg.mod_name,
        start: Instant::now(),
        max_level: AtomicU8::new(level_to_u8(cfg.max_level)),
        tx,
        file_path: cfg.file_path,
        emergency_lock: Mutex::new(()),
        external_sink: cfg.external_sink,
        dropped_lines: AtomicUsize::new(0),
    });

    let _ = tracing::subscriber::set_global_default(SdkTracingSubscriber);
    Ok(path_out)
}

/// Emit a structured log entry through the unified SDK writer and optional external sink,
/// applying runtime per-mod level filtering (`effective_level(mod_name)`).
pub fn log_structured(level: Level, mod_name: &str, target: &str, msg: &str) {
    let Some(state) = STATE.get() else {
        return;
    };
    if !should_emit(level, mod_name) {
        return;
    }
    dispatch_record(
        state,
        level,
        mod_name,
        target,
        msg.to_string(),
        Vec::new(),
        msg,
    );
}

/// Change the active global default max level dynamically at runtime (zero restart).
pub fn set_max_level(level: Level) {
    {
        let mut p = policy().write().unwrap_or_else(|e| e.into_inner());
        p.default_level = level;
    }
    if let Some(state) = STATE.get() {
        state.max_level.store(level_to_u8(level), Ordering::Release);
    }
}

/// Set a per-mod runtime minimum log level override (case-insensitive mod key).
pub fn set_mod_level(mod_name: &str, level: Level) {
    let mut p = policy().write().unwrap_or_else(|e| e.into_inner());
    p.levels.insert(mod_name.to_ascii_lowercase(), level);
}

/// Remove a per-mod runtime level override so `mod_name` falls back to `default_level`.
pub fn clear_mod_level(mod_name: &str) {
    let mut p = policy().write().unwrap_or_else(|e| e.into_inner());
    p.levels.remove(&mod_name.to_ascii_lowercase());
}

/// Return the effective active minimum [`Level`] for `mod_name` (override or global default).
pub fn effective_level(mod_name: &str) -> Level {
    let p = policy().read().unwrap_or_else(|e| e.into_inner());
    let key = mod_name.to_ascii_lowercase();
    p.levels.get(&key).copied().unwrap_or(p.default_level)
}

/// Change the active file output format (`JsonLines` / `PlainText`) at runtime.
pub fn set_log_format(format: LogFormat) {
    ACTIVE_FORMAT.store(format.to_u8(), Ordering::Release);
}

/// Read the active file output format.
pub fn log_format() -> LogFormat {
    LogFormat::from_u8(ACTIVE_FORMAT.load(Ordering::Acquire))
}

/// Toggle consecutive duplicate line suppression at runtime.
pub fn set_dedup_enabled(enabled: bool) {
    ACTIVE_DEDUP.store(enabled, Ordering::Release);
}

/// Return whether consecutive duplicate line suppression is enabled.
pub fn dedup_enabled() -> bool {
    ACTIVE_DEDUP.load(Ordering::Acquire)
}

/// Apply all live runtime settings from an [`SdkLogConfig`] immediately (zero restart).
pub fn apply_sdk_config(cfg: &SdkLogConfig) {
    set_log_format(cfg.format);
    set_dedup_enabled(cfg.dedup);
    update_policy_levels(cfg.default_level, &cfg.levels);
    if let Some(state) = STATE.get() {
        state
            .max_level
            .store(level_to_u8(cfg.default_level), Ordering::Release);
    }
}

/// Synchronously flush all queued log entries to disk (called on `ERROR`, panic, or shutdown).
pub fn flush_sync() {
    let Some(state) = STATE.get() else {
        return;
    };
    let (ack_tx, ack_rx) = bounded::<()>(1);
    if state.tx.try_send(WriterMsg::Flush(ack_tx)).is_ok() {
        let _ = ack_rx.recv_timeout(Duration::from_millis(250));
    }
}

/// Emergency direct append used inside VEH / crash handlers when the writer thread may be frozen.
pub fn emergency_log_line(line: &str) {
    let Some(state) = STATE.get() else {
        return;
    };
    let _guard = state
        .emergency_lock
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let rendered = if log_format() == LogFormat::JsonLines && !line.trim_start().starts_with('{') {
        let tid = unsafe { GetCurrentThreadId() };
        format_jsonl_line(
            state.start.elapsed().as_millis(),
            tid,
            "ERROR",
            &state.mod_name,
            "emergency",
            line,
            &[],
        )
    } else {
        line.to_string()
    };
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&state.file_path)
    {
        let _ = writeln!(f, "{rendered}");
        let _ = f.flush();
        let _ = f.sync_data();
    }
}
