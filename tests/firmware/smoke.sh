#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/../.." && pwd)
work=$(mktemp -d "$root/target/esp32s3/smoke.XXXXXXXX")
export MINTLEY_ESP_STATE="$work/state.bin"
trap 'rm -f -- "$work/state.bin" "$work/state.bin.apps" "$work/state.bin.lock" "$work/first.log" "$work/second.log"; rmdir -- "$work"' EXIT

env -u MINTLEY_SIM_BATTERY bash "$root/firmware/run.sh" --timeout 20s \
    --inject-on 'MINTLEY FRAME READY' --inject '>\n' \
    --inject-on 'MINTLEY FRAME RUNNING' --inject 'B\n' \
    --inject-on 'MINTLEY FRAME PAUSED' --inject 'b\n' \
    --inject-on 'MINTLEY POWER ASLEEP' --inject '[\n' \
    --inject-on 'MINTLEY POWER AWAKE' --inject 'q\n' | tee "$work/first.log"

bash "$root/firmware/run.sh" --timeout 20s \
    --inject-on 'MINTLEY FRAME PAUSED' --inject 'L\n' \
    --inject-on 'MINTLEY FRAME READY' --inject 'q\n' | tee "$work/second.log"

for marker in 'MINTLEY FRAME RUNNING' 'MINTLEY FRAME PAUSED' 'MINTLEY POWER ASLEEP' 'MINTLEY POWER AWAKE' 'MINTLEY EXIT'; do
    grep -Fq "$marker" "$work/first.log"
done
grep -Eq '^MINTLEY STATUS [0-9]+ 100 0' "$work/first.log"
for marker in 'MINTLEY FRAME PAUSED' 'MINTLEY FRAME READY' 'MINTLEY EXIT'; do
    grep -Fq "$marker" "$work/second.log"
done
echo 'ESP32-S3 boot, gestures, sleep/wake, and restart persistence passed.'
