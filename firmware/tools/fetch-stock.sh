#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/../.." && pwd)
cache="$root/target/stock"
trmnl=4ffa33acbe317e559aa50ee505ffa5fe4ed0272d
fastepd=9a84c35e52849f9f22d2a7ad5231ef501be49e04
mkdir -p -- "$cache/trmnl-$trmnl" "$cache/fastepd-$fastepd"

fetch() {
    local repository=$1 revision=$2 archive=$3 digest=$4
    if [[ ! -s "$archive" ]]; then
        curl --fail --location --silent --show-error --retry 2 \
            "https://codeload.github.com/$repository/tar.gz/$revision" -o "$archive.part"
        mv -f -- "$archive.part" "$archive"
    fi
    printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --status || {
        printf 'Unexpected checksum for %s\n' "$archive" >&2
        exit 1
    }
}

fetch usetrmnl/trmnl-firmware "$trmnl" "$cache/trmnl-$trmnl.tar.gz" \
    e235ec5637b406fdf280a08c5e991b3360d9b9254c1bd80806a105ce861e0c2f
if [[ ! -f "$cache/trmnl-$trmnl/.extracted" || ! -f "$cache/trmnl-$trmnl/src/display.cpp" ]]; then
tar -xzf "$cache/trmnl-$trmnl.tar.gz" --strip-components=1 --wildcards \
    -C "$cache/trmnl-$trmnl" \
    '*/LICENSE' '*/platformio.ini' '*/boards/*' '*/sdkconfigs/sdkconfig.TRMNL_X*' \
    '*/lib/IQS323/*' '*/lib/trmnl_x/*' '*/lib/BMA530_SensorAPI/*' '*/lib/BQ27427/*' \
    '*/include/config.h' '*/include/display.h' '*/include/power.h' '*/include/wifi_*.h' \
    '*/src/display.cpp' '*/src/power/*' '*/src/wifi_*.cpp' '*/components/esp-serial-flasher/*'
touch "$cache/trmnl-$trmnl/.extracted"
fi

fetch bitbank2/FastEPD "$fastepd" "$cache/fastepd-$fastepd.tar.gz" \
    1718630fcaaa29d419b978d53554104ac14abe7ffe3c43928d9e13d618a85e71
if [[ ! -f "$cache/fastepd-$fastepd/.extracted" ]]; then
    tar -xzf "$cache/fastepd-$fastepd.tar.gz" --strip-components=1 -C "$cache/fastepd-$fastepd"
    touch "$cache/fastepd-$fastepd/.extracted"
fi

if [[ ${1:-} == --paths ]]; then
    printf '%s\n' "$cache/trmnl-$trmnl" "$cache/fastepd-$fastepd"
    exit 0
fi

printf 'Stock TRMNL drivers in %s\nPinned FastEPD in %s\n' "$cache/trmnl-$trmnl" "$cache/fastepd-$fastepd"
