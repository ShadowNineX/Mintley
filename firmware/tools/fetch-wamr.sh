#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/../.." && pwd)
cache="$root/target/esp-tools/wamr"
downloads="$root/target/esp-tools/downloads"
read -r revision checksum < "$here/../dependencies/wamr/wamr.lock"
mkdir -p -- "$cache" "$downloads"

archive="$downloads/wamr-$revision.tar.gz"
source_dir="$cache/$revision"
exec 9>"$cache/fetch.lock"
flock 9

verify() {
    printf '%s  %s\n' "$checksum" "$1" | sha256sum --check --status
}

if [[ ! -f "$archive" ]]; then
    download=$(mktemp "$downloads/wamr.XXXXXXXX")
    trap 'rm -f -- "$download"' EXIT
    curl --fail --location --silent --show-error --retry 2 \
        "https://codeload.github.com/wasm-micro-runtime/wasm-micro-runtime/tar.gz/$revision" \
        --output "$download"
    if ! verify "$download"; then
        echo 'WAMR download checksum mismatch.' >&2
        exit 1
    fi
    mv -T -- "$download" "$archive"
fi

if ! verify "$archive"; then
    echo "WAMR archive checksum mismatch at $archive." >&2
    exit 1
fi

if [[ ! -d "$source_dir" ]]; then
    staging=$(mktemp -d "$cache/wamr.XXXXXXXX")
    tar -xzf "$archive" -C "$staging" --strip-components=1 --no-same-owner
    mv -T -- "$staging" "$source_dir"
fi
