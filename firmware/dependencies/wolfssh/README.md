# Mintley SSH transport

This component uses the stable wolfSSH 1.6.0 and wolfCrypt from wolfSSL 5.9.4. `ssh.lock` records their source commit and archive SHA-256. Both upstream releases use GPLv3-compatible terms or a commercial license. [wolfSSH licensing](https://github.com/wolfSSL/wolfssh/blob/v1.6.0-stable/LICENSING) · [wolfSSL licensing](https://github.com/wolfSSL/wolfssl/blob/v5.9.4-stable/COPYING)

Build the component with `MINTLEY_SSH_CACHE` set to the absolute source cache path used by `firmware/tools/fetch-ssh.sh`. The script defaults to `target/esp-tools/ssh` at the workspace root. `esp-idf-sys` generates Rust bindings from `include/mintley_ssh.h` using the same library settings as CMake. The listener, key storage, authorization callback, terminal, and SFTP session control live in `src/os/esp/services/ssh`.

After mounting the `/data` VFS and enabling Wi-Fi, provision one approved OpenSSH `ssh-ed25519` or `ecdsa-sha2-nistp256` public key. The first successful start generates a P-256 host key and persists it in `/data/ssh/host-p256.der`. Subsequent starts reuse that identity. SSH uses the account `mintley` and public-key authentication. [Emulator SSH run instructions](../../../docs/using-mintley.md#sideloading-and-ssh)

The SSH task is separate from the firmware event loop and serves one client at a time. SFTP starts in `/home` and uses the same virtual root as the shell. Mintley uses a symlink-free FAT volume and stores credentials outside the shell’s filesystem view. The build leaves port forwarding, SSH agent forwarding, and legacy SCP disabled. [wolfSSH SFTP confinement contract](https://github.com/wolfSSL/wolfssh/blob/v1.6.0-stable/wolfssh/wolfsftp.h#L216-L256)
