#![cfg_attr(target_arch = "wasm32", no_std)]

mod internet_fixture;

async fn app() -> i32 {
    let mut result = 0;
    for (index, (permission, url)) in internet_fixture::REQUESTS.into_iter().enumerate() {
        result |= match mintley_sdk::request_async(permission, url).await {
            Ok(response) => internet_fixture::result(index, response.status, response.payload()),
            Err(status) => internet_fixture::result(index, status, &[]),
        };
    }
    result
}

mintley_sdk::async_main!(app);
