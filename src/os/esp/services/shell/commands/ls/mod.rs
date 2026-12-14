//! BreezyBox's ls treats every token as a filename. Keep its shell expansion
//! and redirection, then interpret options against the same virtual root.
use super::{Handler, Session};
use mintley::os::filesystem;
use std::{
    ffi::CStr,
    fs,
    io::{self, Write},
    time::UNIX_EPOCH,
};

pub(super) const USAGE: &str = "ls [-1aAdFhlrSt] [--] [FILE ...]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

#[derive(Default)]
struct Options {
    hidden: bool,
    dots: bool,
    directory: bool,
    classify: bool,
    human: bool,
    long: bool,
    reverse: bool,
    sort: Sort,
}

#[derive(Default)]
enum Sort {
    #[default]
    Name,
    Size,
    Time,
}

fn run(session: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    let mut flags = Options::default();
    let mut files = Vec::new();
    let mut options = true;
    for arg in args {
        let Ok(value) = arg.to_str() else { return 2 };
        if options && value == "--" {
            options = false;
        } else if options && value == "--help" {
            return i32::from(writeln!(out, "{USAGE}").is_err());
        } else if options && value.starts_with('-') && value != "-" {
            let switches = match value {
                "--all" => "a",
                "--almost-all" => "A",
                "--directory" => "d",
                "--human-readable" => "h",
                "--reverse" => "r",
                _ => &value[1..],
            };
            for flag in switches.chars() {
                match flag {
                    '1' => flags.long = false,
                    'a' | 'A' => {
                        flags.hidden = true;
                        flags.dots = flag == 'a';
                    }
                    'd' => flags.directory = true,
                    'F' => flags.classify = true,
                    'h' => flags.human = true,
                    'l' => flags.long = true,
                    'r' => flags.reverse = true,
                    'S' => flags.sort = Sort::Size,
                    't' => flags.sort = Sort::Time,
                    _ => {
                        let _ = writeln!(out, "ls: invalid option -- '{flag}'\nUsage: {USAGE}");
                        return 2;
                    }
                }
            }
        } else {
            files.push(value);
        }
    }
    if files.is_empty() {
        files.push(".");
    }
    let mut status = 0;
    for name in &files {
        if flags
            .list(session.cwd.name(), name, files.len() > 1, out)
            .is_err()
        {
            if writeln!(out, "ls: cannot access '{name}'").is_err() {
                return 1;
            }
            status = 1;
        }
    }
    status
}

struct Entry {
    name: String,
    path: String,
    dir: bool,
    size: u64,
    modified: Option<u64>,
}

impl Entry {
    fn new(cwd: &str, name: &str) -> io::Result<Self> {
        let path = filesystem::resolve(cwd, name).map_err(|_| io::ErrorKind::InvalidInput)?;
        let info = fs::metadata(filesystem::path(&path)?)?;
        Ok(Self {
            name: name.into(),
            path,
            dir: info.is_dir(),
            size: info.len(),
            modified: info
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
        })
    }

    fn executable(&self) -> bool {
        self.dir
            || (!self.path.eq_ignore_ascii_case("/usr/bin/clock")
                && (self.path.starts_with("/bin/") || self.path.starts_with("/usr/bin/")))
    }
}

impl Options {
    fn list(
        &self,
        cwd: &str,
        operand: &str,
        multiple: bool,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        let target = Entry::new(cwd, operand)?;
        if self.directory || !target.dir {
            return self.print(&target, out);
        }
        let dir = fs::read_dir(filesystem::path(&target.path)?)?;
        if multiple {
            writeln!(out, "{operand}:")?;
        }
        let mut entries = Vec::new();
        if self.dots {
            for dot in [".", ".."] {
                entries.push(Entry::new(&target.path, dot)?);
            }
        }
        for item in dir {
            let name = item?.file_name();
            let name = name.to_str().ok_or(io::ErrorKind::InvalidData)?;
            if matches!(name, "." | "..") || (!self.hidden && name.starts_with('.')) {
                continue;
            }
            entries
                .try_reserve(1)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            entries.push(Entry::new(&target.path, name)?);
        }
        entries.sort_unstable_by(|a, b| {
            let order = match self.sort {
                Sort::Size => b.size.cmp(&a.size),
                Sort::Time => b.modified.cmp(&a.modified),
                Sort::Name => std::cmp::Ordering::Equal,
            }
            .then_with(|| a.name.cmp(&b.name));
            if self.reverse { order.reverse() } else { order }
        });
        for entry in &entries {
            self.print(entry, out)?;
        }
        Ok(())
    }

    fn print(&self, entry: &Entry, out: &mut dyn Write) -> io::Result<()> {
        if self.long {
            // FAT has no Unix owners. Show the effective access for Mintley's admin.
            let writable = if entry.dir {
                filesystem::writable(&format!("{}/child", entry.path))
            } else {
                filesystem::writable(&entry.path)
            };
            let kind = if entry.dir { 'd' } else { '-' };
            let w = if writable { 'w' } else { '-' };
            let x = if entry.executable() { 'x' } else { '-' };
            let size = format_size(entry.size, self.human);
            write!(out, "{kind}r{w}{x}------ mintley {size:>8} ")?;
            timestamp(entry.modified, out)?;
        }
        let suffix = match (self.classify, entry.dir, entry.executable()) {
            (true, true, _) => "/",
            (true, _, true) => "*",
            _ => "",
        };
        writeln!(out, "{}{suffix}", entry.name)
    }
}

fn format_size(bytes: u64, human: bool) -> String {
    if human {
        for (unit, suffix) in [(1 << 30, "G"), (1 << 20, "M"), (1 << 10, "K")] {
            if bytes >= unit {
                let tenths = bytes.saturating_mul(10).div_ceil(unit);
                return if tenths < 100 {
                    format!("{}.{}{suffix}", tenths / 10, tenths % 10)
                } else {
                    format!("{}{suffix}", bytes.div_ceil(unit))
                };
            }
        }
    }
    bytes.to_string()
}

fn timestamp(seconds: Option<u64>, out: &mut dyn Write) -> io::Result<()> {
    use esp_idf_sys as sys;
    if let Some(seconds) = seconds.and_then(|s| sys::time_t::try_from(s).ok()) {
        let mut date = std::mem::MaybeUninit::uninit();
        // gmtime_r writes a caller-owned tm on success.
        if !unsafe { sys::gmtime_r(&seconds, date.as_mut_ptr()) }.is_null() {
            let date = unsafe { date.assume_init() };
            return write!(
                out,
                "{:04}-{:02}-{:02} {:02}:{:02} ",
                date.tm_year + 1900,
                date.tm_mon + 1,
                date.tm_mday,
                date.tm_hour,
                date.tm_min
            );
        }
    }
    write!(out, "---- -- -- --:-- ")
}
