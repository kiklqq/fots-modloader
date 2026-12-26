//! JSONL and plain-text record formatting and file writing helpers.

use super::{log_format, LogFormat};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;

#[derive(Clone)]
pub(super) struct WriterRecord {
    pub(super) ts_ms: u128,
    pub(super) tid: u32,
    pub(super) level: &'static str,
    pub(super) mod_name: String,
    pub(super) target: String,
    pub(super) msg: String,
    pub(super) fields: Vec<(String, String)>,
}

impl WriterRecord {
    pub(super) fn same_content(&self, other: &Self) -> bool {
        self.level == other.level
            && self.mod_name == other.mod_name
            && self.target == other.target
            && self.msg == other.msg
            && self.fields == other.fields
    }
}

fn push_json_escaped(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Format a single structured log entry as a valid, single-line JSON Lines (JSONL) object.
pub fn format_jsonl_line(
    ts_ms: u128,
    tid: u32,
    level: &str,
    mod_name: &str,
    target: &str,
    msg: &str,
    fields: &[(String, String)],
) -> String {
    let mut out = String::with_capacity(96 + msg.len() + fields.len() * 24);
    let _ = write!(out, "{{\"ts_ms\":{ts_ms},\"tid\":{tid},\"lvl\":");
    push_json_escaped(&mut out, level);
    out.push_str(",\"mod\":");
    push_json_escaped(&mut out, mod_name);
    out.push_str(",\"tag\":");
    push_json_escaped(&mut out, target);
    out.push_str(",\"msg\":");
    push_json_escaped(&mut out, msg);
    if !fields.is_empty() {
        out.push_str(",\"fields\":{");
        for (idx, (k, v)) in fields.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            push_json_escaped(&mut out, k);
            out.push(':');
            push_json_escaped(&mut out, v);
        }
        out.push('}');
    }
    out.push('}');
    out
}

fn format_plain_line(rec: &WriterRecord) -> String {
    let mut out = format!(
        "[{:08}ms][tid={}][{}][{}] {}",
        rec.ts_ms, rec.tid, rec.level, rec.target, rec.msg
    );
    if !rec.fields.is_empty() {
        out.push_str(" |");
        for (k, v) in &rec.fields {
            let _ = write!(out, " {k}={v}");
        }
    }
    out
}

pub(super) fn write_record(file: &mut File, rec: &WriterRecord, fmt: LogFormat) {
    let line = match fmt {
        LogFormat::JsonLines => format_jsonl_line(
            rec.ts_ms,
            rec.tid,
            rec.level,
            &rec.mod_name,
            &rec.target,
            &rec.msg,
            &rec.fields,
        ),
        LogFormat::PlainText => format_plain_line(rec),
    };
    let _ = writeln!(file, "{line}");
}

pub(super) fn flush_repeats(file: &mut File, last_rec: &Option<WriterRecord>, count: &mut usize) {
    if *count == 0 {
        return;
    }
    let repeats = *count;
    *count = 0;
    let fmt = log_format();
    match (fmt, last_rec) {
        (LogFormat::JsonLines, Some(last)) => {
            let summary = format!("... (previous message repeated {repeats}x)");
            let fields = [("repeated".to_string(), repeats.to_string())];
            let line = format_jsonl_line(
                last.ts_ms,
                last.tid,
                last.level,
                &last.mod_name,
                &last.target,
                &summary,
                &fields,
            );
            let _ = writeln!(file, "{line}");
        }
        _ => {
            let _ = writeln!(file, "... (previous message repeated {repeats}x)");
        }
    }
}
