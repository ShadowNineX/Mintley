use super::*;
use crate::temp::TestDir;

#[test]
fn save_read_list_and_replace() {
    let root = TestDir::new();
    assert!(
        execute(&root, "notes", b"save first\nhello")
            .unwrap()
            .is_empty()
    );
    assert_eq!(execute(&root, "notes", b"read first").unwrap(), b"hello");
    execute(&root, "notes", b"save second\nworld").unwrap();
    assert_eq!(execute(&root, "notes", b"list").unwrap(), b"first\nsecond");
    execute(&root, "notes", b"save first\nnew").unwrap();
    assert_eq!(execute(&root, "notes", b"read first").unwrap(), b"new");
    assert!(execute(&root, "other", b"read first").is_err());
}

#[test]
fn interrupted_fat_replacement_recovers_the_last_published_value() {
    let root = TestDir::new();
    let folder = root.join("documents");
    execute(&root, "documents", b"save sensorlog\nfirst").unwrap();
    let backup = folder.join(format!("{BACKUP}sensorlog"));
    let active = folder.join("sensorlog");
    fs::rename(&active, &backup).unwrap();
    fs::write(folder.join(".mintley-tmp"), b"partial").unwrap();
    assert_eq!(
        execute(&root, "documents", b"read sensorlog").unwrap(),
        b"first"
    );
    fs::rename(&active, &backup).unwrap();
    fs::write(&active, b"second").unwrap();
    assert_eq!(
        execute(&root, "documents", b"read sensorlog").unwrap(),
        b"second"
    );
    assert!(!backup.exists());
    assert_eq!(execute(&root, "documents", b"list").unwrap(), b"sensorlog");
}

#[test]
fn rejects_traversal_aliases_and_oversized_data() {
    let root = TestDir::new();
    for folder in ["..", "foo/bar", "foo\\bar", "NUL", "con", ".hidden"] {
        assert!(execute(&root, folder, b"list").is_err());
    }
    for name in ["../x", "x/y", "x\\y", "nul", "COM1", "x."] {
        assert!(execute(&root, "app", format!("save {name}\nx").as_bytes()).is_err());
    }
    let mut payload = b"save big\n".to_vec();
    payload.extend_from_slice(&[42; MAX_FILE + 1]);
    assert!(matches!(
        execute(&root, "app", &payload),
        Err(Status::Capacity)
    ));
    for n in 0..MAX_FILES {
        execute(&root, "app", format!("save f{n}\nx").as_bytes()).unwrap();
    }
    assert!(matches!(
        execute(&root, "app", b"save extra\nx"),
        Err(Status::Capacity)
    ));
}

#[test]
fn refuses_nested_directories_and_recovers_stale_temp() {
    let root = TestDir::new();
    execute(&root, "app", b"save a\nb").unwrap();
    fs::write(root.join("app/.mintley-tmp"), b"interrupted").unwrap();
    assert_eq!(execute(&root, "app", b"list").unwrap(), b"a");
    execute(&root, "app", b"save a\nc").unwrap();
    assert_eq!(execute(&root, "app", b"read a").unwrap(), b"c");
    fs::create_dir(root.join("app/nested")).unwrap();
    assert!(matches!(
        execute(&root, "app", b"list"),
        Err(Status::Denied)
    ));
}

#[cfg(unix)]
#[test]
fn rejects_observed_symlinks() {
    use std::os::unix::fs::symlink;
    let root = TestDir::new();
    fs::create_dir(root.join("app")).unwrap();
    symlink(root.join("outside"), root.join("app/link")).unwrap();
    assert!(matches!(
        execute(&root, "app", b"list"),
        Err(Status::Denied)
    ));
}
