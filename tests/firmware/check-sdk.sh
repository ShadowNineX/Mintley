#!/usr/bin/env bash
# Run the SDK fixtures against one emulator build. Each test owns its flash copy.
set -euo pipefail

root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
output=${MINTLEY_FIRMWARE_OUTPUT:-"$root/target"}
[[ "$output" == /* ]] || output="$PWD/$output"
export MINTLEY_FIRMWARE_OUTPUT="$output"
tests="$root/tests/firmware"
signer=${1:-"$root/target/debug/mintley-sign"}
examples=${2:-"$root/target/wasm32-unknown-unknown/release/examples"}
if (( $# > 2 )) || [[ ! -x "$signer" || ! -d "$examples" ]]; then
    echo "Usage: bash tests/firmware/check-sdk.sh [SIGNER [EXAMPLES_DIR]]" >&2
    echo "Build the Linux signer and Wasm examples first. See docs/sdk.md." >&2
    exit 2
fi

# These tests use Python assertions, temporary signing seeds and local peers.
unset PYTHONOPTIMIZE MINTLEY_SIGNING_SEED MINTLEY_TRMNL_DEMO_PORT
export PYTHONDONTWRITEBYTECODE=1
images=$(sha256sum -- "$output"/esp32s3/mintley.{bin,elf})
printf '%s\n' "$images"

python3 "$tests/smoke-apps.py" --sdk-example "$examples/notes.wasm"
python3 "$tests/runtime_lifecycle.py" --examples "$examples"
for suite in permissions permission_matrix sensor; do
    python3 "$tests/$suite.py" --examples "$examples" --signer "$signer"
done
python3 "$tests/sdk_equivalence.py" --examples "$examples"

sha256sum --check - <<<"$images"
echo "All six SDK emulator suites passed."
