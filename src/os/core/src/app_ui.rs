//! App presentation messages carried by the emulator transport.

use core::fmt::{self, Display};

pub use mintley_abi::{MAX_BODY_BYTES, MAX_TITLE_BYTES, MAX_TOAST_BYTES, Page, SubmitError, Toast};

/// Presentation effects emitted by the OS after a guest entry point succeeds.
pub enum Report<'a> {
    Page(&'a Page),
    Toast(&'a Toast),
}

impl Display for Report<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Page(page) => {
                out.write_str("MINTLEY PAGE ")?;
                write_hex(out, page.title())?;
                out.write_str(" ")?;
                write_hex(out, page.body())
            }
            Self::Toast(toast) => {
                out.write_str("MINTLEY TOAST ")?;
                write_hex(out, toast.text())
            }
        }
    }
}

fn write_hex(out: &mut fmt::Formatter<'_>, value: &str) -> fmt::Result {
    for byte in value.bytes() {
        write!(out, "{byte:02x}")?;
    }
    Ok(())
}

fn read_hex<'a>(encoded: &str, output: &'a mut [u8]) -> Option<&'a str> {
    let (pairs, rest) = encoded.as_bytes().as_chunks::<2>();
    let output = output.get_mut(..pairs.len())?;
    if !rest.is_empty() {
        return None;
    }
    for ([hi, lo], byte) in pairs.iter().copied().zip(output.iter_mut()) {
        *byte = ((char::from(hi).to_digit(16)? << 4) | char::from(lo).to_digit(16)?) as u8;
    }
    core::str::from_utf8(output).ok()
}

pub fn decode_page(line: &str) -> Option<Page> {
    let line = line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("MINTLEY PAGE ")?;
    let (title, body) = line.split_once(' ')?;
    Page::new(
        read_hex(title, &mut [0; MAX_TITLE_BYTES])?,
        read_hex(body, &mut [0; MAX_BODY_BYTES])?,
    )
}

pub fn decode_toast(line: &str) -> Option<Toast> {
    let message = line.trim_end().strip_prefix("MINTLEY TOAST ")?;
    Toast::new(read_hex(message, &mut [0; MAX_TOAST_BYTES])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pages_with_utf8_and_an_optional_body() {
        assert_eq!(
            decode_page("MINTLEY PAGE 4e6f746573 48656a0ac3a5"),
            Page::new("Notes", "Hej\nå")
        );
        assert_eq!(
            decode_page("MINTLEY PAGE 4e6f746573 \r\n"),
            Page::new("Notes", "")
        );
        assert_eq!(decode_page("MINTLEY PAGE 4e 00"), None);
        assert_eq!(decode_page("MINTLEY PAGE 4e f"), None);
    }

    #[test]
    fn decodes_bounded_toasts_without_control_characters() {
        assert_eq!(
            decode_toast("MINTLEY TOAST 48656a20c3a5"),
            Toast::new("Hej å")
        );
        assert_eq!(decode_toast("MINTLEY TOAST 480a"), None);
        assert_eq!(decode_toast("MINTLEY TOAST ff"), None);
        assert_eq!(
            Toast::new(core::str::from_utf8(&[b'x'; MAX_TOAST_BYTES + 1]).unwrap()),
            None
        );
    }
}
