//! Stateful parser for Il2CppDumper `dump.cs` and `script.json`.

mod dump;
mod naming;
#[cfg(test)]
mod tests;

pub use naming::{to_rust_mod_name, to_screaming_snake};

use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct ImageEntry {
    #[allow(dead_code)]
    pub index: usize,
    pub name: String,
    pub start_typedef: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldEntry {
    pub raw_name: String,
    pub rust_const_name: String,
    pub offset: usize,
    pub is_static: bool,
    pub type_name: String,
}

#[derive(Debug, Clone)]
pub struct TypeEntry {
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    #[allow(dead_code)]
    pub kind: String,
    pub typedef_index: usize,
    pub instance_fields: Vec<FieldEntry>,
    pub static_fields: Vec<FieldEntry>,
}

impl TypeEntry {
    /// Full dot-qualified IL2CPP name (e.g. `Proto.PlayerManager` or `Proto.PlayerManager.PhotoSettings`).
    pub fn full_name(&self) -> String {
        if self.namespace.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.namespace, self.name)
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawScriptMethod {
    #[serde(rename = "Address")]
    pub address: u64,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Signature")]
    pub signature: String,
}

#[derive(Debug, Deserialize)]
struct RawScriptJson {
    #[serde(rename = "ScriptMethod", default)]
    script_method: Vec<RawScriptMethod>,
}

#[derive(Debug, Clone)]
pub struct MethodEntry {
    pub type_full_name: String,
    #[allow(dead_code)]
    pub raw_name: String,
    pub rust_const_name: String,
    pub rva: u64,
    pub arity: usize,
    pub icf_shared: bool,
    #[allow(dead_code)]
    pub signature: String,
}

#[derive(Debug, Clone)]
pub struct ParsedSdk {
    pub types: Vec<TypeEntry>,
    pub methods: Vec<MethodEntry>,
    pub total_dump_types: usize,
    pub total_script_methods: usize,
    pub icf_flagged_methods: usize,
}

/// Count C parameters in `script.json` `Signature`, excluding trailing `const MethodInfo*`.
pub fn parse_signature_arity(signature: &str) -> usize {
    let Some(open) = signature.find('(') else {
        return 0;
    };
    let Some(close) = signature.rfind(')') else {
        return 0;
    };
    if close <= open + 1 {
        return 0;
    }
    let inner = signature[open + 1..close].trim();
    if inner.is_empty() || inner == "void" {
        return 0;
    }
    let params: Vec<&str> = inner.split(',').map(str::trim).collect();
    let count = params.len();
    if params.last().is_some_and(|p| p.contains("MethodInfo")) {
        count.saturating_sub(1)
    } else {
        count
    }
}

struct GroupedMethod {
    raw_name: String,
    rva: u64,
    arity: usize,
    icf_shared: bool,
    signature: String,
}

/// Parse `dump.cs` + `script.json` content into an allowlisted, deduplicated `ParsedSdk`.
pub fn parse_sdk(dump_text: &str, script_text: &str) -> Result<ParsedSdk, String> {
    let (types, total_dump_types) = dump::parse_dump_types(dump_text);

    // Build lookup set of allowlisted full names and short nested names in `Assembly-CSharp.dll`
    // because `script.json` emits nested types without namespace (e.g. `PlayerManager.PhotoSettings$$GetMask`).
    let mut allowlisted_full: HashSet<String> = HashSet::new();
    let mut nested_short_to_full: HashMap<String, String> = HashMap::new();
    for t in &types {
        let full = t.full_name();
        allowlisted_full.insert(full.clone());
        if t.name.contains('.') && !t.namespace.is_empty() {
            nested_short_to_full.entry(t.name.clone()).or_insert(full);
        }
    }

    let script_json: RawScriptJson =
        serde_json::from_str(script_text).map_err(|e| format!("invalid script.json: {e}"))?;
    let total_script_methods = script_json.script_method.len();

    // Global RVA frequency map across all methods to flag ICF shared stubs.
    let mut rva_counts: HashMap<u64, usize> = HashMap::with_capacity(total_script_methods);
    for m in &script_json.script_method {
        if m.address != 0 {
            *rva_counts.entry(m.address).or_insert(0) += 1;
        }
    }

    // Group matching methods per type to disambiguate overloads cleanly.
    let mut by_type: BTreeMap<String, Vec<GroupedMethod>> = BTreeMap::new();
    for m in script_json.script_method {
        if m.address == 0 {
            continue;
        }
        let Some((raw_type_part, raw_method_part)) = m.name.split_once("$$") else {
            continue;
        };
        if raw_type_part.contains('<') || raw_method_part.contains('<') {
            continue;
        }
        let resolved_type = if allowlisted_full.contains(raw_type_part) {
            raw_type_part.to_string()
        } else if let Some(full) = nested_short_to_full.get(raw_type_part) {
            full.clone()
        } else {
            continue;
        };

        let arity = parse_signature_arity(&m.signature);
        let icf_shared = rva_counts.get(&m.address).copied().unwrap_or(0) > 1;
        by_type
            .entry(resolved_type)
            .or_default()
            .push(GroupedMethod {
                raw_name: raw_method_part.to_string(),
                rva: m.address,
                arity,
                icf_shared,
                signature: m.signature,
            });
    }

    let mut methods = Vec::new();
    let mut icf_flagged_methods = 0usize;

    for (type_full_name, entries) in by_type {
        let mut base_counts: HashMap<String, usize> = HashMap::new();
        for entry in &entries {
            *base_counts
                .entry(to_screaming_snake(&entry.raw_name))
                .or_insert(0) += 1;
        }
        let mut used_names: HashMap<String, usize> = HashMap::new();

        for entry in entries {
            if entry.icf_shared {
                icf_flagged_methods += 1;
            }
            let base = to_screaming_snake(&entry.raw_name);
            let candidate = if base_counts.get(&base).copied().unwrap_or(0) > 1 {
                format!("{base}_A{}", entry.arity)
            } else {
                base
            };
            let seq = used_names.entry(candidate.clone()).or_insert(0);
            *seq += 1;
            let rust_const_name = if *seq == 1 {
                candidate
            } else {
                format!("{candidate}_{seq}")
            };

            methods.push(MethodEntry {
                type_full_name: type_full_name.clone(),
                raw_name: entry.raw_name,
                rust_const_name,
                rva: entry.rva,
                arity: entry.arity,
                icf_shared: entry.icf_shared,
                signature: entry.signature,
            });
        }
    }

    Ok(ParsedSdk {
        types,
        methods,
        total_dump_types,
        total_script_methods,
        icf_flagged_methods,
    })
}
