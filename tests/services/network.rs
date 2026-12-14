use super::*;

#[test]
fn policy_accepts_only_canonical_allowed_destinations() {
    for url in ["https://8.8.8.8/", "https://1.1.1.1:443/path?q=1"] {
        assert!(validate(url, false).is_ok(), "{url}");
    }
    for url in [
        "http://192.168.1.1/",
        "https://10.2.3.4:443/",
        "http://172.31.0.1/",
    ] {
        assert!(validate(url, true).is_ok(), "{url}");
    }
    for url in [
        "https://localhost/",
        "https://example.com/",
        "https://127.0.0.1/",
        "https://169.254.169.254/",
        "https://10.1.2.3/",
        "https://192.168.1.1/",
        "http://8.8.8.8/",
        "https://100.64.0.1/",
        "https://224.0.0.1/",
        "https://010.0.0.1/",
        "https://0x7f000001/",
        "https://user@8.8.8.8/",
        "https://8.8.8.8:0/",
        "https://8.8.8.8\\@127.0.0.1/",
        "https://[::1]/",
        "https://8.8.8.8/#x",
    ] {
        assert!(validate(url, false).is_err(), "{url}");
    }
    assert!(validate("https://8.8.8.8/", true).is_err());
}

#[test]
fn redirects_are_checked_before_each_transport_call() {
    let mut calls = Vec::new();
    let result = fetch(
        "https://8.8.8.8/a",
        false,
        8,
        || Ok(()),
        |url, _, _| {
            calls.push(url.to_string());
            Ok(if calls.len() == 1 {
                Response::Redirect("/next".into())
            } else {
                Response::Redirect("https://192.168.1.1/".into())
            })
        },
    );
    assert!(matches!(result, Err(Status::Denied)));
    assert_eq!(calls, ["https://8.8.8.8/a", "https://8.8.8.8/next"]);
    let mut count = 0;
    assert!(matches!(
        fetch(
            "https://8.8.8.8",
            false,
            8,
            || Ok(()),
            |_, _, _| {
                count += 1;
                Ok(Response::Redirect("/loop".into()))
            }
        ),
        Err(Status::Failed)
    ));
    assert_eq!(count, 5);
}

#[test]
fn bounds_and_offline_transport_errors_propagate() {
    assert!(matches!(
        fetch(
            "https://8.8.8.8",
            false,
            0,
            || Ok(()),
            |_, _, _| unreachable!()
        ),
        Err(Status::Invalid)
    ));
    assert!(matches!(
        fetch(
            "https://8.8.8.8",
            false,
            257,
            || Ok(()),
            |_, _, _| unreachable!()
        ),
        Err(Status::Invalid)
    ));
    assert!(matches!(
        fetch(
            "https://8.8.8.8",
            false,
            2,
            || Ok(()),
            |_, _, _| Ok(Response::Body(vec![1, 2, 3]))
        ),
        Err(Status::Capacity)
    ));
    assert!(matches!(
        fetch(
            "https://8.8.8.8",
            false,
            2,
            || Ok(()),
            |_, _, _| Err(Status::Failed)
        ),
        Err(Status::Failed)
    ));
    assert_eq!(
        fetch(
            "https://8.8.8.8",
            false,
            2,
            || Ok(()),
            |_, _, _| Ok(Response::Body(vec![1, 2]))
        )
        .unwrap(),
        [1, 2]
    );
}

#[test]
fn revoked_grants_stop_a_redirect_before_another_request_is_sent() {
    let calls = std::cell::Cell::new(0);
    let response = fetch(
        "http://192.168.1.1/start",
        true,
        64,
        || {
            if calls.get() == 0 {
                Ok(())
            } else {
                Err(Status::Denied)
            }
        },
        |_, _, _| {
            calls.set(calls.get() + 1);
            Ok(Response::Redirect("/next".into()))
        },
    );
    assert!(matches!(response, Err(Status::Denied)));
    assert_eq!(calls.get(), 1);
}

#[test]
fn custom_servers_are_canonical_and_scoped() {
    assert_eq!(
        DestinationPolicy::Numeric.permission("http://192.168.1.1:8080"),
        Some(Permission::LocalNetwork)
    );
    assert_eq!(
        DestinationPolicy::Numeric.permission("https://8.8.8.8/path"),
        Some(Permission::Internet)
    );
    for url in [
        "http://8.8.8.8",
        "https://example.com",
        "http://127.0.0.1",
        "https://169.254.169.254",
        "https://010.0.0.1",
        "https://user@192.168.1.1",
        "https://1.1.1.1\\@10.0.0.1",
    ] {
        assert_eq!(DestinationPolicy::Numeric.permission(url), None, "{url}");
    }
    assert_eq!(
        DestinationPolicy::Cloud.permission("https://cdn.example.com/image"),
        Some(Permission::Internet)
    );
    assert_eq!(
        DestinationPolicy::Cloud.permission("https://0x7f000001/image"),
        None
    );
    assert_eq!(
        DestinationPolicy::Cloud.permission("https://127.0.0.1/image"),
        None
    );
    assert_eq!(
        DestinationPolicy::Cloud.permission("http://192.168.1.1/image"),
        Some(Permission::LocalNetwork)
    );
}

#[test]
fn cloud_and_numeric_policies_share_address_boundaries() {
    for url in [
        "https://10.1.2.3",
        "http://172.16.0.1:8080/a",
        "https://172.32.0.1",
        "https://192.168.3.4",
        "https://127.0.0.1",
        "https://0.0.0.0",
        "https://169.254.169.254",
        "https://192.0.2.1",
        "https://100.64.0.1",
        "https://224.0.0.1",
        "http://8.8.8.8",
        "https://8.8.8.8:0",
    ] {
        let required = DestinationPolicy::Numeric.permission(url);
        assert_eq!(DestinationPolicy::Cloud.permission(url), required, "{url}");
        assert_eq!(
            validate(url, true).is_ok(),
            required == Some(Permission::LocalNetwork),
            "{url}"
        );
        assert_eq!(
            validate(url, false).is_ok(),
            required == Some(Permission::Internet),
            "{url}"
        );
    }
    for url in [
        "http://cdn.example.com",
        "https://a..com",
        "https://a-.com",
        "https://a.com:65536",
    ] {
        assert_eq!(DestinationPolicy::Cloud.permission(url), None, "{url}");
    }
}
