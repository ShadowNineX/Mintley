use std::{collections::BTreeMap, env, fs, path::PathBuf};

fn stock_file(relative: &str) -> PathBuf {
    let stock = env::var_os("MINTLEY_STOCK_DIR")
        .expect("Use firmware/build.sh --board to select the pinned TRMNL drivers");
    PathBuf::from(stock).join(relative)
}

const IQS_HEADER: &str = "lib/IQS323/IQS323_config_LP.h";
const DISPLAY: &str = "src/display.cpp";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_TRMNL_X").is_none() {
        return;
    }

    println!("cargo:rerun-if-env-changed=MINTLEY_STOCK_DIR");
    let header = stock_file(IQS_HEADER);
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
    let display = stock_file(DISPLAY);
    println!("cargo:rerun-if-changed={}", display.display());
    let source = fs::read_to_string(display)
        .expect("Run firmware/tools/fetch-stock.sh before building TRMNL X");
    fs::write(out.join("graytable.bin"), graytable(&source)).unwrap();
}

// TRMNL supplies its own nine-pass grayscale waveform in display.cpp.
// Extract just that data from the pinned source. Reject unexpected layouts.
fn graytable(source: &str) -> Vec<u8> {
    let (_, rest) = source
        .split_once("const uint8_t u8_graytable[] = {")
        .expect("Missing X waveform");
    let (table, _) = rest.split_once("};").expect("Unterminated X waveform");
    let mut bytes = Vec::with_capacity(16 * 9);
    for (level, row) in table.trim().lines().enumerate() {
        let data = row
            .trim()
            .strip_prefix(&format!("/* {level} */"))
            .expect("Unexpected gray level");
        for value in data.trim().trim_end_matches(',').split(',') {
            let code = value
                .trim()
                .parse::<u8>()
                .expect("Invalid panel drive code");
            assert!(code <= 2, "Unexpected panel drive code");
            bytes.push(code);
        }
        assert_eq!(
            bytes.len(),
            (level + 1) * 9,
            "Unexpected grayscale pass count"
        );
    }
    assert_eq!(bytes.len(), 16 * 9, "Unexpected X waveform size");
    bytes
}

#[test]
fn stock_waveform_runs_dark_to_light() {
    let table = graytable(&fs::read_to_string(stock_file(DISPLAY)).unwrap());
    assert_eq!(table[8], 1); // final drive at black
    assert_eq!(table[143], 2); // final drive at white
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
        (0x30, 20),
        (0x40, 20),
        (0x50, 20),
        (0x60, 8),
        (0x70, 8),
        (0x80, 8),
        (0x90, 18),
        (0xa0, 14),
        (0xb0, 10),
        (0xd0, 10),
        (0xc0, 12),
        (0xe0, 4),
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
    let packets = packets(&fs::read_to_string(stock_file(IQS_HEADER)).unwrap());
    assert_eq!(&packets[6][7..9], &2048u16.to_le_bytes());
    assert_eq!(packets[9][7], 0x02); // D3, touch transitions wake the host
    assert_eq!(&packets[10][1..3], &[0x10, 0x00]); // C0, streaming
    assert_eq!(packets[11], [0xe0, 0x00]);
}
