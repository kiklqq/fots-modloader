//! Type allowlist and C#-to-Rust identifier sanitization helpers.

use super::FieldEntry;
use std::collections::HashMap;

const CORE_UNITY_TYPES: &[(&str, &str)] = &[
    ("UnityEngine", "Object"),
    ("UnityEngine", "GameObject"),
    ("UnityEngine", "Component"),
    ("UnityEngine", "Behaviour"),
    ("UnityEngine", "MonoBehaviour"),
    ("UnityEngine", "Transform"),
    ("UnityEngine", "Application"),
    ("UnityEngine", "Time"),
    ("UnityEngine", "Camera"),
    ("UnityEngine", "Physics"),
    ("UnityEngine", "Animator"),
    ("UnityEngine", "Rigidbody"),
    ("UnityEngine", "Screen"),
    ("UnityEngine", "PlayerPrefs"),
    ("UnityEngine", "Input"),
    ("UnityEngine", "Debug"),
    ("UnityEngine", "DebugLogHandler"),
    ("UnityEngine", "QualitySettings"),
    ("UnityEngine", "Light"),
    ("UnityEngine", "Renderer"),
    ("UnityEngine", "MeshRenderer"),
    ("UnityEngine", "SkinnedMeshRenderer"),
    ("UnityEngine.SceneManagement", "SceneManager"),
    ("UnityEngine.SceneManagement", "Scene"),
    ("UnityEngine.EventSystems", "EventSystem"),
    ("UnityEngine.Rendering", "RenderPipelineManager"),
];

pub(super) fn is_allowlisted(namespace: &str, name: &str) -> bool {
    if namespace == "Proto" || namespace.starts_with("Proto.") {
        return true;
    }
    CORE_UNITY_TYPES
        .iter()
        .any(|&(ns, ty)| ns == namespace && ty == name)
}

/// Skip anonymous compiler-generated closure/state-machine types (`<>c`, `<Foo>d__12`, etc.).
pub(super) fn is_compiler_generated_type(name: &str) -> bool {
    name.contains('<') || name.contains('>') || name.contains("__DisplayClass")
}

/// Sanitize a C# identifier or backing field into `SCREAMING_SNAKE_CASE`.
pub fn to_screaming_snake(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    let is_backing = s.ends_with("k__BackingField") && s.starts_with('<');
    if is_backing {
        if let Some(end) = s.find('>') {
            s = format!("{}_backing", &s[1..end]);
        }
    }
    if s == ".ctor" {
        return "CTOR".to_string();
    }
    if s == ".cctor" {
        return "CCTOR".to_string();
    }

    let mut out = String::with_capacity(s.len() + 8);
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && i > 0 {
                let prev = chars[i - 1];
                let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
                if (prev.is_ascii_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_ascii_uppercase() && next_is_lower))
                    && !out.ends_with('_')
                {
                    out.push('_');
                }
            }
            out.push(ch.to_ascii_uppercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        return "UNNAMED".to_string();
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Sanitize a C# type or namespace segment into valid Rust `snake_case` module name.
pub fn to_rust_mod_name(raw: &str) -> String {
    let lower = to_screaming_snake(raw).to_ascii_lowercase();
    match lower.as_str() {
        "type" | "match" | "loop" | "move" | "ref" | "self" | "super" | "crate" | "mod" | "fn"
        | "let" | "in" | "as" | "if" | "else" | "for" | "while" | "where" | "impl" | "trait"
        | "struct" | "enum" | "const" | "static" | "use" | "pub" | "return" | "break"
        | "continue" | "extern" | "unsafe" | "async" | "await" | "dyn" | "box" | "try"
        | "yield" | "macro" | "abstract" | "override" | "final" => format!("r#{lower}"),
        _ => lower,
    }
}

pub(super) fn dedup_field_names(fields: &mut [FieldEntry]) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for f in fields.iter_mut() {
        let count = seen.entry(f.rust_const_name.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            f.rust_const_name = format!("{}_{}", f.rust_const_name, count);
        }
    }
}
