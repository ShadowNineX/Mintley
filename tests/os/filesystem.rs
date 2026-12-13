use super::*;

#[test]
fn apps_use_the_same_unix_paths_as_ssh() {
    let root = Path::new(ROOT);
    assert_eq!(path("/").unwrap(), root);
    assert_eq!(
        path("/../../etc/keyboard").unwrap(),
        root.join("etc/keyboard")
    );
    assert_eq!(path("/home/trmnl").unwrap(), root.join("home/trmnl"));
    assert!(path("home/trmnl").is_err());
    assert!(path("/home/..\\ssh").is_err());
}

#[test]
fn absolute_and_relative_paths_stay_in_the_visible_namespace() {
    assert_eq!(resolve("/home", "drafts/../note").unwrap(), "/home/note");
    assert_eq!(
        resolve("/home", "/etc//./keyboard").unwrap(),
        "/etc/keyboard"
    );
    assert_eq!(resolve("/", "../../..").unwrap(), "/");
    assert_eq!(resolve("/home", "åäö.txt").unwrap(), "/home/åäö.txt");
    for path in [".. /x", "..\\ssh", "0:/keys", "a\0b", "/tmp/file.", "x\n"] {
        assert_eq!(resolve("/home", path), Err(PathError::Invalid));
    }
    assert_eq!(resolve("/", &"x".repeat(MAX_PATH)), Err(PathError::TooLong));
}

#[test]
fn public_files_are_writable_and_executable_names_are_managed() {
    for path in [
        "/home/file",
        "/etc/keyboard",
        "/tmp/x",
        "/var/lib/trmnl/file",
    ] {
        assert!(writable(path));
    }
    for path in [
        "/",
        "/home",
        "/bin/cat",
        "/usr/bin/clock",
        "/etc/OS-RELEASE",
        "/data/ssh",
        "/homework/test",
    ] {
        assert!(!writable(path));
    }
    assert!(!writable(&resolve("/home", "../bin/cat").unwrap()));
}

#[test]
fn provisioning_retains_user_configuration() {
    let dir = std::env::temp_dir().join(format!("mintley-vfs-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    provision(&dir, ["ls", "clear"]).unwrap();
    fs::write(dir.join("etc/keyboard"), "sv\n").unwrap();
    provision(&dir, ["ls", "clear"]).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("etc/keyboard")).unwrap(),
        "sv\n"
    );
    assert!(dir.join("bin/ls").is_file());
    assert!(dir.join("bin/clear").is_file());
    assert!(dir.join("usr/bin").is_dir());
    assert!(dir.join("home/trmnl").is_dir());
    fs::remove_dir_all(dir).unwrap();
}
