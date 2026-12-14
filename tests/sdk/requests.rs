use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
use mintley_sdk::{MAX_PAYLOAD_BYTES, PENDING, Permission, Status};

#[test]
fn event_requests_are_bounded_and_unavailable_on_native() {
    assert_eq!(
        mintley_sdk::submit(Permission::Internet, &[0; MAX_PAYLOAD_BYTES + 1]),
        Err(Status::Invalid)
    );
    for permission in Permission::ALL {
        assert_eq!(
            mintley_sdk::submit(permission, b""),
            Err(Status::Unsupported)
        );
    }
}

struct TwoTurns(u8);
impl Future for TwoTurns {
    type Output = i32;
    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<i32> {
        self.0 += 1;
        if self.0 == 1 {
            Poll::Pending
        } else {
            Poll::Ready(self.0 as i32)
        }
    }
}

#[test]
fn async_executor_retains_state_and_does_not_recreate_the_future() {
    // This test is the only user of the singleton executor, and calls it serially.
    unsafe {
        assert_eq!(mintley_sdk::run_async(|| TwoTurns(0)), PENDING);
        assert_eq!(
            mintley_sdk::run_async(|| panic!("future was recreated") as TwoTurns),
            2
        );
    }
}

#[test]
fn shared_request_and_response_copy_and_check_payloads() {
    use mintley_api::request::{Request, Response};
    let mut bytes = [1, 2, 3];
    let request = Request::new(1, Permission::SharedStorage, &bytes).unwrap();
    bytes[0] = 9;
    assert_eq!(request.payload(), &[1, 2, 3]);
    assert!(Request::new(0, Permission::Internet, &[]).is_none());
    assert!(Request::new(1, Permission::Internet, &[0; MAX_PAYLOAD_BYTES + 1]).is_none());
    let response = Response::new(1, Status::Success, &bytes).unwrap();
    assert_eq!(response.payload(), &[9, 2, 3]);
}
