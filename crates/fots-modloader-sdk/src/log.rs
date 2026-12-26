//! Thread-safe per-line flushed file logger.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

struct LogState {
    file: Mutex<Option<File>>,
    start: Instant,
}

static LOGGER: OnceLock<LogState> = OnceLock::new();

fn state() -> &'static LogState {
    LOGGER.get_or_init(|| LogState {
        file: Mutex::new(None),
        start: Instant::now(),
    })
}

/// Initialize (or reopen/truncate) the global log file, creating parent directories if needed.
pub fn init_log(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create log directory {}: {e}", parent.display()))?;
        }
    }
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|e| format!("failed to open log file {}: {e}", path.display()))?;

    let st = state();
    let mut guard = st.file.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(file);
    Ok(())
}

/// Write a single formatted, flushed log line with elapsed timestamp and OS thread ID.
///
/// When `fots_modloader_sdk::log::init_log` has not opened a dedicated file handle and
/// `fots_modloader_sdk::logging::init_tracing` is active, routes through [`crate::logging::log_structured`]
/// so SDK internal logs share the unified JSONL/text file writer and live overlay sink.
pub fn log_line(level: &str, tag: &str, msg: &str) {
    let st = state();
    let mut guard = st.file.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(file) = guard.as_mut() {
        let elapsed_ms = st.start.elapsed().as_millis();
        let tid = unsafe { GetCurrentThreadId() };
        let line = format!("[{elapsed_ms:08}ms][tid={tid}][{level}][{tag}] {msg}\n");
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
        return;
    }
    drop(guard);

    if crate::logging::is_initialized() {
        let lvl = crate::logging::parse_level(level).unwrap_or(crate::logging::Level::INFO);
        crate::logging::log_structured(lvl, "sdk", tag, msg);
    }
}

pub fn log_info(tag: &str, msg: impl AsRef<str>) {
    log_line("INFO", tag, msg.as_ref());
}

pub fn log_warn(tag: &str, msg: impl AsRef<str>) {
    log_line("WARN", tag, msg.as_ref());
}

pub fn log_error(tag: &str, msg: impl AsRef<str>) {
    log_line("ERROR", tag, msg.as_ref());
}

/// Flush the active log file explicitly.
pub fn flush() {
    let st = state();
    let mut guard = st.file.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(file) = guard.as_mut() {
        let _ = file.flush();
        return;
    }
    drop(guard);

    if crate::logging::is_initialized() {
        crate::logging::flush_sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn thread_safe_per_line_flush() {
        let path =
            std::env::temp_dir().join(format!("fots_sdk_log_test_{}.log", std::process::id()));
        init_log(&path).expect("init_log failed");

        let handles: Vec<_> = (0..4)
            .map(|t| {
                thread::spawn(move || {
                    for i in 0..5 {
                        log_info("test", format!("worker={t} seq={i}"));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }

        let content = fs::read_to_string(&path).expect("read log failed");
        let test_lines: Vec<&str> = content.lines().filter(|l| l.contains("[test]")).collect();
        assert_eq!(test_lines.len(), 20);
        for t in 0..4 {
            for i in 0..5 {
                let needle = format!("worker={t} seq={i}");
                assert!(content.contains(&needle), "missing {needle}");
            }
        }
        let _ = fs::remove_file(&path);
    }
}
