//! Stateful parser for Il2CppDumper `dump.cs` type and field declarations.

use super::naming::{
    dedup_field_names, is_allowlisted, is_compiler_generated_type, to_screaming_snake,
};
use super::{FieldEntry, ImageEntry, TypeEntry};
use std::collections::HashMap;

fn resolve_assembly(images: &[ImageEntry], typedef_index: usize) -> String {
    if images.is_empty() {
        return String::new();
    }
    let idx = match images.binary_search_by_key(&typedef_index, |e| e.start_typedef) {
        Ok(i) => i,
        Err(0) => 0,
        Err(i) => i - 1,
    };
    images[idx].name.clone()
}

/// Strip single-line and multiline `[Attribute(...)]` blocks emitted by Il2CppDumper.
///
/// Il2CppDumper dumps attribute string arguments verbatim without escaping backslashes
/// (e.g. `displayName = "\"`) or embedded quotes (e.g. `set to "Manual".`), so this
/// matches Il2CppDumper's line-anchored attribute delimiters (`[...]` / `[...(...)]`)
/// rather than C# string escape rules.
fn strip_attributes(input: &str) -> Vec<String> {
    let mut cleaned = Vec::new();
    let mut in_attr = false;
    let mut need_paren_close = false;

    for raw_line in input.lines() {
        let trimmed = raw_line.trim();
        if !in_attr {
            if trimmed.starts_with('[') {
                let has_paren = trimmed.contains('(');
                let closed = if has_paren {
                    trimmed.ends_with(")]")
                } else {
                    trimmed.ends_with(']')
                };
                if !closed {
                    in_attr = true;
                    need_paren_close = has_paren;
                }
                continue;
            }
            cleaned.push(raw_line.to_string());
        } else {
            let closed = if need_paren_close {
                trimmed.ends_with(")]")
            } else {
                trimmed.ends_with(']')
            };
            if closed {
                in_attr = false;
            }
        }
    }
    cleaned
}

fn parse_image_line(line: &str) -> Option<ImageEntry> {
    let rest = line.strip_prefix("// Image ")?;
    let (idx_str, after_colon) = rest.split_once(": ")?;
    let (name, start_str) = after_colon.rsplit_once(" - ")?;
    Some(ImageEntry {
        index: idx_str.trim().parse().ok()?,
        name: name.trim().to_string(),
        start_typedef: start_str.trim().parse().ok()?,
    })
}

fn parse_type_header(line: &str) -> Option<(String, String, usize)> {
    let (decl, td_part) = line.split_once("// TypeDefIndex:")?;
    let typedef_index: usize = td_part.trim().parse().ok()?;
    let decl_before_colon = decl.split(':').next().unwrap_or(decl).trim();
    let tokens: Vec<&str> = decl_before_colon.split_whitespace().collect();
    for (i, &tok) in tokens.iter().enumerate() {
        if matches!(tok, "class" | "struct" | "enum" | "interface") {
            let name = tokens.get(i + 1)?.to_string();
            return Some((tok.to_string(), name, typedef_index));
        }
    }
    None
}

fn parse_field_line(line: &str) -> Option<FieldEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") {
        return None;
    }
    let (decl_part, comment_part) = trimmed.split_once("// 0x")?;
    let hex_str = comment_part.split_whitespace().next()?;
    let offset = usize::from_str_radix(hex_str, 16).ok()?;

    let decl = decl_part.trim().trim_end_matches(';').trim();
    if decl.is_empty() || decl.split_whitespace().any(|t| t == "const") {
        return None;
    }
    let decl_no_init = decl.split('=').next().unwrap_or(decl).trim();
    let is_static = decl_no_init.split_whitespace().any(|t| t == "static");

    let (before_name, raw_name) = decl_no_init.rsplit_once(char::is_whitespace)?;
    let raw_name = raw_name.trim().to_string();
    let type_name = before_name.trim().to_string();
    if raw_name.is_empty() {
        return None;
    }
    let rust_const_name = to_screaming_snake(&raw_name);
    Some(FieldEntry {
        raw_name,
        rust_const_name,
        offset,
        is_static,
        type_name,
    })
}

/// Parse `dump.cs` into `(allowlisted_types, total_dump_types)`.
pub(super) fn parse_dump_types(dump_text: &str) -> (Vec<TypeEntry>, usize) {
    let lines = strip_attributes(dump_text);
    let mut images: Vec<ImageEntry> = Vec::new();
    let mut raw_types: Vec<TypeEntry> = Vec::new();

    let mut current_namespace = String::new();
    let mut active_type: Option<TypeEntry> = None;
    let mut brace_depth: usize = 0;
    let mut in_fields = false;

    for line in &lines {
        let trimmed = line.trim();
        if active_type.is_none() {
            if let Some(img) = parse_image_line(trimmed) {
                images.push(img);
            } else if let Some(ns) = trimmed.strip_prefix("// Namespace:") {
                current_namespace = ns.trim().to_string();
            } else if let Some((kind, name, td)) = parse_type_header(trimmed) {
                let assembly = resolve_assembly(&images, td);
                active_type = Some(TypeEntry {
                    assembly,
                    namespace: current_namespace.clone(),
                    name,
                    kind,
                    typedef_index: td,
                    instance_fields: Vec::new(),
                    static_fields: Vec::new(),
                });
                brace_depth = 0;
                in_fields = false;
            }
            continue;
        }

        if trimmed == "{}" || trimmed == "{ }" {
            if brace_depth == 0 {
                if let Some(t) = active_type.take() {
                    raw_types.push(t);
                }
                in_fields = false;
            }
        } else if trimmed == "{" {
            brace_depth += 1;
        } else if trimmed == "}" {
            brace_depth = brace_depth.saturating_sub(1);
            if brace_depth == 0 {
                if let Some(t) = active_type.take() {
                    raw_types.push(t);
                }
                in_fields = false;
            }
        } else if trimmed == "// Fields" {
            in_fields = true;
        } else if trimmed == "// Properties" || trimmed == "// Methods" {
            in_fields = false;
        } else if in_fields {
            if let Some(field) = parse_field_line(trimmed) {
                if let Some(t) = active_type.as_mut() {
                    if field.is_static {
                        t.static_fields.push(field);
                    } else {
                        t.instance_fields.push(field);
                    }
                }
            }
        }
    }

    let total_dump_types = raw_types.len();

    // Propagate enclosing namespaces to nested types whose `dump.cs` header emits empty `// Namespace: `.
    let mut top_ns_map: HashMap<(String, String), String> = HashMap::new();
    for t in &raw_types {
        if !t.namespace.is_empty() && !t.name.contains('.') {
            top_ns_map
                .entry((t.assembly.clone(), t.name.clone()))
                .or_insert_with(|| t.namespace.clone());
        }
    }
    for t in &mut raw_types {
        if t.namespace.is_empty() {
            if let Some((outer, _)) = t.name.split_once('.') {
                if let Some(parent_ns) = top_ns_map.get(&(t.assembly.clone(), outer.to_string())) {
                    t.namespace = parent_ns.clone();
                }
            }
        }
    }

    let mut types: Vec<TypeEntry> = raw_types
        .into_iter()
        .filter(|t| !is_compiler_generated_type(&t.name) && is_allowlisted(&t.namespace, &t.name))
        .collect();

    for t in &mut types {
        dedup_field_names(&mut t.instance_fields);
        dedup_field_names(&mut t.static_fields);
    }

    (types, total_dump_types)
}
