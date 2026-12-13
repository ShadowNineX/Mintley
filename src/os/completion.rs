//! End-of-line completion. Resolve paths in the same namespace as the shell.
//! Never evaluate the input as a command or perform shell substitutions.
use super::filesystem;
use std::{fs, path::Path};

const LIMIT: usize = 64;
const RADIO: &[&str] = &[
    "status",
    "on",
    "off",
    "scan",
    "list",
    "connect",
    "disconnect",
];

#[derive(Default)]
pub struct Matches {
    pub suffix: String,
    pub choices: Vec<String>,
    pub truncated: bool,
}

impl Matches {
    fn offer(&mut self, prefix: &str, name: &str, dir: bool) {
        if !name.starts_with(prefix) || name.chars().any(char::is_control) {
            return;
        }
        if self.choices.len() >= LIMIT {
            self.truncated = true;
            return;
        }
        let mut candidate = name.to_owned();
        if dir {
            candidate.push('/');
        }
        self.choices.push(candidate);
    }

    fn files(&mut self, dir: &Path, prefix: &str, dirs_only: bool) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for file in entries.flatten() {
            if self.truncated {
                break;
            }
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with(prefix) || name.starts_with('.') && !prefix.starts_with('.') {
                continue;
            }
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_dir() || (!dirs_only && kind.is_file()) {
                self.offer(prefix, name, kind.is_dir());
            }
        }
    }

    fn finish(&mut self, prefix: &str) {
        self.choices.sort_unstable();
        self.choices.dedup();
        let Some(first) = self.choices.first() else {
            return;
        };
        if self.truncated {
            return;
        }
        let last = self.choices.last().unwrap();
        for (left, right) in first[prefix.len()..]
            .chars()
            .zip(last[prefix.len()..].chars())
        {
            if left != right {
                break;
            }
            // Escape metacharacters in a completed filename before appending it.
            if !(left.is_alphanumeric() || "_-./".contains(left)) {
                self.suffix.push('\\');
            }
            self.suffix.push(left);
        }
        if self.choices.len() == 1 && !first.ends_with('/') {
            self.suffix.push(' ');
        }
    }
}

pub fn complete(
    root: &Path,
    cwd: &str,
    input: &[u8],
    commands: impl Iterator<Item = &'static str>,
) -> Matches {
    let mut found = Matches::default();
    let Ok(line) = std::str::from_utf8(input) else {
        return found;
    };
    let segment = line
        .rsplit([';', '|', '&'])
        .next()
        .unwrap_or("")
        .trim_start();
    let (before, token) = segment.rsplit_once(' ').unwrap_or(("", segment));
    let mut words = before.split_ascii_whitespace();
    let cmd = words.next().unwrap_or_default().trim_start_matches("/bin/");
    let mut prefix = token;
    if cmd.is_empty() && !token.contains('/') || cmd == "help" {
        for name in commands.chain(["exit"]) {
            found.offer(prefix, name, false);
        }
        if cmd.is_empty() {
            found.files(&root.join("usr/bin"), prefix, false);
        }
    } else if words.next().is_none() && matches!(cmd, "wifi" | "bluetooth" | "reboot" | "apps") {
        let options: &[&str] = match cmd {
            "apps" => &["install", "install-url", "list", "remove", "run"],
            "reboot" => &["bootloader"],
            _ => RADIO,
        };
        for name in options {
            found.offer(prefix, name, false);
        }
        if cmd == "wifi" {
            found.offer(prefix, "forget", false);
        }
    } else if matches!(before, "apps run" | "apps remove") {
        found.files(&root.join("usr/bin"), prefix, false);
    } else {
        let dir = match token.rfind('/') {
            Some(index) => {
                let (folder, base) = token.split_at(index + 1);
                prefix = base;
                folder
            }
            None => ".",
        };
        if let Ok(folder) = filesystem::resolve(cwd, dir) {
            found.files(&root.join(&folder[1..]), prefix, cmd == "cd");
        }
    }
    found.finish(prefix);
    found
}

#[cfg(test)]
#[path = "../../tests/os/completion.rs"]
mod tests;
