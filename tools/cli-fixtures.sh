#!/bin/sh
# Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>
# Records the files sigrok-cli writes that tools/diffcli.sh's software
# cases read ("sr written by sigrok-cli", "vcd downsample", "binary
# input" and the rest), in tests/fixtures/cli, so that the cases run
# without the oracle.
#
#   . ~/work/sigrok/env.sh && sh tools/cli-fixtures.sh
#
# SIGROK_CLI names sigrok-cli (default: sigrok-cli on PATH). Run it only
# when a case needs another file: the .sr is a zip whose entries carry
# the time they were written, and the .vcd a $date, so each run writes
# other bytes for the same capture. Then re-record the goldens the new
# file changes (EMU_BLESS=1 sh tools/diffcli.sh --oracle --software).

set -eu
SIGROK_CLI=${SIGROK_CLI:-sigrok-cli}
OUT=$(cd "$(dirname "$0")/.." && pwd)/tests/fixtures/cli
mkdir -p "$OUT"
D4="demo:logic_channels=4:analog_channels=0"
D8="demo:logic_channels=8:analog_channels=0"

"$SIGROK_CLI" -d $D8 -g Logic -c pattern=incremental --samples 100 -o "$OUT/incremental-8ch-100.sr"
"$SIGROK_CLI" -d $D4 -g Logic -c pattern=walking-one --samples 40 -o "$OUT/walking-one-4ch-40.vcd" -O vcd
"$SIGROK_CLI" -d $D8 -g Logic -c pattern=incremental --samples 64 -o "$OUT/incremental-8ch-64.bin" -O binary
"$SIGROK_CLI" --version | head -1
ls -l "$OUT"
