use super::*;
use mintley::os::timer::{Command, SESSION_MS, View};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("mintley-test-{}-{nanos}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn state(&self) -> PathBuf {
        self.0.join("focus.state")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.state());
        let _ = fs::remove_file(suffixed(&self.state(), ".lock"));
        let _ = fs::remove_file(suffixed(&self.state(), ".hide-nav"));
        let _ = fs::remove_file(suffixed(&self.state(), ".clock-12h"));
        let _ = fs::remove_file(suffixed(&self.state(), ".alarms"));
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn time_format_survives_reopen_independently_of_navigation() {
    let dir = TestDir::new();
    let store = Store::open(dir.state()).unwrap();
    assert!(!store.twelve_hour());
    store.save_twelve_hour(true).unwrap();
    store.save_navigation(true).unwrap();
    drop(store);
    let store = Store::open(dir.state()).unwrap();
    assert!(store.twelve_hour());
    assert!(store.navigation_hidden());
    store.save_twelve_hour(false).unwrap();
    assert!(!store.twelve_hour());
    assert!(store.navigation_hidden());
}

#[test]
fn clock_settings_survive_reopen_and_ignore_corrupt_files() {
    let dir = TestDir::new();
    let state = mintley::apps::clock::State::parse(
        &mintley::apps::clock::State::default()
            .encode_text()
            .replacen("1,0,", "1,1,", 1),
    )
    .unwrap();
    let store = Store::open(dir.state()).unwrap();
    assert_eq!(store.clock_state(), mintley::apps::clock::State::default());
    store.save_clock(state).unwrap();
    store.save_clock(state).unwrap();
    drop(store);
    let store = Store::open(dir.state()).unwrap();
    assert_eq!(store.clock_state(), state);
    fs::write(suffixed(&dir.state(), ".alarms"), [b'x'; 200]).unwrap();
    assert_eq!(store.clock_state(), mintley::apps::clock::State::default());
}

#[test]
fn navigation_setting_survives_a_restart_independently_of_the_timer() {
    let dir = TestDir::new();
    let store = Store::open(dir.state()).unwrap();
    assert!(!store.navigation_hidden());
    store.save_navigation(true).unwrap();
    drop(store);
    let store = Store::open(dir.state()).unwrap();
    assert!(store.navigation_hidden());
    store.save_navigation(false).unwrap();
    assert!(!store.navigation_hidden());
}

#[test]
fn running_timer_advances_through_sleep_and_restart() {
    let dir = TestDir::new();
    let mut store = Store::open(dir.state()).unwrap();
    let mut timer = store.load().unwrap();
    assert_eq!(timer.view(0), View::Ready);
    timer.update(10, Some(Command::Start));
    store.save(&timer).unwrap();

    // Simulated sleep reloads the same snapshot at a later time.
    assert_eq!(store.load().unwrap().view(120_010), View::Running(23));
    drop(store);

    let mut store = Store::open(dir.state()).unwrap();
    let mut timer = store.load().unwrap();
    assert!(timer.update(SESSION_MS + 10, None));
    assert_eq!(timer.view(SESSION_MS + 10), View::Finished);
    store.save(&timer).unwrap();
    assert_eq!(store.load().unwrap().view(0), View::Finished);
}

#[test]
fn paused_timer_and_reset_survive_restart() {
    let dir = TestDir::new();
    {
        let mut store = Store::open(dir.state()).unwrap();
        let mut timer = store.load().unwrap();
        timer.update(0, Some(Command::Start));
        store.save(&timer).unwrap();
        timer.update(120_000, Some(Command::Pause));
        store.save(&timer).unwrap();
    }
    let mut store = Store::open(dir.state()).unwrap();
    let mut timer = store.load().unwrap();
    assert_eq!(timer.view(SESSION_MS * 10), View::Paused(23));
    timer.update(SESSION_MS * 10, Some(Command::Reset));
    store.save(&timer).unwrap();
    drop(store);
    assert_eq!(
        Store::open(dir.state()).unwrap().load().unwrap(),
        Timer::default()
    );
}

#[test]
fn corrupt_state_is_left_intact_and_open_store_is_exclusive() {
    let dir = TestDir::new();
    fs::write(dir.state(), b"invalid").unwrap();
    let store = Store::open(dir.state()).unwrap();
    assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert!(Store::open(dir.state()).is_err());
    assert_eq!(fs::read(dir.state()).unwrap(), b"invalid");
}
