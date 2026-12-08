#!/usr/bin/env bash
# Builds, flashes and monitors the current probe unattended, and ends when its run is over.
#
# Usage: ./run-probe.sh <log-name> [PROBE_FTPS_PATH]
#
#   <log-name>        transcript file, written here (gitignored by /*.log), e.g. 724-test1.log
#   PROBE_FTPS_PATH   optional override of the .env value for this run (build.rs lets the
#                     environment win over .env)
#
# The port is $ESPFLASH_PORT, else the one /dev/cu.usbmodem* present (more or fewer is an
# error). The monitor resets the board, so the transcript starts at boot. The run is over when
# the probe prints its closing banner (a line of 40 or more '='), or a panic, abort or Guru
# Meditation shows, or setup stops the probe before it runs, or PROBE_TIMEOUT seconds pass
# (default 900). Exit status: 0 done, 3 timeout, 4 crashed, 5 monitor exited, 6 setup stopped.
#
# The serial, access code, Wi-Fi password and PROBE_FTPS_PATH (read from .env and the
# argument, never printed) are replaced in the transcript before the script returns, so it can
# be quoted.
set -euo pipefail

cd "$(dirname "$0")"

log=${1:?usage: ./run-probe.sh <log-name> [PROBE_FTPS_PATH]}
if [[ $# -ge 2 ]]; then
    export PROBE_FTPS_PATH=$2
fi
timeout=${PROBE_TIMEOUT:-900}
elf=target/riscv32imac-esp-espidf/release/esp32-hw-probe

if [[ -n ${ESPFLASH_PORT:-} ]]; then
    port=$ESPFLASH_PORT
else
    shopt -s nullglob
    ports=(/dev/cu.usbmodem*)
    shopt -u nullglob
    if [[ ${#ports[@]} -ne 1 ]]; then
        echo "run-probe: expected one /dev/cu.usbmodem* port, found ${#ports[@]}; set ESPFLASH_PORT" >&2
        exit 2
    fi
    port=${ports[0]}
fi

echo "run-probe: building"
cargo build --release
echo "run-probe: flashing $port"
espflash flash --non-interactive --port "$port" --flash-size 4mb \
    --partition-table partitions.csv "$elf"

echo "run-probe: monitoring into $log (timeout ${timeout}s)"
: >"$log"
espflash monitor --non-interactive --port "$port" --elf "$elf" >>"$log" 2>&1 &
monitor=$!
trap 'kill "$monitor" 2>/dev/null || true' EXIT

outcome="timeout"
for ((waited = 0; waited < timeout; waited += 2)); do
    if ! kill -0 "$monitor" 2>/dev/null; then
        outcome="monitor-exited"
        break
    fi
    if grep -qE '={40,}' "$log"; then
        outcome="done"
        break
    fi
    # Setup failures park before the worker runs, so no closing banner follows them.
    if grep -qE 'STOPPED: set |FAIL setup' "$log"; then
        outcome="stopped"
        break
    fi
    if grep -qE 'panicked at|abort\(\) was called|Guru Meditation' "$log"; then
        outcome="crashed"
        sleep 2
        break
    fi
    sleep 2
done
kill "$monitor" 2>/dev/null || true
wait "$monitor" 2>/dev/null || true

# Scrub credentials and the file path. Values go to perl through the environment, quoted
# with \Q..\E, so no value is interpreted as a pattern or printed.
value() { sed -nE "s/^[[:space:]]*$1=(.*)$/\1/p" .env 2>/dev/null | tail -n1 | sed -E "s/^[\"'](.*)[\"']$/\1/"; }
SCRUB_SERIAL=${PROBE_SERIAL:-$(value PROBE_SERIAL)} \
SCRUB_CODE=${PROBE_ACCESS_CODE:-$(value PROBE_ACCESS_CODE)} \
SCRUB_WIFI=${PROBE_WIFI_PASS:-$(value PROBE_WIFI_PASS)} \
SCRUB_PATH=${PROBE_FTPS_PATH:-$(value PROBE_FTPS_PATH)} \
    perl -pi -e '
        for my $k (qw(SCRUB_SERIAL SCRUB_CODE SCRUB_WIFI SCRUB_PATH)) {
            my $v = $ENV{$k};
            next unless defined $v && length $v >= 4;
            my $tag = "<" . lc(substr($k, 6)) . ">";
            s/\Q$v\E/$tag/g;
        }' "$log"

echo "run-probe: $outcome; transcript in $(pwd)/$log"
case $outcome in
    done) exit 0 ;;
    timeout) exit 3 ;;
    crashed) exit 4 ;;
    stopped) exit 6 ;;
    *) exit 5 ;;
esac
