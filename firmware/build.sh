#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/.." && pwd)
tools="$root/target/esp-tools"
toolchain=${MINTLEY_ESP_TOOLCHAIN:-esp}
features=()
case "${1:-}" in
    --board)
        out="$root/target/trmnl-x"
        mkdir -p -- "$out"
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/build}"
        paths=$(bash "$here/tools/fetch-stock.sh" --paths)
        export MINTLEY_STOCK_DIR="${paths%%$'\n'*}" MINTLEY_FASTEPD_DIR="${paths##*$'\n'}"
        grep -Ev '^CONFIG_(ESP_CONSOLE_UART_DEFAULT|ESP_MAIN_TASK_STACK_SIZE|PARTITION_TABLE_CUSTOM_FILENAME)=' \
            "$here/sdkconfig.defaults" > "$out/sdkconfig.defaults"
        cat "$here/sdkconfig.trmnl-x" >> "$out/sdkconfig.defaults"
        export ESP_IDF_SDKCONFIG_DEFAULTS="$out/sdkconfig.defaults"
        export ESP_IDF_GLOB_MINTLEY_PARTITIONS="partitions.trmnl-x.csv"
        # esp-idf-sys resolves environment-supplied headers from its build directory.
        cat > "$out/panel.toml" <<EOF
[[extra_components]]
component_dirs = ["$here/dependencies/fastepd"]
bindings_header = "$here/dependencies/fastepd/include/mintley_fastepd.h"
bindings_module = "fastepd"
EOF
        export ESP_IDF_SYS_EXTRA_COMPONENTS_FILE="$out/panel.toml"
        features=(--features trmnl-x)
        ;;
    "")
        out="$root/target/esp32s3"
        export ESP_IDF_SDKCONFIG_DEFAULTS="$here/sdkconfig.defaults"
        ;;
    *) echo "Usage: bash firmware/build.sh [--board]" >&2; exit 2 ;;
esac
build="${CARGO_TARGET_DIR:-$out}/xtensa-esp32s3-espidf/release"

if [[ -x "$tools/cargo/bin/rustup" ]]; then
    export RUSTUP_HOME="$tools/rustup" CARGO_HOME="$tools/cargo"
    export PIP_CACHE_DIR="${PIP_CACHE_DIR:-$tools/pip-cache}"
    export PATH="$tools/venv/bin:$tools/bin:$CARGO_HOME/bin:$PATH"
    if [[ -d "$tools/python" ]]; then
        python=$(find "$tools/python" -maxdepth 3 -name python3 -print -quit)
        if [[ -n "$python" ]]; then
            export PATH="${python%/*}:$PATH"
        fi
    fi
    if [[ -z "${IDF_PATH:-}" && -d "$tools/idf-source/components" ]]; then
        export IDF_PATH="$tools/idf-source"
    fi
    if [[ -z "${LIBCLANG_PATH:-}" && -d "$RUSTUP_HOME/toolchains/esp" ]]; then
        clang=$(find "$RUSTUP_HOME/toolchains/esp" -name libclang.so -print -quit)
        if [[ -n "$clang" ]]; then
            export LIBCLANG_PATH="${clang%/*}"
        fi
    fi
    if [[ -z "${MINTLEY_ESP_TOOLCHAIN:-}" ]] && ! rustc +esp --version >/dev/null 2>&1; then
        for candidate in mintley-local mintley-esp; do
            if rustc "+$candidate" --version >/dev/null 2>&1; then
                toolchain=$candidate
                break
            fi
        done
    fi
fi

bash "$here/tools/fetch-wamr.sh"
bash "$here/tools/fetch-ssh.sh"
bash "$here/tools/fetch-breezybox.sh"
cd -- "$root"
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=-zstack-size=4096 -C link-arg=--max-memory=65536 -C strip=symbols" \
    cargo +stable build --release --locked --target wasm32-unknown-unknown \
    --target-dir "$root/target/factory-apps" -p mintley-clock
cd -- "$root/src/firmware"
cargo "+$toolchain" build --release --locked "${features[@]}"

if [[ ${1:-} == --board ]]; then
    espflash save-image --chip esp32s3 --flash-size 16mb --flash-mode qio --flash-freq 80mhz \
        --partition-table "$here/partitions.trmnl-x.csv" "$build/mintley-esp32s3" "$out/mintley-app.bin"
    cp -- "$build/mintley-esp32s3" "$out/mintley.elf"
    exit 0
fi

mkdir -p -- "$root/target/esp32s3"
image=$(mktemp "$root/target/esp32s3/image.XXXXXXXX")
elf=$(mktemp "$root/target/esp32s3/elf.XXXXXXXX")
trap 'rm -f -- "$image" "$elf"' EXIT
espflash save-image --chip esp32s3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz \
    --bootloader "$build/bootloader.bin" --partition-table "$here/partitions.csv" --merge \
    "$build/mintley-esp32s3" "$image"
cp -- "$build/mintley-esp32s3" "$elf"
mv -f -- "$elf" "$root/target/esp32s3/mintley.elf"
mv -f -- "$image" "$root/target/esp32s3/mintley.bin"
