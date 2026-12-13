use super::*;

#[test]
fn stock_waveform_runs_dark_to_light() {
    let table = graytable(&fs::read_to_string(stock_file(DISPLAY)).unwrap());
    assert_eq!(table[8], 1); // final drive at black
    assert_eq!(table[143], 2); // final drive at white
}

#[test]
fn stock_config_matches_slider_and_wake_protocol() {
    let packets = packets(&fs::read_to_string(stock_file(IQS_HEADER)).unwrap());
    assert_eq!(&packets[6][7..9], &2048u16.to_le_bytes());
    assert_eq!(packets[9][7], 0x02); // D3, touch transitions wake the host
    assert_eq!(&packets[10][1..3], &[0x10, 0x00]); // C0, streaming
    assert_eq!(packets[11], [0xe0, 0x00]);
}
