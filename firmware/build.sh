#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/.." && pwd)
target="$root/target"
output=${MINTLEY_FIRMWARE_OUTPUT:-"$target"}
[[ "$output" == /* ]] || output="$PWD/$output"
tools="$target/esp-tools"
toolchain=${MINTLEY_ESP_TOOLCHAIN:-esp}
features=()
# esp-idf-sys resolves environment-supplied headers from its build directory.
# Write absolute paths into the ignored build cache, once per target.
configure_bindings() {
    local component=$1 header=$2 module=${3:-}
    cat <<EOF
[[extra_components]]
component_dirs = ["$here/dependencies/$component"]
bindings_header = "$here/dependencies/$component/include/$header"
EOF
    if [[ -n "$module" ]]; then printf 'bindings_module = "%s"\n' "$module"; fi
}

write_if_changed() {
    local file=$1
    local next
    next=$(mktemp "$file.XXXXXX")
    cat > "$next"
    if cmp -s "$next" "$file"; then
        rm -f -- "$next"
    else
        mv -f -- "$next" "$file"
    fi
}

case "${1:-}" in
    --board)
        cache="$target/trmnl-x"
        out="$output/trmnl-x"
        mkdir -p -- "$cache"
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$cache/build}"
        paths=$(bash "$here/tools/fetch-stock.sh" --paths)
        export MINTLEY_STOCK_DIR="${paths%%$'\n'*}" MINTLEY_FASTEPD_DIR="${paths##*$'\n'}"
        { grep -Ev '^CONFIG_(ESP_CONSOLE_UART_DEFAULT|ESP_MAIN_TASK_STACK_SIZE|SPIRAM_MALLOC_ALWAYSINTERNAL|PARTITION_TABLE_CUSTOM_FILENAME)=' \
            "$here/sdkconfig.defaults"
          cat "$here/sdkconfig.trmnl-x"
        } | write_if_changed "$cache/sdkconfig.defaults"
        export ESP_IDF_SDKCONFIG_DEFAULTS="$cache/sdkconfig.defaults"
        export ESP_IDF_GLOB_MINTLEY_PARTITIONS="partitions.trmnl-x.csv"
        features=(--features trmnl-x)
        ;;
    "")
        cache="$target/esp32s3"
        out="$output/esp32s3"
        export ESP_IDF_SDKCONFIG_DEFAULTS="$here/sdkconfig.defaults"
        ;;
    *) echo "Usage: bash firmware/build.sh [--board]" >&2; exit 2 ;;
esac
mkdir -p -- "$cache"
{
    configure_bindings wamr mintley_wasm.h wamr
    configure_bindings wolfssh mintley_ssh.h wolf
    configure_bindings breezybox mintley_shell.h
    if [[ ${1:-} == --board ]]; then configure_bindings fastepd mintley_fastepd.h fastepd; fi
} | write_if_changed "$cache/bindings.toml"
export ESP_IDF_SYS_EXTRA_COMPONENTS_FILE="$cache/bindings.toml"
build="${CARGO_TARGET_DIR:-$cache}/xtensa-esp32s3-espidf/release"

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
    if [[ -z "${LIBCLANG_PATH:-}" && -f "$tools/clang-libs/esp-clang/lib/libclang.so" ]]; then
        export LIBCLANG_PATH="$tools/clang-libs/esp-clang/lib"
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
cd -- "$root/src/firmware"
cargo "+$toolchain" build --release --locked "${features[@]}"

# Check the actual Xtensa graph, including target-specific dependencies that
# host tests cannot resolve without the ESP toolchain.
graph=$(cargo "+$toolchain" tree --locked --offline --target xtensa-esp32s3-espidf \
    --edges normal,build --prefix none "${features[@]}")
if [[ ${1:-} == --board ]]; then
    if ! grep -q '^mintley-shell ' <<< "$graph"; then
        echo "The standalone X image needs the shell." >&2
        exit 1
    fi
elif grep -Eq '^(mintley-shell|slint|slint-build|minifb) ' <<< "$graph"; then
    echo "The emulator guest must leave rendering to the desktop." >&2
    exit 1
fi

mkdir -p -- "$out"
if [[ ${1:-} == --board ]]; then
    espflash save-image --chip esp32s3 --flash-size 16mb --flash-mode qio --flash-freq 80mhz \
        --partition-table "$here/partitions.trmnl-x.csv" "$build/mintley-esp32s3" "$out/mintley-app.bin"
    cp -- "$build/mintley-esp32s3" "$out/mintley.elf"
    cp -- "$build/partition-table.bin" "$out/partition-table.bin"
    gzip -n -9 -c -- "$out/mintley-app.bin" > "$out/mintley-app.bin.gz"
    exit 0
fi

image=$(mktemp "$out/image.XXXXXXXX")
elf=$(mktemp "$out/elf.XXXXXXXX")
trap 'rm -f -- "$image" "$elf"' EXIT
espflash save-image --chip esp32s3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz \
    --bootloader "$build/bootloader.bin" --partition-table "$here/partitions.csv" --merge \
    "$build/mintley-esp32s3" "$image"
cp -- "$build/mintley-esp32s3" "$elf"
mv -f -- "$elf" "$out/mintley.elf"
mv -f -- "$image" "$out/mintley.bin"
gzip -n -9 -c -- "$out/mintley.bin" > "$out/mintley.bin.gz"
