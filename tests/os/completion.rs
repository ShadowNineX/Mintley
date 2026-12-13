use super::*;

#[test]
fn command_prefixes_subcommands_and_pipelines() {
    let complete = |line: &[u8]| {
        complete(
            Path::new("not-mounted"),
            "/home",
            line,
            ["clear", "cd", "wifi", "ls"].into_iter(),
        )
    };
    assert_eq!(complete(b"cl").suffix, "ear ");
    assert_eq!(complete(b"c").choices, ["cd", "clear"]);
    assert_eq!(complete(b"pwd | wi").suffix, "fi ");
    assert_eq!(complete(b"wifi s").choices, ["scan", "status"]);
    assert_eq!(complete(b"wifi f").suffix, "orget ");
    assert!(complete(b"bluetooth f").choices.is_empty());
    assert_eq!(complete(b"bluetooth dis").suffix, "connect ");
    assert_eq!(complete(b"reboot b").suffix, "ootloader ");
    assert_eq!(complete(b"apps i").suffix, "nstall");
    assert_eq!(complete(b"unknown").suffix, "");
}

#[test]
fn completions_stay_in_the_virtual_root_and_escape_names() {
    let root = std::env::temp_dir().join(format!("mintley-completion-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    filesystem::provision(&root, ["ls"]).unwrap();
    fs::write(root.join("home/my notes"), "").unwrap();
    fs::write(root.join("home/.hidden"), "").unwrap();
    fs::write(root.join("usr/bin/clock"), "").unwrap();
    let tab = |line: &[u8]| complete(&root, "/home", line, ["ls"].into_iter());
    assert_eq!(tab(b"cd tr").suffix, "mnl/");
    assert_eq!(tab(b"cd my").suffix, "");
    assert_eq!(tab(b"ls my").suffix, "\\ notes ");
    assert_eq!(tab(b"ls .h").suffix, "idden ");
    assert_eq!(tab(b"ls ../../etc/key").suffix, "board ");
    assert_eq!(tab(b"ls /bin/l").suffix, "s ");
    assert_eq!(tab(b"cl").suffix, "ock ");
    assert_eq!(tab(b"apps run c").suffix, "lock ");
    fs::remove_dir_all(root).unwrap();
}
