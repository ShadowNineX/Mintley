use super::*;
use std::time::Duration;

#[test]
fn idle_workers_are_reused_and_busy_workers_do_not_queue_more_work() {
    let mut workers = Workers::<_, 2>::new("test", 128 * 1024);
    let (release, wait) = mpsc::channel();
    let first = workers
        .submit(move || {
            wait.recv().unwrap();
            thread::current().id()
        })
        .unwrap();
    let (finish, held) = mpsc::channel();
    let second = workers
        .submit(move || {
            held.recv().unwrap();
            thread::current().id()
        })
        .unwrap();
    assert_eq!(
        workers.submit(|| panic!()).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    release.send(()).unwrap();
    let id = first.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..50 {
        let next = workers.submit(|| thread::current().id()).unwrap();
        assert_eq!(next.recv_timeout(Duration::from_secs(2)).unwrap(), id);
    }
    finish.send(()).unwrap();
    assert_ne!(second.recv_timeout(Duration::from_secs(2)).unwrap(), id);
}

#[test]
fn abandoned_receiver_does_not_consume_the_next_reply() {
    let mut workers = Workers::<_, 1>::new("test", 128 * 1024);
    drop(workers.submit(|| 1).unwrap());
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let next = loop {
        match workers.submit(|| 2) {
            Ok(rx) => break rx,
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                thread::yield_now()
            }
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(next.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
}

#[test]
fn cancelling_a_reply_does_not_allow_suspend_during_io() {
    let mut workers = Workers::<(), 2>::new("test", 128 * 1024);
    assert!(workers.is_idle());
    let (release, wait) = mpsc::channel();
    drop(workers.submit(move || wait.recv().unwrap()).unwrap());
    workers
        .submit(|| ())
        .unwrap()
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    assert!(!workers.is_idle());
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !workers.is_idle() {
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
}
