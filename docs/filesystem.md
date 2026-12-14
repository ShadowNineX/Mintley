# Mintley filesystem

The [USB shell](hardware.md#windows-usb-shell), [SSH shell and SFTP](using-mintley.md#sideloading-and-ssh) start in `/home`. They share the same files on the ESP's wear-leveled FAT partition. The simulator saves the volume alongside its emulated NVS on normal exit.

| Path | Contents |
| --- | --- |
| `/bin` | Read-only entries for OS commands. The commands themselves are compiled into the firmware. |
| `/usr/bin` | Read-only launchers created by the app installer. The app catalog determines which launchers exist at boot. |
| `/etc` | Device settings. Set `/etc/keyboard` to `us` or `sv` for the next Wi-Fi keyboard. The independent `/etc/wifi` and `/etc/bluetooth` switches store `on` or `off`. Settings applies changes immediately. Manual edits take effect on reboot. Mintley manages `/etc/os-release`. |
| `/home` | Documents, uploads and offline playlists under `/home/trmnl`. |
| `/var/lib` | App state, including the TRMNL cache under `/var/lib/trmnl`. |
| `/tmp` | Scratch space backed by the same flash volume. Files can survive a restart. |

## Using the shell

```sh
help
help ls
pwd
ls -lah
ls -l /bin /usr/bin
/bin/cat /etc/os-release
echo sv > /etc/keyboard
mkdir drafts
printf 'Hello Mintley' | cat > drafts/note.txt
apps list
```

Use `ls -lah` for a long listing with dot files and human-readable sizes. `-A` omits `.` and `..`, `-d` lists the directory itself, `-F` marks directories and launchers, `-1` shows names only, `-t` and `-S` sort by time and size, and `-r` reverses the order. Use `--` before names beginning with a dash. The long format shows effective access for the Mintley admin, size and the file modification time in UTC. The access columns describe the virtual namespace on FAT.

`clear` homes the cursor and erases the visible terminal and scrollback where supported. `clear -x` retains scrollback. **Ctrl+L** clears the screen and redraws your unfinished line. None of these refresh the e-paper panel.

Use `date` for the local clock or `date -u` for UTC. Both show the offset and time source. On the X, `SNTP` confirms [network time](hardware.md#operation), `USB` indicates a manual time setting and `system` indicates a valid clock without a recorded sync this boot.

Use `reboot` to restart Mintley. On an X, `reboot bootloader` enters [USB flash mode](hardware.md#updating-mintley-or-restoring-stock) without writing firmware. Finish uploads first. The OS waits for the shell to close before restarting. Release the USB client with Ctrl+] before connecting a flasher. The emulator rejects USB bootloader mode.

Press **Tab** at the end of the line to complete a command, installed app, subcommand or path. Tab extends a shared prefix. Press it again to list up to 64 candidates. For example, type `wi`, Tab, `sta`, Tab and Enter to check Wi-Fi status. Tab never submits the command.

Use **Up** and **Down** to browse the last 16 commands in this USB or SSH session. Press **Enter** to run the displayed line. Down past the newest command restores your unfinished line. **Ctrl+C** discards your edits. History stays in RAM and disappears when the session ends. Blank lines, adjacent duplicates, commands starting with a space, ordinary `wifi connect` lines and hidden password input are excluded.

### Changing the SSH password

**Settings → Remote shell (SSH)** turns the listener on until you switch it off or reboot. When Mintley requests first-login setup, select the row again to display a five-minute, single-use code. Connect with an interactive SSH terminal as `mintley` on port 22, enter the code at the hidden password prompt and choose the replacement twice. This setup login cannot run a command or open SFTP. Reconnect with the new password. For incoming connections on the X, use the S3 Wi-Fi path described in [the modem guide](modem.md).

In an interactive SSH or USB session run `passwd` with no arguments. Enter the existing password if configured, then type the replacement twice. Use 15–96 printable ASCII characters. Input stays hidden. Ctrl+C cancels the change. Never put a password on a command line.

For a forgotten password, stop SSH, select **Reset SSH password** in Settings and confirm on the device. Leaving the setup screen, expiry or five unsuccessful attempts end the code. The old password stays valid until a replacement is committed. Provisioned public keys are separate. Protect physical access to the panel, USB and unencrypted flash.

### Wi-Fi and Bluetooth LE

The console and Settings share radio power switches, scan results and connection state. Use `wifi` or `bluetooth` alone to see status. Both accept `on`, `off`, `status`, `scan`, `list`, `connect` and `disconnect`. Scans can take several seconds. `list` shows the latest results without starting another scan.

When connected, `wifi status` prints the station IPv4 address when available and the [same signal reading and bar count](modem.md#signal-strength) as the status bar. A scan can show a different access point with the same network name.

| Action | Wi-Fi | Bluetooth LE |
| --- | --- | --- |
| Enable on demand | `wifi on` | `bluetooth on` |
| Discover nearby devices | `wifi scan` | `bluetooth scan` |
| Choose result 1 | `wifi connect 1` | `bluetooth connect 1` |
| Check the result | `wifi status` | `bluetooth status` |
| Leave a connection | `wifi disconnect` | `bluetooth disconnect` |
| Forget saved network | `wifi forget` | — |
| Disable across restarts | `wifi off` | `bluetooth off` |

After a successful join from Settings or USB, Mintley remembers one network and its password. A failed join leaves the previous profile intact. `wifi disconnect` ends the current session. Booting with Wi-Fi on or switching Wi-Fi back on retries the saved connection. **Settings → Wi-Fi → Forget saved network** asks for a second selection. `wifi forget` works immediately. Both stop automatic reconnection on startup without disconnecting the current session.

The profile is in [private, unencrypted settings](services.md), outside shell and SFTP paths. Protect the device and simulator state files accordingly.

Start or forget incoming phone pairings from the [Bluetooth LE page](hardware.md#pairing-over-bluetooth-le).

Use the USB terminal to change the Wi-Fi link. You can also use `wifi connect "My Network"`. Wait for the hidden prompt before entering a passphrase. Never put it on the command line. Enter a blank line for an open network, or press Ctrl+C to cancel. A known open network connects directly. A connection can finish asynchronously, so check status after a few seconds. To protect an SSH session, Mintley refuses to switch, disconnect or disable Wi-Fi while its SSH server is running. Use `exit` and then `~ssh-stop` at the raw USB console, followed by `~shell`. Bluetooth commands control BLE, including connections to connectable peripherals.

Upload a module with SFTP, then install it from the shell with `apps install notes /home/notes.wasm.gz`. Run `notes`, `/usr/bin/notes` or `apps run notes`. A shell invocation runs in the sandbox and reports its return value. Open the app from Apps to see its page. Remove it with `apps remove notes`. The uploaded file stays in `/home` until you remove it.

The shell searches `/bin` before `/usr/bin`. Use the absolute launcher path for an app that shares a built-in name. Uploads and launcher text never execute directly. Mintley resolves the app ID and loads its validated Wasm package from private storage.

## Adding a shell command

[Each command](../src/os/esp/services/shell/commands) has a folder with its usage and handler. Add the module name once to the registry in [commands/mod.rs](../src/os/esp/services/shell/commands/mod.rs). The shell dispatcher, `help`, and the protected `/bin` entries share that registry. BreezyBox handles parsing, pipes, redirects and built-ins like `cd`. Commands such as `cp` bind directly to the pinned upstream implementation. Rust supplies Mintley-specific commands and the option-aware `ls`. SSH and USB both use this shell.

## Storage boundaries

The USB shell, SSH, SFTP and built-in apps use absolute paths such as `/home` and `/var/lib/trmnl`. Only the OS translates these paths to the private ESP-IDF mount under `/data/root`. The mount path, private package slots, SSH keys and NVS are outside that namespace. Paths use forward slashes and UTF-8. Repeated slashes, `.` and `..` resolve within the root. The [path resolver](../src/os/filesystem.rs) rejects FAT drive prefixes, backslashes, control characters, and components ending in a dot or space. FAT names are case-insensitive. Use the lowercase directory names shown above for writes.

This is a single-user administration shell. There are no Unix processes, ownership, executable permission bits or symbolic links. The emulator has a 1 MiB FAT partition and the board layout reserves 9 MiB. Directories, allocation units and the previous version of each updated app also use space. A smaller package may still occupy the same number of allocation units.

Earlier development images used `/data/files` and an NVS keyboard preference. Mintley leaves those bytes alone. It does not import them into the new root. Keep a copy of the emulator state pair before changing builds if you need to recover earlier files.
