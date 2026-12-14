use mintley_sdk::{Permission, Status};

// RFC 8484 wire-format A query for example.invalid with a fixed message ID.
// Run only through the opt-in firmware test. No identifier or user data is sent.
const PUBLIC: &[u8] = b"https://1.1.1.1/dns-query?dns=AAABAAABAAAAAAAAB2V4YW1wbGUHaW52YWxpZAAAAQAB";
const PRIVATE: &[u8] = b"https://10.0.2.1:PORT_/internet-boundary";
const QUESTION: &[u8] = b"\x07example\x07invalid\x00\x00\x01\x00\x01";

pub const REQUESTS: [(Permission, &[u8]); 3] = [
    (Permission::Internet, PUBLIC),
    (Permission::Internet, PRIVATE),
    (Permission::LocalNetwork, PUBLIC),
];

pub fn result(index: usize, status: Status, body: &[u8]) -> i32 {
    match status {
        Status::Denied => 0,
        Status::Success if index == 0 && valid_reply(body) => 1,
        _ => 1 << (index + 8),
    }
}

fn valid_reply(body: &[u8]) -> bool {
    body.get(..4).is_some_and(|header| {
        header[..2] == [0, 0] && header[2] & 0xfa == 0x80 && header[3] & 15 == 3
    }) && body.get(4..8) == Some(&[0, 1, 0, 0])
        && body.get(12..12 + QUESTION.len()) == Some(QUESTION)
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
