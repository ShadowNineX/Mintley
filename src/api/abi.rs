//! Types shared by Mintley's guest SDK and its privileged app host.

pub const MAX_TITLE_BYTES: usize = 48;
pub const MAX_BODY_BYTES: usize = 320;
pub const MAX_TOAST_BYTES: usize = 96;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum SubmitError {
    InvalidContent = -1,
    AlreadySubmitted = -2,
    NotForeground = -3,
    Unsupported = -4,
}

impl SubmitError {
    pub fn from_status(code: i32) -> Result<(), Self> {
        match code {
            0 => Ok(()),
            -1 => Err(Self::InvalidContent),
            -2 => Err(Self::AlreadySubmitted),
            -3 => Err(Self::NotForeground),
            _ => Err(Self::Unsupported),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Text<const N: usize> {
    len: usize,
    bytes: [u8; N],
}

impl<const N: usize> Text<N> {
    fn new(text: &str, multiline: bool) -> Option<Self> {
        if text.len() > N
            || text
                .chars()
                .any(|ch| ch.is_control() && !(multiline && ch == '\n'))
        {
            return None;
        }
        let mut bytes = [0; N];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Some(Self {
            len: text.len(),
            bytes,
        })
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

/// Read-only text content for an OS-managed app window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page {
    title: Text<MAX_TITLE_BYTES>,
    body: Text<MAX_BODY_BYTES>,
}

impl Page {
    pub fn new(title: &str, body: &str) -> Option<Self> {
        if title.trim().is_empty() {
            return None;
        }
        Some(Self {
            title: Text::new(title, false)?,
            body: Text::new(body, true)?,
        })
    }

    pub fn title(&self) -> &str {
        self.title.as_str()
    }

    pub fn body(&self) -> &str {
        self.body.as_str()
    }
}

/// A short notification whose display and lifetime belong to the OS.
#[derive(Debug, Eq, PartialEq)]
pub struct Toast(Text<MAX_TOAST_BYTES>);

impl Toast {
    pub fn new(message: &str) -> Option<Self> {
        let text = Text::<MAX_TOAST_BYTES>::new(message, false)?;
        let message = text.as_str().trim();
        if message.is_empty() {
            return None;
        }
        Text::new(message, false).map(Self)
    }

    pub fn text(&self) -> &str {
        self.0.as_str()
    }
}
