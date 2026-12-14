# Background services

A signed package or explicit unsigned development manifest declares service IDs in its service bit mask. Legacy raw and gzip Wasm declare none; an unsigned manifest does not authenticate a publisher. A service has a separate `mintley_service(i32) -> i32` export; it is called in a fresh Wasm instance and does not rerun `mintley_main`. It may use the SDK request and async APIs. Each turn has the same one-page memory and instruction limits as a foreground app. The host retains a pending instance until a result, timeout, cancellation, or fault.

Register a service using a BackgroundExecution request with this 21-byte payload. Integers are little-endian:

| Offset | Type | Meaning |
| --- | --- | --- |
| 0 | u8 | `0` (register) |
| 1 | u32 | service ID, 0–15 |
| 5 | u8 | `0` short, `1` ongoing, `2` scheduled |
| 6 | u32 | delay from the current monotonic time, in milliseconds |
| 10 | u32 | interval in milliseconds for scheduled work; zero otherwise |
| 14 | u32 | timeout in milliseconds, 1–300000 |
| 18 | u16 | permission mask needed by the service |
| 20 | u8 | 1 if it needs the network, otherwise 0 |

Scheduled intervals must be at least one second. A service may request only the resources in its registered permission mask. Network permissions require the network flag. To stop a service, send `[1, service_id as little-endian u32]` as a BackgroundExecution request.

The app must declare the service and permissions in its signed package or explicit unsigned development manifest. Background dispatch and timer wakes require **Always allow** for background execution and each required resource. **While open** applies only to foreground use. Registration alone does not grant access or schedule a wake without those grants. Service resource requests are checked again, including their scopes. For an unasked resource, a due job waits without scheduling a radio wake. When its owner returns, the host may start the already authorized service to learn the exact requested scope. The resource operation remains blocked until consent. An in-flight job requesting a different scope can also wait for the owner to return. Expiry closes only the matching prompt. Back cancels the pending operation. Network, shared-storage and Bluetooth I/O run in bounded workers outside the Wasm lock. There are at most eight background registrations and two background I/O workers; foreground requests use a separate bounded worker pool.

After an ongoing service entry completes successfully, its foreground app may renew or release that service’s wake hold. A background service turn cannot request its own hold; its PreventSleep request returns Unsupported. PreventSleep takes `[service_id: u32, duration_ms: u32]`; zero releases a hold, and a nonzero hold is limited to five minutes. It requires Always grants for BackgroundExecution and each resource required by the service. PreventSleep can be Always or While open. A While open hold can be requested only while the app is visible; hiding it, opening an overlay, or switching owners releases that hold immediately, and returning does not restore it. An Always hold remains active across those visibility changes. Explicit sleep cancels active guest turns, clears holds, and pauses jobs; registrations can resume when the device wakes. Removal, replacement and revocation cancel the corresponding guest state. Work already inside a driver cannot be forcibly interrupted; its eventual response is discarded after cancellation.

Both guest worker pools report outstanding operations to the board loop. Dropping a reply does not make its worker idle. Standby and reboot wait for already submitted I/O. A due service runs its pending I/O turns within its deadline. Waiting for a permission decision does not keep the device awake. A sensor link is released for sleep and can be restored by a later authorized read of the same peer. See [Bluetooth in the SDK](sdk.md).

Registrations and holds are currently held in RAM and do not survive a reboot. Timer scheduling uses monotonic time. The scheduler retries failures with bounded backoff and coalesces missed intervals. See [the service fixture](../src/sdk/examples/service.rs) for registration and a separate async entry. The [board sleep planner](../src/os/power/services.rs) combines guest deadlines and holds with the deadlines of registered native workers. TRMNL keeps its playlist worker, cache and source schedule. Its OS-provided wake source is invalidated on a policy or foreground change. Native work and guest turns have different execution models. See [the verification record](overhaul.md) for what has been tested.

The [ongoing example](../src/sdk/examples/ongoing.rs) starts one service, requests a bounded hold and queues a second job that needs consent for a notification. A completed ongoing entry leaves its registration active. Mintley releases the Wasm instance after the entry finishes. Use scheduled entries for recurring work. Settings lists running or scheduled services under the owning app and can stop them between runs.
