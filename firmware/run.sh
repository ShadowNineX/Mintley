#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$here/.." && pwd)
if [[ ${1:-} == --trmnl-demo ]]; then
    shift
    exec python3 "$here/tools/trmnl-demo.py" "$@"
fi
output=${MINTLEY_FIRMWARE_OUTPUT:-"$root/target"}
[[ "$output" == /* ]] || output="$PWD/$output"
image="$output/esp32s3/mintley.bin"
app_elf="$output/esp32s3/mintley.elf"
state=${MINTLEY_ESP_STATE:-$root/.mintley/esp32s3.nvs.bin}
apps_state="$state.apps"
emulator=${MINTLEY_ESP_EMULATOR:-esp-emu}
local_emulator="$root/target/esp-tools/bin/esp-emu-1.4.0-x86_64-unknown-linux-gnu/esp-emu"
if [[ "$emulator" == esp-emu && -x "$local_emulator" ]]; then
    emulator=$local_emulator
fi
if [[ ! -f "$image" || ! -f "$app_elf" ]]; then
    echo "Build the emulator image and matching ELF first with bash firmware/build.sh" >&2
    exit 1
fi

wifi=false
ble=false
app_local_http=false
password=
host_port=
ssh_port=
ssh_key=
net=
backend=
emulator_args=()
offset=$(date +%z)
offset_minutes=$(( (10#${offset:1:2} * 60 + 10#${offset:3:2}) * (${offset:0:1}1) ))
if [[ ${MINTLEY_UTC_OFFSET_MINUTES:-} =~ ^[+-]?[0-9]{1,3}$ ]]; then
    offset_minutes=$MINTLEY_UTC_OFFSET_MINUTES
fi
battery=${MINTLEY_SIM_BATTERY:-100}
if [[ "$battery" != "-" && ( ! "$battery" =~ ^[0-9]{1,3}$ || 10#$battery -gt 100 ) ]]; then
    echo 'MINTLEY_SIM_BATTERY must be a percentage from 0 to 100' >&2
    exit 1
fi
battery_mv=${MINTLEY_SIM_BATTERY_MV:--}
if [[ "$battery_mv" != "-" && ( ! "$battery_mv" =~ ^[0-9]{4}$ || 10#$battery_mv -lt 2000 || 10#$battery_mv -gt 5000 ) ]]; then
    echo 'MINTLEY_SIM_BATTERY_MV must be a voltage from 2000 to 5000 millivolts' >&2
    exit 1
fi
while [[ $# -gt 0 ]]; do
    case "$1" in
        --wifi) wifi=true; shift ;;
        --ble) ble=true; shift ;;
        --app-local-http) wifi=true; app_local_http=true; shift ;;
        --secure-wifi) password=mintley-demo; shift ;;
        --swedish-wifi) password='mintley-åÄö'; shift ;;
        --net|--ble-hci|--wifi-port|--ssh-port|--ssh-key)
            if [[ $# -lt 2 || -z "$2" || "$2" == --* ]]; then
                echo "$1 requires a value" >&2
                exit 2
            fi
            case "$1" in
                --net) net=$2 ;;
                --ble-hci) ble=true; backend=$2 ;;
                --wifi-port) wifi=true; host_port=$2 ;;
                --ssh-port) wifi=true; ssh_port=$2 ;;
                --ssh-key) ssh_key=$2 ;;
            esac
            shift 2 ;;
        --) shift; emulator_args+=("$@"); break ;;
        *) emulator_args+=("$1"); shift ;;
    esac
done

radio_input=
ssid=Mintley-Sim
auth=open
if [[ -n "$password" ]]; then
    auth=wpa2-psk
fi
emulator_args+=(--elf "$app_elf" --wifi-ssid "$ssid" --wifi-password "$password" --wifi-auth "$auth")
net=${net:-user,net=10.0.2.0/24}
if [[ "$app_local_http" == true && "$net" != user && "$net" != user,net=10.0.2.0/24* ]]; then
    echo '--app-local-http requires user-mode networking with the default 10.0.2.0/24 subnet' >&2
    exit 2
fi
demo_port=${MINTLEY_TRMNL_DEMO_PORT:-}
if [[ "$demo_port" =~ ^[0-9]{1,5}$ ]] && (( 10#$demo_port >= 1 && 10#$demo_port <= 65535 )); then
    wifi=true
else
    demo_port=
fi
if [[ "$wifi" == true ]]; then
    radio_input="w$ssid"$'\t'"$password\n"
fi
if [[ "$app_local_http" == true ]]; then
    radio_input+="~app-local-http\n"
fi
if [[ -n "$demo_port" ]]; then
    radio_input+="^server http://10.0.2.1:$demo_port\n^source custom\n"
fi
if [[ -n "$host_port" ]]; then
    if [[ ! "$host_port" =~ ^[0-9]{1,5}$ ]] || (( 10#$host_port < 1 || 10#$host_port > 65535 )); then
        echo '--wifi-port requires a port in 1–65535' >&2
        exit 2
    fi
    if [[ "$net" != user && "$net" != user,* ]]; then
        echo '--wifi-port requires user-mode networking' >&2
        exit 2
    fi
    net+=",hostfwd=tcp:127.0.0.1:$((10#$host_port))-:8080"
    radio_input+="d\n"
fi
if [[ -n "$ssh_key" && -z "$ssh_port" ]]; then
    echo '--ssh-key requires --ssh-port' >&2
    exit 2
fi
if [[ -n "$ssh_port" ]]; then
    if [[ ! "$ssh_port" =~ ^[0-9]{1,5}$ ]] || (( 10#$ssh_port < 1 || 10#$ssh_port > 65535 )); then
        echo '--ssh-port requires a port in 1–65535' >&2
        exit 2
    fi
    if [[ "$net" != user && "$net" != user,* ]]; then
        echo '--ssh-port requires user-mode networking' >&2
        exit 2
    fi
    net+=",hostfwd=tcp:127.0.0.1:$((10#$ssh_port))-:22"
    if [[ -n "$ssh_key" ]]; then
        read -r type key _ < "$ssh_key"
        if [[ "$type" != ssh-ed25519 && "$type" != ecdsa-sha2-nistp256 ]] ||
            [[ ! "$key" =~ ^[A-Za-z0-9+/]+={0,2}$ || ${#key} -gt 164 ]]; then
            echo 'Expected an OpenSSH Ed25519 or ECDSA P-256 public key' >&2
            exit 2
        fi
        radio_input+="~ssh-enable $type $key\n"
    else
        radio_input+="~ssh-start\n"
    fi
fi
if [[ -n "$net" ]]; then
    emulator_args+=(--net "$net")
fi
if [[ "$ble" == true ]]; then
    radio_input+="r\n"
    if [[ -n "$backend" ]]; then
        emulator_args+=(--ble-hci "$backend")
    fi
fi
if [[ -n "$radio_input" ]]; then
    emulator_args+=(--inject-on 'MINTLEY READY' --inject "$radio_input")
fi

mkdir -p -- "$(dirname -- "$state")"
exec 9>"$state.lock"
if ! flock -n 9; then
    echo "Mintley virtual flash is already open at $state" >&2
    exit 1
fi

scratch="$root/target/esp32s3"
mkdir -p -- "$scratch"
flash=$(mktemp "$scratch/run.XXXXXXXX")
pending=
pending_apps=
trap 'rm -f -- "$flash" "$pending" "$pending_apps"' EXIT
pending=$(mktemp "$state.XXXXXXXX")
pending_apps=$(mktemp "$apps_state.XXXXXXXX")
cp -- "$image" "$flash"
# Flash sectors 9 through 14 are the NVS partition in partitions.csv.
if [[ -e "$state" ]]; then
    if [[ $(wc -c <"$state") -ne 24576 ]]; then
        echo "Invalid Mintley NVS image at $state" >&2
        exit 1
    fi
    dd if="$state" of="$flash" bs=4096 seek=9 count=6 conv=notrunc status=none
fi
# The apps FAT volume in partitions.csv starts at 0x320000 and spans 256 sectors.
if [[ -e "$apps_state" ]]; then
    if [[ $(wc -c <"$apps_state") -ne 1048576 ]]; then
        echo "Invalid Mintley apps image at $apps_state" >&2
        exit 1
    fi
    dd if="$apps_state" of="$flash" bs=4096 seek=800 count=256 conv=notrunc status=none
fi

ESP_EMU_DISABLE_AUTOUPDATES=1 "$emulator" --chip esp32s3 --psram-size 8M --firmware "$flash" \
    --console uart0 --save-state --exit-on 'MINTLEY EXIT' \
    --inject-on 'MINTLEY CLOCK' --inject "@$(date +%s%3N) $offset_minutes $battery $battery_mv\n" "${emulator_args[@]}"
dd if="$flash" of="$pending" bs=4096 skip=9 count=6 status=none
dd if="$flash" of="$pending_apps" bs=4096 skip=800 count=256 status=none
mv -f -- "$pending" "$state"
mv -f -- "$pending_apps" "$apps_state"
