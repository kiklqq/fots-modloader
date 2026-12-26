use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_POLICY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock_global_policy() -> std::sync::MutexGuard<'static, ()> {
    TEST_POLICY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos))
}

/// Minimal strict RFC 8259 JSON object validator for zero-dep unit tests.
fn is_valid_json_object(input: &str) -> bool {
    fn skip_ws(b: &[u8], i: &mut usize) {
        while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\r' | b'\n') {
            *i += 1;
        }
    }
    fn parse_str(b: &[u8], i: &mut usize) -> bool {
        if *i >= b.len() || b[*i] != b'"' {
            return false;
        }
        *i += 1;
        while *i < b.len() {
            let c = b[*i];
            *i += 1;
            if c == b'"' {
                return true;
            }
            if c < 0x20 {
                return false;
            }
            if c == b'\\' {
                if *i >= b.len() {
                    return false;
                }
                let esc = b[*i];
                *i += 1;
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => {
                        if *i + 4 > b.len() || !b[*i..*i + 4].iter().all(|x| x.is_ascii_hexdigit())
                        {
                            return false;
                        }
                        *i += 4;
                    }
                    _ => return false,
                }
            }
        }
        false
    }
    fn parse_num(b: &[u8], i: &mut usize) -> bool {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > start
    }
    fn parse_val(b: &[u8], i: &mut usize) -> bool {
        skip_ws(b, i);
        if *i >= b.len() {
            return false;
        }
        match b[*i] {
            b'"' => parse_str(b, i),
            b'{' => parse_obj(b, i),
            b'0'..=b'9' => parse_num(b, i),
            _ => false,
        }
    }
    fn parse_obj(b: &[u8], i: &mut usize) -> bool {
        skip_ws(b, i);
        if *i >= b.len() || b[*i] != b'{' {
            return false;
        }
        *i += 1;
        skip_ws(b, i);
        if *i < b.len() && b[*i] == b'}' {
            *i += 1;
            return true;
        }
        loop {
            skip_ws(b, i);
            if !parse_str(b, i) {
                return false;
            }
            skip_ws(b, i);
            if *i >= b.len() || b[*i] != b':' {
                return false;
            }
            *i += 1;
            if !parse_val(b, i) {
                return false;
            }
            skip_ws(b, i);
            if *i >= b.len() {
                return false;
            }
            match b[*i] {
                b',' => *i += 1,
                b'}' => {
                    *i += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    let bytes = input.as_bytes();
    let mut idx = 0;
    parse_obj(bytes, &mut idx) && {
        skip_ws(bytes, &mut idx);
        idx == bytes.len()
    }
}

#[test]
fn latest_only_truncates_previous_content_without_creating_prev_log() {
    let dir = unique_temp_dir("fots_sdk_logging_test");
    let _ = fs::remove_dir_all(&dir);
    let latest = dir.join("latest.log");
    {
        let mut f = prepare_log_file(&latest, LogRotation::LatestOnly).unwrap();
        writeln!(f, "old run line").unwrap();
    }
    {
        let mut f = prepare_log_file(&latest, LogRotation::LatestOnly).unwrap();
        writeln!(f, "new run line").unwrap();
    }
    let body = fs::read_to_string(&latest).unwrap();
    assert!(!body.contains("old run line"));
    assert!(body.contains("new run line"));
    assert!(!dir.join("prev.log").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn keep_prev_rotates_latest_to_prev_log() {
    let dir = unique_temp_dir("fots_sdk_logging_prev_test");
    let _ = fs::remove_dir_all(&dir);
    let latest = dir.join("latest.log");
    {
        let mut f = prepare_log_file(&latest, LogRotation::KeepPrev).unwrap();
        writeln!(f, "first run").unwrap();
    }
    {
        let mut f = prepare_log_file(&latest, LogRotation::KeepPrev).unwrap();
        writeln!(f, "second run").unwrap();
    }
    assert!(
        fs::read_to_string(dir.join("prev.log"))
            .unwrap()
            .contains("first run")
    );
    assert!(fs::read_to_string(&latest).unwrap().contains("second run"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sdk_config_auto_creates_and_roundtrips_toml() {
    let mods_dir = unique_temp_dir("fots_sdk_cfg_test");
    let _ = fs::remove_dir_all(&mods_dir);

    let created = load_or_create_sdk_config(&mods_dir);
    let cfg_file = sdk_config_path(&mods_dir);
    assert!(cfg_file.is_file(), "config.toml must be auto-created");
    assert_eq!(created.format, LogFormat::JsonLines);
    assert_eq!(created.rotation, LogRotation::LatestOnly);
    assert!(created.dedup);
    assert_eq!(created.default_level, Level::INFO);
    assert_eq!(created.levels.get("sdk"), Some(&Level::INFO));
    assert_eq!(created.levels.get("portable"), Some(&Level::INFO));
    assert_eq!(created.levels.get("profiler"), Some(&Level::INFO));
    assert_eq!(created.levels.get("multiplayer"), Some(&Level::INFO));

    let mut custom = created;
    custom.format = LogFormat::PlainText;
    custom.rotation = LogRotation::KeepPrev;
    custom.dedup = false;
    custom.default_level = Level::WARN;
    custom.levels.insert("sdk".to_string(), Level::DEBUG);
    custom
        .levels
        .insert("multiplayer".to_string(), Level::TRACE);
    custom.levels.insert("custom-mod".to_string(), Level::ERROR);
    save_sdk_config(&mods_dir, &custom).unwrap();

    let reloaded = load_or_create_sdk_config(&mods_dir);
    assert_eq!(reloaded, custom);

    let manual = r#"
        # top comment
        format = "jsonl" # inline comment
        rotation = 'keep_prev'
        dedup = true
        default_level = "debug"

        [levels]
        sdk = "trace" # per-mod comment
        "portable" = "warn"
    "#;
    let parsed = parse_sdk_config(manual);
    assert_eq!(parsed.format, LogFormat::JsonLines);
    assert_eq!(parsed.rotation, LogRotation::KeepPrev);
    assert!(parsed.dedup);
    assert_eq!(parsed.default_level, Level::DEBUG);
    assert_eq!(parsed.levels.get("sdk"), Some(&Level::TRACE));
    assert_eq!(parsed.levels.get("portable"), Some(&Level::WARN));

    let _ = fs::remove_dir_all(&mods_dir);
}

#[test]
fn jsonl_line_escapes_special_chars_and_emits_valid_single_line_json() {
    let fields = vec![
        ("peer".to_string(), "7".to_string()),
        ("note".to_string(), "a\"b\\c\nd".to_string()),
    ];
    let line = format_jsonl_line(
        1234,
        99,
        "WARN",
        "sdk",
        "loader",
        "path \"C:\\Mods\\a\"\nline2\t\x08\x0C\x01end",
        &fields,
    );
    assert!(!line.contains('\n'), "JSONL must be single-line: {line}");
    assert!(
        !line.contains('\r'),
        "JSONL must not contain raw CR: {line}"
    );
    assert!(line.starts_with(
        "{\"ts_ms\":1234,\"tid\":99,\"lvl\":\"WARN\",\"mod\":\"sdk\",\"tag\":\"loader\",\"msg\":"
    ));
    assert!(line.contains("\\\"C:\\\\Mods\\\\a\\\"\\nline2\\t\\b\\f\\u0001end"));
    assert!(line.contains("\"fields\":{\"peer\":\"7\",\"note\":\"a\\\"b\\\\c\\nd\"}"));
    assert!(line.ends_with('}'));
    assert!(is_valid_json_object(&line), "invalid JSONL: {line}");

    let simple = format_jsonl_line(5, 1, "INFO", "portable", "portable", "ready", &[]);
    assert_eq!(
        simple,
        r#"{"ts_ms":5,"tid":1,"lvl":"INFO","mod":"portable","tag":"portable","msg":"ready"}"#
    );
    assert!(is_valid_json_object(&simple), "invalid JSONL: {simple}");
}

#[test]
fn per_mod_level_filter_overrides_default_and_clears_cleanly() {
    let _guard = lock_global_policy();
    set_max_level(Level::INFO);
    clear_mod_level("alpha_filter_test");
    assert_eq!(effective_level("alpha_filter_test"), Level::INFO);

    set_mod_level("Alpha_Filter_Test", Level::TRACE);
    assert_eq!(effective_level("alpha_filter_test"), Level::TRACE);
    assert!(should_emit(Level::TRACE, "alpha_filter_test"));
    assert!(!should_emit(Level::TRACE, "beta_filter_test"));

    set_mod_level("alpha_filter_test", Level::ERROR);
    assert!(!should_emit(Level::WARN, "alpha_filter_test"));
    assert!(should_emit(Level::ERROR, "alpha_filter_test"));

    clear_mod_level("alpha_filter_test");
    assert_eq!(effective_level("alpha_filter_test"), Level::INFO);
}

#[test]
fn sdk_tracing_subscriber_writes_jsonl_and_deduplicates_lines() {
    let _guard = lock_global_policy();
    let dir = unique_temp_dir("fots_sdk_tracing_sub");
    let _ = fs::remove_dir_all(&dir);
    let latest = dir.join("latest.log");
    let mut levels = BTreeMap::new();
    levels.insert("sdk-test".to_string(), Level::DEBUG);
    levels.insert("noisy-mod".to_string(), Level::ERROR);

    let cfg = LogConfig {
        mod_name: "sdk-test".to_string(),
        file_path: latest.clone(),
        rotation: LogRotation::LatestOnly,
        format: LogFormat::JsonLines,
        dedup: true,
        max_level: Level::DEBUG,
        levels,
        external_sink: None,
    };
    let actual_path = init_tracing(cfg).unwrap();
    set_log_format(LogFormat::JsonLines);
    set_dedup_enabled(true);
    set_mod_level("sdk-test", Level::DEBUG);
    set_mod_level("noisy-mod", Level::ERROR);

    tracing::info!(peer = 7, "hello tracing");
    tracing::debug!("debug line");

    for _ in 0..4 {
        log_structured(Level::INFO, "sdk-test", "loader", "repeated ping");
    }
    log_structured(Level::WARN, "noisy-mod", "noisy-mod", "should be filtered");
    log_structured(
        Level::ERROR,
        "noisy-mod",
        "noisy-mod",
        "critical noisy error",
    );
    flush_sync();

    let body = fs::read_to_string(&actual_path).unwrap();
    assert!(body.contains("\"msg\":\"hello tracing\""), "got: {body}");
    assert!(body.contains("\"peer\":\"7\""), "got: {body}");
    assert!(body.contains("\"msg\":\"debug line\""), "got: {body}");
    assert!(
        body.contains("previous message repeated 3x"),
        "expected JSONL dedup summary line, got: {body}"
    );
    assert!(
        !body.contains("should be filtered"),
        "per-mod ERROR filter must drop WARN, got: {body}"
    );
    assert!(
        body.contains("critical noisy error"),
        "per-mod ERROR filter must emit ERROR, got: {body}"
    );

    for line in body.lines().filter(|l| !l.trim().is_empty()) {
        assert!(
            is_valid_json_object(line),
            "invalid JSONL line emitted: {line}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
