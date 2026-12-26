//! CLI generator converting Il2CppDumper `dump.cs` + `script.json` into Rust SDK modules.

mod emit;
mod parser;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

const DEFAULT_SHA256: &str = "4be738e286e89af8bcccaa5255c46871ec2a9a98edd7599fadc3fcc910700550";

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut dump_path: Option<PathBuf> = None;
    let mut script_path: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut sha256 = DEFAULT_SHA256.to_string();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--dump" => {
                i += 1;
                dump_path = args.get(i).map(PathBuf::from);
            }
            "--script" => {
                i += 1;
                script_path = args.get(i).map(PathBuf::from);
            }
            "--out" => {
                i += 1;
                out_dir = args.get(i).map(PathBuf::from);
            }
            "--sha256" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    sha256 = v.clone();
                }
            }
            other => {
                eprintln!("Unknown argument: {other}");
                process::exit(2);
            }
        }
        i += 1;
    }

    let (Some(dump_path), Some(script_path), Some(out_dir)) = (dump_path, script_path, out_dir)
    else {
        eprintln!(
            "Usage: sdk-gen --dump <dump.cs> --script <script.json> --out <dir> [--sha256 <hex>]"
        );
        process::exit(2);
    };

    let dump_text = fs::read_to_string(&dump_path).unwrap_or_else(|e| {
        eprintln!("Failed to read {}: {e}", dump_path.display());
        process::exit(1);
    });
    let script_text = fs::read_to_string(&script_path).unwrap_or_else(|e| {
        eprintln!("Failed to read {}: {e}", script_path.display());
        process::exit(1);
    });

    let parsed = parser::parse_sdk(&dump_text, &script_text).unwrap_or_else(|e| {
        eprintln!("Parse error: {e}");
        process::exit(1);
    });

    emit::emit_sdk(&parsed, &out_dir, &sha256).unwrap_or_else(|e| {
        eprintln!("Emit error: {e}");
        process::exit(1);
    });

    let inst_fields: usize = parsed.types.iter().map(|t| t.instance_fields.len()).sum();
    let static_fields: usize = parsed.types.iter().map(|t| t.static_fields.len()).sum();
    println!(
        "sdk-gen complete: {} types ({} total in dump.cs), {} instance fields, {} static fields, {} methods ({} total in script.json, {} ICF-flagged) -> {}",
        parsed.types.len(),
        parsed.total_dump_types,
        inst_fields,
        static_fields,
        parsed.methods.len(),
        parsed.total_script_methods,
        parsed.icf_flagged_methods,
        out_dir.display()
    );
}
