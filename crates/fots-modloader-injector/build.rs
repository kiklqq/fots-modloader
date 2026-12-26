use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const GROUP_ICON_ID: u16 = 1;
const LANG_EN_US: u16 = 0x0409;
const RES_MEMORY_FLAGS: u16 = 0x1030; // MOVEABLE | PURE | DISCARDABLE

fn main() {
    println!("cargo:rerun-if-changed=assets/fots.ico");
    println!("cargo:rerun-if-changed=assets/fots.rc");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("assets").join("fots.ico");
    let ico_bytes = fs::read(&ico_path)
        .unwrap_or_else(|e| panic!("failed to read icon {}: {e}", ico_path.display()));

    let res_bytes = build_icon_res(&ico_bytes);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("fots.res");
    fs::write(&res_path, &res_bytes)
        .unwrap_or_else(|e| panic!("failed to write resource {}: {e}", res_path.display()));

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn build_icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "fots.ico is too small for ICONDIR header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    assert!(
        reserved == 0 && ico_type == 1 && count > 0,
        "invalid ICO header: reserved={reserved}, type={ico_type}, count={count}"
    );

    let dir_end = 6usize + usize::from(count) * 16;
    assert!(
        ico.len() >= dir_end,
        "fots.ico truncated inside ICONDIRENTRY table"
    );

    let mut res = Vec::with_capacity(ico.len() + usize::from(count) * 64 + 128);

    // Standard 32-byte Win32 .res null header.
    write_res_header(&mut res, 0, 0, 0, 0, 0);

    let mut group_payload = Vec::with_capacity(6 + usize::from(count) * 14);
    group_payload.extend_from_slice(&0u16.to_le_bytes());
    group_payload.extend_from_slice(&1u16.to_le_bytes());
    group_payload.extend_from_slice(&count.to_le_bytes());

    for idx in 0..usize::from(count) {
        let entry_off = 6 + idx * 16;
        let entry = &ico[entry_off..entry_off + 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset =
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image_end = image_offset
            .checked_add(bytes_in_res)
            .expect("icon entry offset overflow");
        assert!(
            image_end <= ico.len(),
            "icon entry {idx} out of bounds ({image_offset}..{image_end} > {})",
            ico.len()
        );

        let icon_id = u16::try_from(idx + 1).expect("icon id fits u16");
        let payload = &ico[image_offset..image_end];
        write_res_entry(&mut res, RT_ICON, icon_id, payload);

        group_payload.extend_from_slice(&entry[0..12]);
        group_payload.extend_from_slice(&icon_id.to_le_bytes());
    }

    write_res_entry(&mut res, RT_GROUP_ICON, GROUP_ICON_ID, &group_payload);
    res
}

fn write_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, payload: &[u8]) {
    let data_size = u32::try_from(payload.len()).expect("resource payload fits u32");
    write_res_header(
        out,
        data_size,
        res_type,
        res_id,
        RES_MEMORY_FLAGS,
        LANG_EN_US,
    );
    out.extend_from_slice(payload);
    let pad = (4 - (payload.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);
}

fn write_res_header(
    out: &mut Vec<u8>,
    data_size: u32,
    res_type: u16,
    res_id: u16,
    memory_flags: u16,
    language_id: u16,
) {
    const HEADER_SIZE: u32 = 32;
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&language_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
}
