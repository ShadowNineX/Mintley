#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/../.." && pwd)
cache=${MINTLEY_SSH_CACHE:-$root/target/esp-tools/ssh}
downloads="$root/target/esp-tools/downloads"
mkdir -p -- "$cache" "$downloads"
exec 9>"$cache/fetch.lock"
flock 9

temp=
trap 'if [[ -n "$temp" && -f "$temp" ]]; then rm -f -- "$temp"; fi' EXIT
while read -r name revision checksum; do
    archive="$downloads/$name-$revision.tar.gz"
    dest="$cache/$name-$revision"
    if [[ ! -f "$archive" ]]; then
        temp=$(mktemp "$downloads/$name.XXXXXXXX")
        curl --fail --location --silent --show-error --retry 2 \
            "https://codeload.github.com/wolfSSL/$name/tar.gz/$revision" --output "$temp"
        printf '%s  %s\n' "$checksum" "$temp" | sha256sum --check --status
        mv -T -- "$temp" "$archive"
        temp=
    fi
    if ! printf '%s  %s\n' "$checksum" "$archive" | sha256sum --check --status; then
        echo "$name archive checksum mismatch at $archive." >&2
        exit 1
    fi
    if [[ ! -d "$dest" ]]; then
        staging=$(mktemp -d "$cache/$name.XXXXXXXX")
        tar -xzf "$archive" -C "$staging" --strip-components=1 --no-same-owner
        mv -T -- "$staging" "$dest"
    fi
done < "$here/../dependencies/wolfssh/ssh.lock"
