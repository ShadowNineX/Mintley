# App network access

App network requests use the app's approved Internet or local-network permission. The firmware checks the requested destination again at every redirect, limits the response to 256 bytes and uses the existing HTTP transport's timeouts. App requests carry no privileged service headers or credentials. System downloads remain separate.

The current app transport accepts canonical dotted-decimal IPv4 literals only. Internet access requires HTTPS and a public address. Local-network access permits HTTP or HTTPS to RFC 1918 private addresses; loopback, link-local, multicast, reserved and other special-use ranges are rejected. The two permission classes cannot redirect into one another. HTTPS certificates must validate for the literal address. IPv6 and DNS hostnames are unavailable: the existing HTTP and C5 modem transports resolve hostnames internally and cannot pin a previously checked address. Supporting names safely requires pinning the checked destination while retaining the original TLS server name.

The HTTP client uses a five-second I/O timeout and a twenty-second body-read deadline per request, and the app policy limits redirects to four. These are not a guaranteed wall-clock deadline for the complete operation: the existing header-read path does not expose a hard deadline. The app network API should not be treated as having a hard execution deadline until the transport can enforce one.

## Verify public HTTPS in the emulator

Build the [SDK examples and signer](sdk.md#emulator-checks), then run the public HTTPS test explicitly. The standard emulator suite uses local fixtures.

```sh
python3 -B tests/firmware/internet_https.py --cloudflare
```

The test uses disposable flash and signs one event app and one async app. Each sends a fixed query for `example.invalid` to `1.1.1.1` using the production TLS certificate bundle. It checks the DNS reply, rejects destinations outside the approved permission, and repeats after revoking Internet access. The endpoint sees the connection's source IP and receives only the synthetic query. [Cloudflare DNS wire-format documentation](https://developers.cloudflare.com/1.1.1.1/encryption/dns-over-https/make-api-requests/dns-wireformat/)
