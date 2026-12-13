# Mintley filesystem

The [SSH shell and SFTP](../README.md#sideloading-and-ssh) both start in `/home`. They share the same files on the ESP's wear-leveled FAT partition. The simulator saves the volume alongside its emulated NVS on normal exit.

| Path | Contents |
| --- | --- |
| `/bin` | Read-only entries for OS commands. The commands themselves are compiled into the firmware. |
| `/usr/bin` | Read-only launchers created by the app installer. The app catalog determines which launchers exist at boot. |
| `/etc` | Device settings. Set `/etc/keyboard` to `us` or `sv` for the next Wi-Fi keyboard. Mintley manages `/etc/os-release`. |
| `/home` | Documents, uploads and offline playlists under `/home/trmnl`. |
| `/var/lib` | App state, including the TRMNL cache under `/var/lib/trmnl`. |
| `/tmp` | Scratch space backed by the same flash volume. Files can survive a restart. |

## Using the shell

```sh
pwd
ls /
/bin/cat /etc/os-release
echo sv > /etc/keyboard
mkdir drafts
printf 'Hello Mintley' | cat > drafts/note.txt
apps list
/usr/bin/clock
```

Upload a module with SFTP, then install it from the shell with `apps install notes /home/notes.wasm.gz`. Run `notes`, `/usr/bin/notes` or `apps run notes`. A shell invocation runs in the sandbox and reports its return value. Open the app from Apps to see its page. Remove it with `apps remove notes`. The uploaded file stays in `/home` until you remove it.

The shell searches `/bin` before `/usr/bin`. Use the absolute launcher path for an app that shares a built-in name. Uploads and launcher text never execute directly. Mintley resolves the app ID and loads its validated Wasm package from private storage.

## Storage boundaries

The shell and SFTP resolve paths inside `/data/root`. The mount path, private package slots, SSH keys and NVS are outside that namespace. Paths use forward slashes and UTF-8. Repeated slashes, `.` and `..` resolve within the root. The [path resolver](../src/os/filesystem.rs) rejects FAT drive prefixes, backslashes, control characters, and components ending in a dot or space. FAT names are case-insensitive. Use the lowercase directory names shown above for writes.

This is a single-user administration shell. There are no Unix processes, ownership, executable permission bits or symbolic links. The emulator has a 1 MiB FAT partition and the board layout reserves 9 MiB. Directories, allocation units and the previous version of each updated app also use space. A smaller package may still occupy the same number of allocation units.

Earlier development images used `/data/files` and an NVS keyboard preference. Mintley leaves those bytes alone. It does not import them into the new root. Keep a copy of the emulator state pair before changing builds if you need to recover earlier files.
