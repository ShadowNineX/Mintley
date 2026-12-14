# Signed app packages

Mintley accepts signed packages and raw or gzip-compressed Wasm development images. A signed package binds the app ID, positive monotonic version, permission mask, service mask, public key and encoded module with Ed25519. The module remains limited to 16 KiB after decompression; the whole package is limited to 16,544 bytes. A signature identifies a publisher after the first installation; it does not establish a trusted publisher on its own. Verify the source before the first install.

Build the host tool with the `tooling` feature of `mintley-services`. Set `MINTLEY_SIGNING_SEED` in the process environment to a 64-digit hexadecimal Ed25519 seed using a secure credential workflow, then run:

```text
mintley-sign <app-id> <version> <permissions-mask> <services-mask> <input.wasm> <output.pkg>
```

Masks are decimal unsigned integers. Permission bits 0 through 7 are internet, local network, notifications, shared storage, Bluetooth, device info, background and prevent sleep. Service bits identify declared services. Declarations do not themselves grant access. Keep the seed private and retain it securely; losing it prevents updates to an installed signed app. The output must not already exist. The tool accepts raw or gzip-compressed Wasm, and the device validates the module when installing.

For local development, create an explicitly unsigned manifest without a signing seed:

```text
mintley-sign --unsigned <app-id> <version> <permissions-mask> <services-mask> <input.wasm> <output.pkg>
```

This declares permissions and services but provides no publisher authentication. Its fingerprint covers the app ID, version, both declaration masks and decoded module bytes, so changing gzip encoding alone does not change it. Legacy raw and gzip images declare no permissions or services. Declarations still require user grants.

Install packages through the regular app installer using the same ID as the declaration. Subsequent signed updates must use the same key and a strictly higher version. An unsigned image cannot replace a signed install. To switch publishers or install an older version, uninstall first; this resets the install identity and grants. Signed updates retain the identity for that installation. Uninstalling and reinstalling produces a new identity.

If the newest committed package is corrupt, Mintley skips that app during startup and preserves its files and launcher for recovery. Other apps remain available. Unrelated disk errors still surface. If you intend to discard the damaged installation and know its ID, run `apps remove <id>` in the shell. A hidden app is absent from the normal list.

Uninstall syncs a `.removing` marker before removing grants, both slots and the launcher. If interrupted, the marker blocks launch and reinstall until you repeat the removal. On a full volume, marker creation can fail. A damaged package may make its old grant record impossible to identify. Such a record can remain in NVS. A new install uses a fresh nonce and cannot inherit those grants. [Recovery tests](../tests/firmware/app-store-rig.rs) exercise these paths with simulated storage failures.

### Offline USB transport

With the X running and the port free, use `python firmware/tools/usb_install.py --port COM3 demo demo.pkg` from the repository root. The [client](../firmware/tools/usb_install.py) starts a trusted USB terminal, declares the identifier and length, checks every 64-byte chunk acknowledgment and commits only the complete transfer. Short transfers, overflows and malformed data fail. Disconnecting discards unfinished data. USB, SFTP plus shell and URL installs share the same package and update rules. No SSH listener or download URL is needed for USB.

### Commit and recovery

Packages are stored in alternating committed slots. An interrupted write before its commit marker leaves the previous committed slot available. A damaged nonzero commit marker or corrupt newest committed payload fails closed instead of restoring an older package and grants. A partial commit marker can also fail closed. The format is `MINTPKG1`, a zero-padded 20-byte ID, little-endian u64 version, little-endian u16 permission and service masks, 32-byte public key, little-endian u32 encoded image length, 64-byte signature, then the encoded image. The signature covers all fields preceding the signature followed by the image. Unsigned development manifests use `MINTDEV1`, the same ID, version and masks, then a little-endian u32 encoded image length and the image; they never contain a signing key or signature.

The version check applies to normal installs, not physical flash rollback: restoring an older complete slot or filesystem backup can restore an older version and its install identity. A fully erased commit marker is indistinguishable from an interrupted invalidation. Slot checksums detect accidental corruption; they do not authenticate storage against an attacker with flash write access.
