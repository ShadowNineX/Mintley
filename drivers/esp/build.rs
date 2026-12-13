use std::{collections::BTreeMap, env, fs, path::PathBuf};

const STOCK: &str = "../../target/stock/trmnl-4ffa33acbe317e559aa50ee505ffa5fe4ed0272d";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_TRMNL_X").is_none() {
        return;
    }

    let header = PathBuf::from(STOCK).join("lib/IQS323/IQS323_config_LP.h");
    println!("cargo:rerun-if-changed={}", header.display());
    let settings = fs::read_to_string(header)
        .expect("Run firmware/tools/fetch-stock.sh before building TRMNL X");
    let mut generated = String::from("&[\n");
    for packet in packets(&settings) {
        generated.push_str(&format!("    &{packet:?},\n"));
    }
    generated.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("iqs323_settings.rs"), generated).unwrap();
}

// Each section of the pinned Azoteq export lists the bytes in wire order.
// Upstream IQS323::writeMM writes D0 before C0 and only the first byte
// at E0 (the remaining bytes include the hardware ID).
fn packets(header: &str) -> Vec<Vec<u8>> {
    let mut blocks = BTreeMap::new();
    let mut current = None;
    for line in header.lines().map(str::trim) {
        if let Some(range) = line.strip_prefix("/* Memory Map Position 0x") {
            let register = u8::from_str_radix(&range[..2], 16).unwrap();
            assert!(blocks.insert(register, vec![register]).is_none());
            current = Some(register);
        } else if let Some(register) = current
            && let Some(field) = line.strip_prefix("#define ")
        {
            let value = field.split_whitespace().nth(1).unwrap();
            let byte = u8::from_str_radix(value.strip_prefix("0x").unwrap(), 16).unwrap();
            blocks.get_mut(&register).unwrap().push(byte);
        }
    }

    let order = [
        (0x30, 20), (0x40, 20), (0x50, 20),
        (0x60, 8), (0x70, 8), (0x80, 8),
        (0x90, 18), (0xa0, 14), (0xb0, 10),
        (0xd0, 10), (0xc0, 12), (0xe0, 4),
    ];
    assert_eq!(blocks.len(), order.len(), "Unexpected IQS323 settings");
    let mut result = Vec::new();
    for (register, count) in order {
        let mut packet = blocks.remove(&register).unwrap();
        assert_eq!(packet.len(), count + 1, "IQS323 block {register:#x}");
        if register == 0xe0 {
            packet.truncate(2);
        }
        result.push(packet);
    }
    result
}

#[test]
fn stock_config_matches_slider_and_wake_protocol() {
    let path = PathBuf::from(STOCK).join("lib/IQS323/IQS323_config_LP.h");
    let packets = packets(&fs::read_to_string(path).unwrap());
    assert_eq!(&packets[6][7..9], &2048u16.to_le_bytes());
    assert_eq!(packets[9][7], 0x02); // D3, touch transitions wake the host
    assert_eq!(&packets[10][1..3], &[0x10, 0x00]); // C0, streaming
    assert_eq!(packets[11], [0xe0, 0x00]);
}
