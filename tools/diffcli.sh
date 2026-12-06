#!/bin/sh
# Copyright (C) 2026 Miguel Angel Ajo Pelayo <miguelangel@ajo.es>
# The check of oxrok's drivers and command line: oxrok against the
# goldens on emulated devices, and on demand against sigrok-cli and
# libsigrok, the oracle.
#
#   tools/diffcli.sh [-k substring] [--software] [--emu] [--emu-model NAME[,NAME]]...
#   tools/diffcli.sh --oracle [-k substring] [--software] [--hw] [--emu] [--emu-model NAME[,NAME]]... [--gcov]
#
# The first line of output names the mode. -k runs only the cases whose
# name contains the substring. OXROK names oxrok's binary (default
# target/debug/oxrok).
#
# By default (no --oracle) oxrok runs alone against the goldens: the
# software cases (case_ below: the demo driver, the input and output
# formats, the decoders) against tests/cli/SLUG.out, then every emulated
# model against tests/emu/MODEL; --software runs the software cases
# alone (any OS, no emulator: CI's cli job), --emu-model the named
# models alone (--emu says the same as no flag). This is the check of a
# change, and what CI runs. A software case runs oxrok and holds what
# it compares (the stream, header and filters its flags say) to its
# .out; one with no .out fails. The files a case reads that sigrok-cli
# wrote are in tests/fixtures/cli, recorded by
# tools/cli-fixtures.sh. A full case (oxrok has the case's
# driver) runs oxrok and holds its output and transactions to the case's
# .out and .tx goldens, --oracle-bug and --oracle-differs cases too,
# their .oracle left alone. A case only the oracle can run (oxrok lacks
# the driver, a --libsigrok case without --oxrok, a --hangs case) is
# skipped and counted, and a model none of whose cases is full gets no
# session at all. A case of a driver EMU_FULL lists that oxrok -L lacks
# fails, and so does a run where no case ran. Session-only helpers in a
# scenario (the *_hold claims) return at once while the cases are
# counted. Before each of oxrok's runs, the kernel drivers bound to the
# device's vendor-specific interfaces are unbound (emu_unbind), as
# libftdi's detach in sigrok-cli's run would have left them (with the
# oracle too, before oxrok in an --unplug case, whose replug binds them
# again). Events, --record and the violation checks are the same in both
# modes. --no-oracle is accepted and means the default; --hw and --gcov
# need --oracle.
#
# EMU_BLESS=1, without --oracle, re-records the goldens from oxrok: a
# case whose other checks pass (exit status as the case expects, no
# violations, output present or absent as it says, --oxrok-fails' reason,
# the events fired) gets its .out and .tx written, and its --record
# fixture; a failing case is reported and nothing of it is written. It
# never writes a .oracle file, nor the goldens of a case only the oracle
# runs. After each model it prints "bless MODEL: N new, N changed, N
# unchanged, N not written (case failed)"; after an unfiltered run it
# removes the goldens no case has. EMU_BLESS=missing compares each
# golden and fixture file there is, and only when they all match (and
# the other checks pass) writes the absent ones, each file on its own
# (EMU_WRITE_MISSING=1 is its old name). A commit that changes goldens
# says why they changed.
#
# --oracle (a new port, or checking an upstream sigrok change) runs
# sigrok-cli and libsigrok alongside oxrok, from the environment
# ~/work/sigrok/env.sh sets up (docs/DEVICES.md, "Oracle"): SIGROK_CLI
# names sigrok-cli (default: sigrok-cli on PATH). Alone, --oracle runs
# the software cases (case_ below), each command line through both tools,
# outputs diffed after the first header line and oxrok's held to the
# .out as well, so a golden that sigrok-cli no longer agrees with fails
# (EMU_BLESS=1 then writes a .out only where the two tools agree); with --emu it adds every
# emulated model, and --emu-model runs the named models alone. --hw adds
# the hardware cases, which need the LogicPort and the fx2lafw device
# attached, and the ESP32 generator for the LogicPort cases: HIL names
# the bench binary that drives it (default target/debug/oxrok-hil), which
# sets idle inputs and a 1 MHz clock on CLK1 for the trigger case. On an
# emulated model, a case is full when oxrok has the case's driver (both
# tools, outputs and transactions compared with each other and the
# goldens) and oracle-only when it does not (sigrok-cli alone, held to
# the goldens); a driver the scenario lists in EMU_FULL must be oxrok's.
# Either way no pedantic violation may be logged, every tool must print
# something (unless --no-output), and existing goldens are compared. A
# full case where libsigrok is wrong is oxrok's alone against the
# goldens, with sigrok-cli kept in SLUG.oracle: emu_case --oracle-bug
# when sigrok-cli fails (its stderr kept), --oracle-differs when it exits
# 0 with other output or transactions (its stdout kept); either fails
# once sigrok-cli is fixed. EMU_BLESS=1 with --oracle writes the goldens
# from sigrok-cli's side instead (and the .oracle files). --gcov zeroes
# the coverage counters of the model's libsigrok driver before its
# session and writes tests/emu/MODEL/gcov.txt after it.
#
# The emulated devices (docs/USB.md, "Emulation over USB/IP"): for each
# scenario file tools/emu/MODEL.sh the USB/IP server EMU (default
# target/debug/oxrok-emu) is started under sudo, attaches the model
# through vhci-hcd, and the file's emu_case lines run against it, the
# commands to the server going through VUSB_CTL (default
# target/debug/vusb-ctl when there is one, else vusb-ctl on PATH:
# cargo install vusb-cli --version 0.2.2 --locked). Sessions hold an
# exclusive lock on EMU_LOCK (default /tmp/oxrok-emu.lock), so
# concurrent runs on one machine take turns; EMULOG=DIR keeps the
# transaction logs as DIR/MODEL.log (default: a temporary directory).
# A case that fails after the kernel dropped the device for vusb's
# CMD_UNLINK race (a new "cannot find a urb of seqnum" line in its log)
# runs once more in a new session, said in a RETRY line (emu_case; at
# most EMU_RACE_RETRIES, default 3, per session), and a line after the
# totals counts them.
# Each session ends with a line `time MODEL: N s, F failed`; EMU_TIMES=FILE
# appends `MODEL N F` to FILE as well (CI: the weights of
# tools/ci/changes.py's shards, and which models' logs to keep).
# Firmware stand-ins (tools/emu-firmware.sh) go to EMU_FIRMWARE_DIR,
# exported to both tools as SIGROK_FIRMWARE_DIR. Linux only, needs
# passwordless sudo and `modprobe vhci-hcd`.
#
# emu_case --libsigrok makes a case library-verified rather than
# CLI-verified: tools/libsigrok-run.c, built here with cc against the
# oracle's libsigrok (the prefix sigrok-cli runs from, LIBSIGROK_PREFIX to
# override, and glib's headers; the libsigrok.so it loads must be the
# one sigrok-cli loads, so that --gcov counts its runs alike), takes
# sigrok-cli's place, for drivers sigrok-cli cannot drive (no limit it
# can set). It is an oracle case, held to goldens of its own, and runs
# only under --oracle. With --oxrok it is a full case with the runner in
# sigrok-cli's place: oxrok is held to the same goldens, without the
# oracle too, and --oracle-bug, --oracle-differs and --record work as for
# sigrok-cli.
#
# EMU_USB, EMU_USBFS and the node variables follow the device: each
# READY, REPLUGGED and RENUMERATED line of the server's standard output
# replaces them (emu_track), and
# after each tool's run a `sync` makes sure a renumeration it caused
# was reported. A scenario expands them when the case line is read, and
# the case's reset comes after that: a reset that re-attaches the device
# (it renumerated in the case before, or the options changed its
# descriptors) moves it once more, so conn=$EMU_USB holds only on a board
# whose descriptors stay, or after an emu_reset of its own on the line
# before, for a case with one tool.
#
# A scenario that sets EMU_CDC=1 is a model on the CDC-ACM shell, which
# the tools reach through /dev/ttyACMn, EMU_TTY: a session that gets no
# such node fails. ModemManager, when it runs, is told to leave the
# emulated device alone (emu_cdc_quiet). Before each tool's run the tty
# is put back at 9600/8n1 and the model replaced (emu_tty_restore): the
# kernel keeps termios and the line coding it last sent across closes, so
# otherwise what a tool sends would depend on the tool before it. Its
# .tx is normalised (emu_tx_tty): the consecutive bulk transfers of a
# direction are one line, as their cut is the kernel's and the pace's;
# and of a run of consecutive SET_LINE_CODING and SET_CONTROL_LINE_STATE
# what stays is the last line coding, first, when it changes the line,
# then the control line states that change the lines, in their order.
# So a transient frame on the way to the last (the crate serialport's
# cfmakeraw, under oxrok's Native), a repeat of the state the lines are
# in (each open() raises them, and oxrok's Native opens twice), and the
# order of a setting and an RTS change, which no UART can tell, do not
# show; a DTR pulse does. libsigrok swaps odd and even (serial.c:652-655
# passes libserialport's SP_PARITY_* to serial_libsp.c:253-258, which reads
# 1 as even and 2 as odd), so in sigrok-cli's .tx alone bParityType 01 and
# 02 are swapped back; oxrok sends what serialcomm says. A fixed libsigrok
# fails the comparison, which is how that would show. A case whose tty
# moves under the conn= the scenario read (a re-attach that got another
# minor) fails rather than running against nothing.
#
# A scenario that sets EMU_TMC=1 is a model on the USBTMC shell. The kernel's
# usbtmc asks for the capabilities each time it binds, which would land among a
# tool's transactions, or not on a machine without the module. So before each tool
# it is unbound from this device's interfaces, after udev has settled (emu_unbind).
# Nothing binds it again, as libsigrok and nusb re-attach only what they detached.
# A udev rule keeps udev from loading it for an emulated device (emu_tmc_quiet); the
# rule names nothing else, and left behind by a crash it does nothing to a real
# instrument. The module is never unloaded or blacklisted. A case with --bound usbtmc
# loads it, which stays loaded, and binds it to this device: each tool then meets a
# driver it must detach and give back, if the kernel has the module at all. libusb's
# listing reads string descriptors, which under OXROK_USB_BACKEND=libusb go from
# oxrok's transactions, as nothing else in such a model's cases reads them.
#
# A scenario that sets EMU_TCP=1 serves its model on a socket too (--tcp, its
# build_tcp, emu/src/shells/tcp.rs), and EMU_TCP=only there alone, with nothing
# attached. EMU_TCP_PORT is the port, for -d DRIVER:conn=tcp-raw/127.0.0.1/PORT;
# it holds for the whole session, so there is nothing to race for. Each run is
# held to its tcp_connect, tcp_out, tcp_in and tcp_close lines as to a USB one;
# --unplug tcp-in=N and tcp-model close the connection, and the outputs say PORT.
#
# A scenario that sets EMU_SYSFS=1 serves its model as a tree of files in
# EMU_SYSFS_DIR (--sysfs, its build_sysfs, emu/src/shells/sysfs.rs), with nothing
# attached; each run is held to its sysfs_* lines, and --unplug and --interrupt
# take sysfs-read=N. EMU_WRAP, in any scenario, is a command and its words that
# each tool runs under, inside timeout and any env: tools/emu-ns.sh with
# $EMU_SYSFS_DIR/class:/sys/class binds the tree over /sys/class in a user and
# mount namespace of the tool's own. A session whose EMU_WRAP cannot run true
# fails at its start, saying why.
#
# A scenario that sets EMU_STANDIN="NAME..." is a model a driver reaches through
# a program it runs, not a device: oxrok-emu run under NAME is the model's
# stand-in for that program (docs/USB.md, "A program as the model"). The links
# are made in EMU_STANDIN_DIR, which goes first on PATH for both tools, and each
# tool's run gets a fresh file in EMU_STANDIN_LOG that the stand-ins append their
# transaction lines to; those lines end the run's transactions, after the
# server's (usually none, with EMU_TCP=only). A stand-in holds a shared lock on
# the file while it runs: after each run the harness waits up to 2 s for it, and a
# stand-in still running then gets the line `standin: still running 2 s after the
# tool ended`. The stand-in's options go in EMU_STANDIN_OPTIONS (emu_standin), as
# the tool, not the server, starts it.
#
# A model a kernel driver carries to the tools (a GPIB adapter under the gpib
# subsystem) needs that driver kept and set up. EMU_KEEP_BOUND names the kernel
# drivers emu_unbind leaves bound to the device's vendor interfaces. A scenario
# may define emu_attached, run after each attach the server reports (READY,
# REPLUGGED, RENUMERATED), once EMU_BUSID and the rest name it; it runs what the
# device needs as root, in a log section of its own (emu_cmd "section ...") so
# that its traffic is in no case's transactions, and a failure is reported, not
# fatal: each case after it fails at once, naming the hook. emu_detaching, if
# the scenario defines it, runs at the session's end before the detach, to give
# back what emu_attached took. A scenario that sets EMU_SKIP="REASON" when it is
# sourced (a kernel module missing) is skipped by name: a SKIP line, and on
# GitHub a warning and a line in the step summary; a run without --oracle
# whose only models were skipped so does not fail for running no case. An --oracle
# run says SKIP for a model all of whose cases are --no-oracle-only.
#
# A scenario that sets EMU_PARPORT=1 is a model of a USB to parallel port
# cable that the kernel's uss720 drives, with ppdev making it /dev/parportN,
# so a tool reaches it through libieee1284 or its own ppdev ioctls (emu_parport):
# at each attach ppdev is loaded, uss720 bound to the device in place of
# whatever took its printer interface (usblp), the node opened to all, and
# EMU_PARPORT_NAME set to the port's name (parportN, for conn=); the outputs
# say parportN. The scenario keeps uss720 bound with EMU_KEEP_BOUND, as
# neither tool detaches it.
# A detached cable keeps its port number taken (seen on kernel 7.2.14), so
# each session's port is the next one, and from parport8 on libieee1284
# finds no ppdev (it opens /dev/parport0 to 7 only): such a session fails
# at its start, saying so, under --oracle. Unloading parport then does not help (the old
# ports stay in sysfs and the new parport0 collides); a reboot does.
# A scenario that sets EMU_BLE=1 serves its model as a Bluetooth LE peripheral
# behind a virtual HCI controller (--ble, its build_ble, emu/src/shells/ble.rs),
# with nothing attached over USB/IP: the server creates the controller on
# /dev/vhci (hci_vhci) and brings it up, and the tools reach the peripheral
# through the kernel by its address, which the model fixes, so the outputs need
# no rewriting. bluetoothd must not run: a session refuses to start while it
# does. --unplug ble-notify=N and ble-model drop the link. A scenario sets
# EMU_SKIP when the kernel has no hci_vhci.
#
# A scenario that sets EMU_TX_FOLD=1 folds each run of two or more
# consecutive transactions of the same shape (the same line once the
# one @LEN:SHA256 payload digest in it is set aside: direction,
# endpoint, request, lengths) into one line whose digest is
# @LEN:fold=COUNT:SHA256, COUNT the lines folded and SHA256 the digest
# of their text, each line with its newline. It applies after the
# violation count, before the --hangs cut and the comparisons.
#
# A scenario that sets EMU_ORACLE_USB_FLOOR_MS=N runs sigrok-cli and the
# libsigrok runner with no libusb bulk timeout under N ms
# (tools/oracle-usb-floor.c), for a C driver whose timeouts are shorter than
# what the host can hold a transfer up for. oxrok runs as it is.
#
# A scenario that sets EMU_ORACLE_PPCLAIM_SETTLE_MS=N runs sigrok-cli and the
# libsigrok runner with a sleep of N ms after each ppdev PPCLAIM
# (tools/oracle-ppclaim-settle.c), for uss720's claim, whose unwaited read
# can undo libieee1284's next PPDATADIR. oxrok runs as it is. A preload that
# does not compile fails such a session under --oracle.

set -u
# Another oracle's environment and build tree, for a model whose driver is
# not in the main oracle yet.
[ -z "${EMU_ORACLE_ENV:-}" ] || . "$EMU_ORACLE_ENV"
[ -z "${EMU_LIBSIGROK:-}" ] || export LIBSIGROK="$EMU_LIBSIGROK"
SIGROK_CLI=${SIGROK_CLI:-sigrok-cli}
OXROK=${OXROK:-$(dirname "$0")/../target/debug/oxrok}
HIL=${HIL:-$(dirname "$0")/../target/debug/oxrok-hil}
# On disk by default: /tmp can be RAM, and a busy session logs megabytes a
# second. target/ is there on any machine that built oxrok; an explicit
# TMPDIR wins.
TMP_BASE=$(cd "$(dirname "$0")/.." && pwd)/target
if [ -z "${TMPDIR:-}" ] && [ -d "$TMP_BASE" ] && mkdir -p "$TMP_BASE/tmp"; then
    TMP=$(mktemp -d "$TMP_BASE/tmp/diffcli.XXXXXX")
else
    TMP=$(mktemp -d)
fi
EMU_CTL_DIR=""
trap 'rm -rf "$TMP" "$EMU_CTL_DIR"' EXIT
# An interrupt stops the run: the emulator (when one runs) is detached
# and the lock released by the exit, rather than every remaining case
# failing against a server the signal took down.
EMUPID=""
TOOLPID=""
on_signal() {
    trap - INT TERM HUP
    echo "interrupted by SIG$1" >&2
    # timeout runs the tool in a process group of its own, which a
    # Ctrl-C does not reach; it passes a TERM on.
    if [ -n "$TOOLPID" ]; then kill -TERM "$TOOLPID" 2>/dev/null; wait "$TOOLPID" 2>/dev/null; fi
    if [ -n "$EMUPID" ]; then emu_stop >/dev/null 2>&1; fi
    exit 130
}
trap 'on_signal INT' INT
trap 'on_signal TERM' TERM
trap 'on_signal HUP' HUP
filter=""
hw=0
emu=0
emu_models=""
gcov=0
oracle=0
said_no_oracle=0
software_only=0
while [ $# -gt 0 ]; do
    case "$1" in
        -k) filter=$2; shift ;;
        --hw) hw=1 ;;
        --software) software_only=1 ;;
        --emu) emu=1 ;;
        --emu-model) emu=1; emu_models="$emu_models $(echo "$2" | tr ',' ' ')"; shift ;;
        --gcov) emu=1; gcov=1 ;;
        --oracle) oracle=1 ;;
        # The default since the oracle became optional; kept for scripts.
        --no-oracle) emu=1; said_no_oracle=1 ;;
        *) echo "unknown argument $1" >&2; exit 2 ;;
    esac
    shift
done
# EMU_BLESS: 0, 1 or missing (EMU_WRITE_MISSING=1 is the old name of missing).
EMU_BLESS=${EMU_BLESS:-0}
[ "$EMU_BLESS" != 0 ] || [ "${EMU_WRITE_MISSING:-0}" != 1 ] || EMU_BLESS=missing
case "$EMU_BLESS" in
    0 | 1 | missing) ;;
    *) echo "EMU_BLESS is 0, 1 or missing, not '$EMU_BLESS'" >&2; exit 2 ;;
esac
if [ $oracle = 1 ]; then
    [ $said_no_oracle = 0 ] || { echo "--oracle and --no-oracle contradict each other" >&2; exit 2; }
    [ "$EMU_BLESS" != missing ] || { echo "EMU_BLESS=missing writes oxrok's goldens and runs without --oracle" >&2; exit 2; }
    no_oracle=0
    # --emu-model runs that model's cases alone.
    software=1
    [ -n "$emu_models" ] && software=0
    echo "mode: with the oracle (sigrok-cli and libsigrok run alongside oxrok)"
else
    [ $hw = 0 ] || { echo "--hw runs sigrok-cli: it needs --oracle" >&2; exit 2; }
    [ $gcov = 0 ] || { echo "--gcov measures libsigrok: it needs --oracle" >&2; exit 2; }
    no_oracle=1
    emu=1
    # --emu-model runs that model's cases alone.
    software=1
    [ -n "$emu_models" ] && software=0
    case "$EMU_BLESS" in
        1) bless_mode=", re-recording the goldens from oxrok (EMU_BLESS=1)" ;;
        missing) bless_mode=", writing the missing goldens from oxrok (EMU_BLESS=missing)" ;;
        *) bless_mode="" ;;
    esac
    echo "mode: oxrok against the goldens (--oracle adds sigrok-cli and libsigrok)$bless_mode"
fi
if [ $software_only = 1 ]; then
    [ -z "$emu_models" ] && [ $gcov = 0 ] && [ $hw = 0 ] \
        || { echo "--software runs the software cases alone: not with --emu-model, --hw or --gcov" >&2; exit 2; }
    software=1
    emu=0
fi
pass=0
fail=0
skipped=0
emu_race_total=0
bless_lines=""
skipped_models=0
# A failure that is no case's own (the emulator's, a run with no case).
emu_fail() { fail=$((fail + 1)); echo "FAIL $*"; }

# Drops the lines that name the tool: the version line and the META
# lines sigrok-cli prints for file inputs.
# Frame markers go too: libsigrok's fx2lafw wraps even a single capture
# in a frame and re-arms before stopping, oxrok sends frames only for
# limit_frames other than 1.
strip_header() {
    grep -v -E '^(META |FRAME-)' | sed -E '1{/^(libsigrok|sigrok-cli|oxrok) /d;}' \
        | sed -E 's/^\$(date|version) .*/$\1 X $end/; s/^\$scope module (libsigrok|oxrok) /$scope module X /'
}

# Turns tool T's output into $TMP/T.cmp, as the case's flags say:
# the stream (which), the header (strip), the --filter script, --names,
# and with --digest a last line holding the SHA-256 of the output as it
# was before the filter, so a filter that thins a long output loses
# nothing.
to_cmp() {
    if [ "$which" = stderr ]; then
        # The core's refusals (oxrok::core::config_set) under libsigrok's
        # name; drivers' filters read the one form. In a case checked
        # against libsigrok, oxrok's hint after a run that missed firmware
        # ("oxrok: missing firmware ...", its last line) has no
        # counterpart and goes before a filter reads the last line.
        drop=""
        [ "${libsig:-0}" = 1 ] && drop='/^oxrok: missing firmware /d;'
        sed -E "$drop s/^oxrok: err: oxrok::core::hwdriver: /sr: hwdriver: /" \
            "$TMP/$1.err" >"$TMP/$1.cmp"
    elif [ $strip = 1 ]; then
        strip_header <"$TMP/$1.out" >"$TMP/$1.cmp"
    else
        cp "$TMP/$1.out" "$TMP/$1.cmp"
    fi
    sum=""
    [ "${digest:-0}" = 1 ] && sum=$(sha256sum <"$TMP/$1.cmp")
    if [ -n "$filter_expr" ]; then
        sed -E "$filter_expr" "$TMP/$1.cmp" >"$TMP/$1.f"; mv "$TMP/$1.f" "$TMP/$1.cmp"
    fi
    [ -z "$sum" ] || echo "$sum" >>"$TMP/$1.cmp"
    if [ $names = 1 ]; then
        if [ "$1" = a ]; then
            sed -E 's/^([^:]*):.*/\1/' "$TMP/a.cmp" | grep -v -E '^  (gnuplot|scale)$' >"$TMP/a.n"
        else
            sed -E 's/^([^:]*):.*/\1/' "$TMP/b.cmp" >"$TMP/b.n"
        fi
        mv "$TMP/$1.n" "$TMP/$1.cmp"
    fi
}

# The software cases' goldens: SLUG.out, what oxrok's run of the case
# compares (to_cmp b), recorded from oxrok (EMU_BLESS) and held to
# sigrok-cli's by an --oracle run, which fails a golden sigrok-cli
# disagrees with.
CLI_GOLDEN=${CLI_GOLDEN:-$(cd "$(dirname "$0")/.." && pwd)/tests/cli}
CLI_FIXTURES=$(cd "$(dirname "$0")/.." && pwd)/tests/fixtures/cli
# 1 while the cases have goldens: the --hw cases, on whatever device is
# attached, have none and compare the two tools only.
cli_golden=1
cli_slugs=""
cli_bless_new=0
cli_bless_changed=0
cli_bless_failed=0
# 1 while the cases need what this oxrok lacks (the Python decoders): they
# are counted in cli_skipped, their goldens kept.
cli_skip=0
cli_skipped=0

# case NAME [--keep-header] [--stderr] [--names] [--filter SED] -- ARGS...
#   --names compares only the words before a colon, for listings whose
#   descriptions are worded differently; --filter applies a sed script
#   to both outputs first.
case_() {
    name=$1; shift
    strip=1; which=stdout; names=0; filter_expr=""
    while [ "$1" != "--" ]; do
        case "$1" in
            --keep-header) strip=0 ;;
            --stderr) which=stderr ;;
            --names) names=1 ;;
            --filter) filter_expr=$2; shift ;;
        esac
        shift
    done
    shift
    [ $software = 1 ] || return
    slug=$(echo "$name" | LC_ALL=C tr 'A-Z' 'a-z' | LC_ALL=C sed -E 's/[^a-z0-9]+/-/g; s/^-//; s/-$//')
    if [ $cli_golden = 1 ]; then
        case " $cli_slugs " in
            *" $slug "*) fail=$((fail + 1)); echo "FAIL $name: another software case has the file name $slug"; return ;;
        esac
        cli_slugs="$cli_slugs $slug"
    fi
    case "$name" in *"$filter"*) ;; *) return ;; esac
    if [ $cli_skip = 1 ]; then cli_skipped=$((cli_skipped + 1)); return; fi
    "$OXROK" "$@" >"$TMP/b.out" 2>"$TMP/b.err"
    to_cmp b
    why=""
    if [ $no_oracle = 0 ]; then
        "$SIGROK_CLI" "$@" >"$TMP/a.out" 2>"$TMP/a.err"
        to_cmp a
        cmp -s "$TMP/a.cmp" "$TMP/b.cmp" || why="sigrok-cli and oxrok differ"
    fi
    if [ $cli_golden = 1 ]; then
        golden=$CLI_GOLDEN/$slug.out
        if [ "$EMU_BLESS" != 0 ] && [ -n "$why" ]; then
            cli_bless_failed=$((cli_bless_failed + 1))
        elif [ "$EMU_BLESS" = 1 ] || { [ "$EMU_BLESS" = missing ] && [ ! -f "$golden" ]; }; then
            if [ ! -f "$golden" ]; then
                if mkdir -p "$CLI_GOLDEN" && cp "$TMP/b.cmp" "$golden"; then
                    cli_bless_new=$((cli_bless_new + 1))
                else
                    why="could not write $golden"
                fi
            elif ! cmp -s "$TMP/b.cmp" "$golden"; then
                if cp "$TMP/b.cmp" "$golden"; then
                    cli_bless_changed=$((cli_bless_changed + 1))
                else
                    why="could not write $golden"
                fi
            fi
        elif [ ! -f "$golden" ]; then
            why="${why:+$why; }no golden $slug.out (EMU_BLESS=missing records it)"
        elif ! cmp -s "$golden" "$TMP/b.cmp"; then
            why="${why:+$why; }oxrok output differs from $slug.out"
        fi
    fi
    if [ -z "$why" ]; then
        pass=$((pass + 1))
        echo "PASS $name"
    else
        fail=$((fail + 1))
        echo "FAIL $name: $why: $*"
        if [ $no_oracle = 0 ] && ! cmp -s "$TMP/a.cmp" "$TMP/b.cmp"; then
            diff "$TMP/a.cmp" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
        elif [ $cli_golden = 1 ] && [ -f "$golden" ]; then
            diff "$golden" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
        fi
    fi
}

# Files written by both tools, compared with a reader.
D4="demo:logic_channels=4:analog_channels=0"
D8="demo:logic_channels=8:analog_channels=0"
DA="demo:logic_channels=4:analog_channels=2"

case_ "demo bits walking-one" -- -d $D4 -g Logic -c pattern=walking-one --samples 20 -O bits
case_ "demo bits incremental 8ch" -- -d $D8 -g Logic -c pattern=incremental --samples 300 -O bits
case_ "demo hex graycode" -- -d $D8 -g Logic -c pattern=graycode --samples 100 -O hex
case_ "demo ascii" -- -d $D4 -g Logic -c pattern=walking-zero --samples 50 -O ascii
case_ "demo analog sine" -- -d demo:logic_channels=0:analog_channels=1 -g A0 -c pattern=sine --samples 20 -O analog
case_ "demo analog square amplitude" -- -d demo:logic_channels=0:analog_channels=1 -g A0 -c pattern=square:amplitude=5 --samples 10 -O analog
case_ "analog show" --names --keep-header -- -O analog --show
case_ "demo null" -- -d $D4 --samples 10 -O null
case_ "demo null with analog" -- -d demo:logic_channels=2:analog_channels=1 --samples 4 -O null
case_ "null show" --keep-header -- -O null --show
case_ "demo csv" -- -d $D4 -g Logic -c pattern=walking-one --samples 10 -O csv:header=false:time=true
case_ "demo csv dedup" -- -d $D4 -g Logic -c pattern=walking-one --samples 10 -O csv:header=false:dedup=true:label=channel
case_ "demo vcd" -- -d $D4 -g Logic -c pattern=walking-one --samples 10 -O vcd
# Binary output has no header line, and strip_header's grep stops at
# binary data (GNU grep keeps nothing, BSD grep prints a line of its own).
case_ "demo binary" --keep-header -- -d $D8 -g Logic -c pattern=incremental --samples 16 -O binary
case_ "demo time limit" -- -d $D4 -g Logic -c pattern=walking-one --time 1ms -O bits
case_ "demo analog with logic falls back" -- -d $DA -c samplerate=100k -g Logic -c pattern=walking-one --samples 5 -O bits
case_ "demo show" --keep-header -- -d $DA --show
case_ "demo get samplerate" --keep-header -- -d demo --get samplerate
case_ "demo group any case" -- -d demo -g logic -c pattern=sine --get pattern
case_ "demo set bad option" --stderr -- -d demo -c nosuch=1 --samples 1
case_ "demo scan option without a value" --stderr -- -d demo:logic_channels --scan
case_ "demo option without a value" --stderr -- -d demo -c samplerate= --set
case_ "demo option with an empty value" --stderr -- -d demo -c pattern= --set
# The core's refusals, hwdriver.c:746-765; the last line without oxrok's reason.
R0='s/(invalid argument).*$/\1./'
case_ "demo samples 0" --stderr -- -d demo --samples 0
# sigrok-cli reads 2^64-1 as 0 on x86-64 only: sr_parse_sizestring adds
# a double to it (strutil.c, `*size += frac_part`), and the conversion of
# 2^64 back to uint64_t, undefined, gives 0 there and saturates on
# aarch64, where sigrok-cli then captures with no limit. The golden is
# x86-64's.
case_ "demo samples 2^64-1, read as 0" --stderr -- -d demo --samples 18446744073709551615
case_ "demo limit_samples 0" --stderr --filter "$R0" -- -d demo -c limit_samples=0 --samples 5
case_ "demo samplerate 0" --stderr --filter "$R0" -- -d demo -c samplerate=0 --set
case_ "demo limit_time 0" --stderr --filter "$R0" -- -d demo -c limit_time=0 --set
case_ "demo captureratio 101" --stderr --filter "$R0" -- -d demo -c captureratio=101 --set
# Disabled channels: sigrok's demo masks by the count of enabled ones,
# oxrok's by position (docs/CLI.md), so the selection stays contiguous.
case_ "demo channels selection" -- -d $D8 -g Logic -c pattern=incremental -C D0,D1,D2 --samples 24 -O bits
case_ "demo rename channel" -- -d $D4 -g Logic -c pattern=walking-one -C D0=clk,D1 --samples 8 -O bits
# Triggers: sigrok's demo ignores them, oxrok's honours them, so no case.
case_ "input module show vcd" --keep-header --names -- -I vcd --show
case_ "input module show binary" --keep-header --names -- -I binary --show
# csv: the gnuplot script options are not available in oxrok.
case_ "output module show csv" --keep-header --names -- -O csv --show
case_ "output module show vcd" --keep-header --names -- -O vcd --show
case_ "output module show bits" --keep-header --names -- -O bits --show

# Files round trips: each tool writes, the other reads. What sigrok-cli
# wrote is in tests/fixtures/cli (tools/cli-fixtures.sh records it), so
# that the cases run without the oracle; oxrok writes its own each run.
if [ $software = 1 ]; then
    "$OXROK" -d $D8 -g Logic -c pattern=incremental --samples 100 -o "$TMP/ox.sr" 2>/dev/null
fi
case_ "sr written by sigrok-cli" -- -i "$CLI_FIXTURES/incremental-8ch-100.sr" -O bits
case_ "sr written by oxrok" -- -i "$TMP/ox.sr" -O bits
case_ "sr to csv" -- -i "$CLI_FIXTURES/incremental-8ch-100.sr" -O csv:header=false
case_ "vcd written by sigrok-cli" -- -i "$CLI_FIXTURES/walking-one-4ch-40.vcd" -O bits
# A VCD written by oxrok names its scope "oxrok", which libsigrok's
# reader prefixes to the channel names (docs/CLI.md); only the reverse
# direction diffs clean.
case_ "vcd downsample" -- -i "$CLI_FIXTURES/walking-one-4ch-40.vcd" -I vcd:downsample=4 -O bits
case_ "binary input" -- -i "$CLI_FIXTURES/incremental-8ch-64.bin" -I binary:numchannels=8 -O hex
case_ "file show" --keep-header -- -i "$CLI_FIXTURES/incremental-8ch-100.sr" --show

# Protocol decoders on a synthetic UART capture.
UART="$(dirname "$0")/../tests/fixtures/uart-hi.vcd"
case_ "uart all annotations verbose" --keep-header -- -l 4 -i "$UART" -P uart:baudrate=115200
case_ "uart rx-data" --keep-header -- -i "$UART" -P uart -A uart=rx-data
case_ "uart ascii start and data" --keep-header -- -i "$UART" -P uart:format=ascii -A uart=rx-data:rx-start
case_ "uart samplenum" --keep-header -- -i "$UART" -P uart -A uart=rx-data --protocol-decoder-samplenum
case_ "uart binary" --keep-header -- -i "$UART" -P uart -B uart=rx
I2C="$(dirname "$0")/../tests/fixtures/i2c-write-read.vcd"
SPI="$(dirname "$0")/../tests/fixtures/spi-mode0.vcd"
case_ "i2c all annotations verbose" --keep-header -- -l 4 -i "$I2C" -P i2c
case_ "i2c unshifted addresses" --keep-header -- -i "$I2C" -P i2c:address_format=unshifted -A i2c=address-write:address-read
case_ "i2c meta" --keep-header -- -i "$I2C" -P i2c -M i2c
case_ "i2c binary" --keep-header -- -i "$I2C" -P i2c -B i2c=data-write
case_ "spi all annotations verbose" --keep-header -- -l 4 -i "$SPI" -P spi
case_ "spi lsb first nibbles" --keep-header -- -i "$SPI" -P spi:bitorder=lsb-first:wordsize=4 -A spi=mosi-data
case_ "spi transfers" --keep-header -- -i "$SPI" -P spi -A spi=mosi-transfer:miso-transfer
case_ "spi binary" --keep-header -- -i "$SPI" -P spi -B spi=miso
UARTSR="$(dirname "$0")/../tests/fixtures/uart-esp32.sr"
SPISR="$(dirname "$0")/../tests/fixtures/spi-esp32.sr"
I2CSR="$(dirname "$0")/../tests/fixtures/i2c-esp32.sr"
case_ "uart real capture" --keep-header -- -l 4 -i "$UARTSR" -P uart:baudrate=921600:rx=D21
case_ "i2c real capture" --keep-header -- -l 4 -i "$I2CSR" -P i2c:scl=D11:sda=D12
case_ "spi real capture" --keep-header -- -l 4 -i "$SPISR" -P spi:clk=D28:miso=D26:mosi=D5:cs=D25
# The documentation text is oxrok's own, and this libsigrokdecode build
# predates decoder tags.
case_ "decoder show uart" --keep-header --names --filter '/^Documentation:/,$d; /^Decoder tags:/,/^Annotation classes:/{/^- /d;/^None\.$/d;}' -- -P uart --show

# Python decoders, when oxrok was built with the python feature (and
# finds the decoders); otherwise skipped and counted.
[ $software = 0 ] || "$OXROK" -L 2>/dev/null | grep -q '^  timing ' || cli_skip=1
{
    case_ "python timing" --keep-header -- -l 4 -i "$UART" -P timing
    case_ "python timing options" --keep-header -- -i "$UART" -P timing:edge=rising:avg_period=3
    case_ "python chain uart midi" --keep-header -- -l 4 -i "$UART" -P uart,midi
    case_ "python chain i2c eeprom24xx" --keep-header -- -i "$I2C" -P i2c,eeprom24xx
    case_ "python chain i2c rtc8564" --keep-header -- -i "$I2C" -P i2c,rtc8564
    case_ "python chain spi sdcard" --keep-header -- -l 4 -i "$SPI" -P spi,sdcard_spi
    case_ "python parallel" --keep-header -- -l 4 -i "$SPI" -P parallel:clk=top.clk:d0=top.mosi
    case_ "python decoder show eeprom24xx" --keep-header --names --filter '/^Documentation:/,$d; /^Decoder tags:/,/^Annotation classes:/{/^- /d;/^None\.$/d;}' -- -P eeprom24xx --show
    # The oracle's libsigrokdecode 0.5.3 under Python 3.14 fails to load
    # counter when it loads every decoder ("module 'common' has no
    # attribute 'Decoder'"; -P counter alone loads), so its listing lacks
    # the one line oxrok's has.
    case_ "decoder listing" --keep-header --filter '1,/^Supported protocol decoders:/d' --names -- -L
}
cli_skip=0
if [ $software = 1 ]; then
    [ $cli_skipped = 0 ] \
        || echo "SKIP $cli_skipped software cases: this oxrok lists no Python decoders (cargo build --features python, and libsigrokdecode's decoders)"
    # Goldens no case has, after an unfiltered run.
    if [ -z "$filter" ] && [ -d "$CLI_GOLDEN" ]; then
        for g in "$CLI_GOLDEN"/*.out; do
            [ -f "$g" ] || continue
            slug=$(basename "$g" .out)
            case " $cli_slugs " in *" $slug "*) continue ;; esac
            if [ "$EMU_BLESS" = 1 ]; then
                rm -f "$g"; echo "removed golden $slug of the software cases: no case has it"
            else
                echo "note: golden $slug of the software cases belongs to no case (EMU_BLESS=1 removes it)"
            fi
        done
    fi
    [ "$EMU_BLESS" = 0 ] \
        || echo "bless software cases: $cli_bless_new new, $cli_bless_changed changed, $cli_bless_failed not written (case failed)"
fi

if [ $hw = 1 ]; then
    cli_golden=0
    LP="intronix-logicport"
    gen() { [ -x "$HIL" ] && "$HIL" "$@" > /dev/null; }
    gen --clk 0 --set 0
    # The options beyond libsigrok's are filtered out, and the threshold
    # list: the C driver accumulates the 0.05 V step, so its values round
    # differently at one decimal and never equal the current value.
    case_ "logicport show" --keep-header --filter '/^    clock_qualifier:/d; /^    sample_point:/d; /^    invert:/d; /^    frequency_channel:/d; /^    frequency:/d; /^    voltage_threshold:/d' -- -d $LP --show
    case_ "logicport bits 1M" -- -d $LP -c samplerate=1M:voltage_threshold=1.5-1.5 -C D0,D1,CLK1 --samples 64 -O bits
    gen --clk 1000000
    case_ "logicport csv 10M trigger" -- -d $LP -c samplerate=10M:captureratio=25 -C D0,CLK1 --samples 200 -t CLK1=r -O csv:trigger=true:header=false
    gen --clk 0
    case_ "logicport rle" -- -d $LP -c samplerate=1M:rle=on -C CLK1 --samples 500 -O bits
    case_ "logicport 500M" -- -d $LP -c samplerate=500M -C CLK1 --samples 100 -O hex
    # Serial multimeters: the ESP32 plays the meter on its own serial
    # port (EMIT keeps emitting across the reset that opening the port
    # causes), at its fixed 921600 baud.
    DMMPORT=${DMMPORT:-/dev/cu.usbserial-0001}
    gen --cmd "EMIT 200 60 3131323334353b3030303a300d0a"
    case_ "serial dmm ut61e" -- -d uni-t-ut61e-ser:conn=$DMMPORT:serialcomm=921600/8n1 --samples 3
    gen --cmd "EMIT 200 60 1720354d5b617f8297a0b0c0d4e0"
    case_ "serial dmm fs9721" -- -d uni-t-ut60a-ser:conn=$DMMPORT:serialcomm=921600/8n1 --samples 2
    gen --cmd "EMIT 0 0"
    # HID cables: the Pico emulator (hil/pico-hidcable) switches cable
    # type on its serial port and reboots,
    # so each mode change waits for the new device. Skipped when the
    # emulator's port is absent.
    CABLE=${CABLE:-$(dirname "$0")/../hil/pico-hidcable/cable.sh}
    if [ -x "$CABLE" ] && ls /dev/cu.usbmodemHIDCABLE* >/dev/null 2>&1; then
        cable() { "$CABLE" "$@" > /dev/null 2>&1; }
        mode() { cable "MODE $1"; sleep 6; }
        mode bu86x
        cable "PACKET 000001a0dbf8e47c01007cbebf0004008686868600000000" "PERIOD 0" "SAVE"
        case_ "hid dmm bm86x" -- -d brymen-bm86x --samples 2
        mode ch9325
        cable "PACKET 3131323334353b3030303a300d0a" "PERIOD 200" "SAVE"
        case_ "hid dmm ut61e on ch9325" -- -d uni-t-ut61e-ser:conn=hid/ch9325 --samples 2
        mode victor
        cable "PACKET 2b31323334203130000080000d0a" "PERIOD 300" "SAVE"
        case_ "hid dmm victor" -- -d victor-dmm --samples 2
        mode bu86x
    fi
    # A Pico running the sigrok-pico firmware, found by asking every CDC
    # port that is not the HID cable emulator. Inputs float, so the
    # trigger is a level that fires at once.
    PICO=${PICO_PORT:-}
    if [ -z "$PICO" ]; then
        for p in /dev/cu.usbmodem* /dev/ttyACM*; do
            case "$p" in *HIDCABLE*|*\**) continue ;; esac
            if "$OXROK" -d raspberrypi-pico:conn=$p --show >/dev/null 2>&1; then PICO=$p; break; fi
        done
    fi
    if [ -n "$PICO" ]; then
        RP="raspberrypi-pico:conn=$PICO"
        case_ "pico show" --keep-header -- -d $RP --show
        case_ "pico bits d4" -- -d $RP -c samplerate=1M -C D2,D3,D4 --samples 12 -O bits
        case_ "pico hex 5 channels" -- -d $RP -c samplerate=1M -C D2,D3,D4,D5,D6 --samples 20 -O hex
        # The analog inputs float, so their values differ between runs:
        # only the shape of the mixed output is compared.
        case_ "pico mixed csv" --filter 's/[0-9]*\.[0-9][0-9]*/V/g' -- -d $RP -c samplerate=100k -C A0,A1,D2,D3 --samples 3 -O csv:header=false
        case_ "pico trigger csv" -- -d $RP -c samplerate=1M -C D2,D3 -t D2=0 --samples 40 -O csv:trigger=true:header=false
    fi
    # A Rigol scope, or the Pico emulating a DS1102E on USBTMC.
    if "$OXROK" -d rigol-ds --scan 2>/dev/null | grep -q rigol-ds; then
        case_ "rigol show" --keep-header -- -d rigol-ds --show
        case_ "rigol show CH1" --keep-header -- -d rigol-ds -g CH1 --show
        case_ "rigol frame" -- -d rigol-ds -C CH1 --frames 1 -O analog
        case_ "rigol two frames two channels" -- -d rigol-ds -C CH1,CH2 --frames 2 -O analog
        # sigrok-cli applies every -c to its one -g, so device and group
        # settings are separate cases.
        case_ "rigol device settings" -- -d rigol-ds -c timebase=500us:triggersource=CH2:triggerslope=f --frames 1 -C CH1 -O analog
        case_ "rigol group settings" -- -d rigol-ds -g CH1 -c vdiv=500mV:coupling=AC:probe_factor=1 --frames 1 -C CH1 -O analog
    fi
    case_ "fx2lafw show" --keep-header -- -d fx2lafw --show
    case_ "fx2lafw bits 1M" -- -d fx2lafw -c samplerate=1M --samples 64 -O bits
    case_ "fx2lafw hex 24M" -- -d fx2lafw -c samplerate=24M --samples 1024 -O hex
fi

if [ $emu = 1 ]; then
    TOOLS=$(dirname "$0")
    EMU=${EMU:-$TOOLS/../target/debug/oxrok-emu}
    EMU_LOCK=${EMU_LOCK:-/tmp/oxrok-emu.lock}
    EMU_LOCK_WAIT=${EMU_LOCK_WAIT:-1800}
    EMU_GOLDEN=${EMU_GOLDEN:-$(cd "$TOOLS/.." && pwd)/tests/emu}
    EMU_FIXTURES=${EMU_FIXTURES:-$(cd "$TOOLS/.." && pwd)/tests/fixtures}
    if [ -z "${VUSB_CTL:-}" ]; then
        VUSB_CTL=vusb-ctl
        [ ! -x "$TOOLS/../target/debug/vusb-ctl" ] || VUSB_CTL=$TOOLS/../target/debug/vusb-ctl
    fi
    command -v "$VUSB_CTL" >/dev/null \
        || echo "note: no $VUSB_CTL: cargo install vusb-cli --version 0.2.2 --locked" >&2
    # The client and the server speak one protocol: the same vusb for both.
    vusb_want=$(sed -n '/^name = "vusb"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$TOOLS/../Cargo.lock" 2>/dev/null)
    vusb_have=$("$VUSB_CTL" --version 2>/dev/null | sed 's/.* //')
    if [ -n "$vusb_want" ] && [ -n "$vusb_have" ] && [ "$vusb_want" != "$vusb_have" ]; then
        echo "$VUSB_CTL is $vusb_have, Cargo.lock has vusb $vusb_want: cargo install vusb-cli --version $vusb_want --locked" >&2
        exit 2
    fi
    # The control socket. Not under TMP: TMPDIR may be long, and a
    # socket's path has a low limit.
    EMU_CTL_DIR=$(mktemp -d /tmp/oxrok-emu.XXXXXX) || exit 2
    EMU_CONTROL=$EMU_CTL_DIR/s
    # EMU_SYSFS=1: where the server builds the tree (root's, so removed as root).
    EMU_SYSFS_DIR=$EMU_CTL_DIR/sysfs
    EMU_CASE_TIMEOUT=${EMU_CASE_TIMEOUT:-60}
    EMULOG=${EMULOG:-$TMP}
    mkdir -p "$EMULOG"
    # EMU_STANDIN: the links that make oxrok-emu a model's stand-in program,
    # in a directory the tools find first on PATH (see the head of this file).
    EMU_STANDIN_DIR=$TMP/standin
    case "$EMU" in
        */*) EMU_ABS=$(cd "$(dirname "$EMU")" && pwd)/$(basename "$EMU") ;;
        *) EMU_ABS=$(command -v "$EMU") || EMU_ABS=$EMU ;;
    esac
    export EMU_STANDIN_DIR
    EMU_DRY=0
    # The drivers oxrok has: a case of one of them runs under both tools.
    # An oxrok that cannot list them would turn every case into an
    # oracle case, so that fails the run.
    if ! "$OXROK" -L >"$TMP/drivers" 2>"$TMP/drivers.err"; then
        emu_fail "$OXROK -L: $(head -1 "$TMP/drivers.err")"
    fi
    OXROK_DRIVERS=" $(sed -n '/^Supported hardware drivers:/,/^$/s/^  \([^ ]*\) .*/\1/p' "$TMP/drivers" | tr '\n' ' ') "
    [ "$OXROK_DRIVERS" != "  " ] || emu_fail "$OXROK -L lists no hardware driver; every case would be oracle-only"
    EMU_FIRMWARE_DIR=${EMU_FIRMWARE_DIR:-$HOME/work/sigrok/firmware-standin}
    # oxrok searches its own variable first; the stand-ins must be what
    # both tools upload.
    unset OXROK_FIRMWARE_DIR
    export SIGROK_FIRMWARE_DIR="$EMU_FIRMWARE_DIR"
    # A --hangs case stops sigrok-cli with timeout's SIGTERM, of which
    # it would die without writing its gcov counts. This preload makes
    # the signal an exit(), whose handlers write them. An exit() from a
    # signal handler can deadlock (the signal may land inside a lock an
    # exit handler takes; it does now and then in hantek-6xxx), so an
    # alarm ends such a run 2 s later, without counts but still as a
    # timed out run (status 124). Without a C compiler the case still
    # runs; it only counts nothing.
    EMU_TERM_EXIT=""
    printf '%s\n' '#include <signal.h>' '#include <stdlib.h>' '#include <unistd.h>' \
        'static void on_term(int s) { (void)s; alarm(2); exit(1); }' \
        '__attribute__((constructor)) static void init(void) { signal(SIGTERM, on_term); }' \
        >"$TMP/term-exit.c"
    if cc -shared -fPIC -o "$TMP/term-exit.so" "$TMP/term-exit.c" 2>"$TMP/term-exit.err"; then
        EMU_TERM_EXIT=$TMP/term-exit.so
    else
        echo "note: no SIGTERM preload for --hangs cases (cc failed), so they write no gcov counts"
    fi
    # EMU_ORACLE_USB_FLOOR_MS, in a scenario: the oracle's libusb bulk timeouts
    # under it become it (tools/oracle-usb-floor.c), for a C driver whose few ms
    # the host can outlast. Without a C compiler such a model can fail at random.
    EMU_USB_FLOOR=""
    if cc -shared -fPIC -o "$TMP/usb-floor.so" "$TOOLS/oracle-usb-floor.c" -ldl 2>"$TMP/usb-floor.err"; then
        EMU_USB_FLOOR=$TMP/usb-floor.so
    else
        echo "note: no USB timeout floor for the oracle (cc failed): $(head -1 "$TMP/usb-floor.err")"
    fi
    # EMU_ORACLE_PPCLAIM_SETTLE_MS, in a scenario: the oracle sleeps after each
    # PPCLAIM (tools/oracle-ppclaim-settle.c).
    EMU_PPCLAIM_SETTLE=""
    if cc -shared -fPIC -o "$TMP/ppclaim-settle.so" "$TOOLS/oracle-ppclaim-settle.c" -ldl 2>"$TMP/ppclaim-settle.err"; then
        EMU_PPCLAIM_SETTLE=$TMP/ppclaim-settle.so
    else
        # A scenario that needs it fails its session (emu_start), as its
        # oracle's transactions would vary from run to run.
        EMU_PPCLAIM_SETTLE_ERR=$(head -1 "$TMP/ppclaim-settle.err")
    fi
    # tools/oracle-header.c, for a C driver that sends no header: a scenario calls
    # emu_header_oracle in its emu_cases, and its cases from then on run sigrok-cli
    # with the preload. EMU_STOCK_CLI keeps the real one, for cases on stock C and
    # for --libsigrok ones (which find libsigrok by sigrok-cli's path: give them
    # --oracle-env "LD_PRELOAD=$EMU_HEADER"). EMU_HEADER is empty without a compiler.
    EMU_HEADER=""
    if cc -shared -fPIC -o "$TMP/oracle-header.so" "$TOOLS/oracle-header.c" -ldl 2>"$TMP/oracle-header.err"; then
        EMU_HEADER=$TMP/oracle-header.so
    fi
    emu_header_oracle() {
        EMU_STOCK_CLI=$SIGROK_CLI
        [ "$no_oracle" = 1 ] && return
        [ -n "$EMU_HEADER" ] || { emu_fail "$EMU_MODEL: no header preload (cc failed: $(head -1 "$TMP/oracle-header.err"))"; return; }
        printf '%s\n' '#!/bin/sh' \
            "LD_PRELOAD=$EMU_HEADER\${LD_PRELOAD:+:\$LD_PRELOAD} exec $(command -v "$SIGROK_CLI") \"\$@\"" \
            >"$TMP/header-sigrok-cli"
        chmod +x "$TMP/header-sigrok-cli"
        SIGROK_CLI=$TMP/header-sigrok-cli
    }

    # The state letter of a process (/proc/PID/stat), empty when gone.
    emu_pstate() {
        st=""
        [ -r "/proc/$1/stat" ] && read -r _ _ st _ <"/proc/$1/stat" 2>/dev/null
        echo "$st"
    }
    # The sudo process in front of the emulator and the emulator itself.
    emu_pids() {
        [ -n "${EMUPID:-}" ] || return 0
        echo "$EMUPID"; pgrep -P "$EMUPID" 2>/dev/null || true
    }
    # Whether the emulator still runs; a zombie does not count.
    emu_alive() {
        [ -n "${EMUPID:-}" ] || return 1
        st=$(emu_pstate "$EMUPID")
        [ -n "$st" ] && [ "$st" != Z ]
    }
    # Whether it, or sudo, is stopped (SIGSTOP, a debugger): it cannot
    # answer until someone continues it.
    emu_stopped() {
        for p in $(emu_pids); do
            case $(emu_pstate "$p") in T | t) return 0 ;; esac
        done
        return 1
    }
    # Sends signal $1 to sudo and the emulator, a stopped one continued.
    emu_signal() {
        pids=$(emu_pids | tr '\n' ' ')
        [ -n "$pids" ] || return 0
        sudo -n kill -"$1" $pids 2>/dev/null
        [ "$1" = KILL ] || sudo -n kill -CONT $pids 2>/dev/null
        return 0
    }
    # emu_gone TICKS: waits up to TICKS times 50 ms for the emulator to end.
    emu_gone() {
        i=0
        while emu_alive && [ $i -lt "$1" ]; do sleep 0.05; i=$((i + 1)); done
        ! emu_alive
    }
    # emu_wait SKIP GREP-ARGS...: waits until a line after the first
    # SKIP lines of the server's output matches; fails when the server
    # exits, is stopped, or after 15 s. A server that is stopped or did
    # not answer counts as dead from then on (EMU_DEAD), so the cases
    # after it fail at once instead of waiting 15 s each.
    emu_wait() {
        skip=$1; shift
        i=0
        while :; do
            if tail -n +$((skip + 1)) "$TMP/emu.out" 2>/dev/null | grep -q "$@"; then return 0; fi
            if ! emu_alive; then
                # It may have answered just before exiting.
                tail -n +$((skip + 1)) "$TMP/emu.out" 2>/dev/null | grep -q "$@" && return 0
                echo "emulator exited:" >&2; sed 's/^/  /' "$TMP/emu.err" >&2
                return 1
            fi
            if emu_stopped; then
                EMU_DEAD=1
                echo "emulator: stopped (process state T); not waiting for it" >&2
                return 1
            fi
            i=$((i + 1))
            if [ $i -gt 300 ]; then
                EMU_DEAD=1
                echo "emulator: no answer after 15 s" >&2; sed 's/^/  /' "$TMP/emu.err" >&2
                return 1
            fi
            sleep 0.05
        done
    }
    # A text as a JSON string's content: options hold no control characters.
    emu_json_text() {
        printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
    }
    # The arguments of vusb's options command for the model's options
    # KEY=VALUE...: pairs, in their order, a key twice as well, whose values
    # stay text (vusb-ctl's own words read 1e3, a hex string too, as a number).
    emu_option_args() {
        ea_json=""
        for ea_word in "$@"; do
            case "$ea_word" in
                *=*) ;;
                *) echo "emulator: option '$ea_word' is not KEY=VALUE" >&2; return 1 ;;
            esac
            ea_json="$ea_json${ea_json:+,}[\"$(emu_json_text "${ea_word%%=*}")\",\"$(emu_json_text "${ea_word#*=}")\"]"
        done
        printf '{"pairs":[%s]}' "$ea_json"
    }
    # Sends a command through vusb-ctl, which returns once the server has
    # answered, and takes over what it reported before that. A command
    # is what a scenario names: section NAME, arm unplug WHEN, arm
    # interrupt WHEN, options [KEY=VALUE...], reset, replug, sync, detach.
    emu_cmd() {
        # Counting the cases of a model without a session (no --oracle).
        [ "$EMU_DRY" = 0 ] || return 0
        emu_alive || { echo "emulator: not running for '$1'" >&2; return 1; }
        [ "$EMU_DEAD" = 0 ] || { echo "emulator: not answering, so no '$1'" >&2; return 1; }
        if emu_stopped; then
            EMU_DEAD=1
            echo "emulator: stopped (process state T); not waiting for it" >&2
            return 1
        fi
        ec_what=$1
        case "$1" in
            "section "*) set -- section "name=${1#section }" ;;
            "arm unplug "*) set -- arm event=unplug "when=${1#arm unplug }" ;;
            # The harness delivers the interrupt (emu_interrupt).
            "arm interrupt "*) set -- arm event=mark name=interrupt "when=${1#arm interrupt }" ;;
            options) set -- options ;;
            "options "*)
                # Split as the server would, with no file name expansion.
                ec_args=$(set -f; emu_option_args ${1#options }) || return 1
                set -- options --args "$ec_args" ;;
            detach) set -- quit ;;
        esac
        timeout 15 "$VUSB_CTL" -s "$EMU_CONTROL" "$@" >/dev/null 2>"$TMP/ctl.err" 8<&-
        ec_st=$?
        case $ec_st in
            0)
                case "$ec_what" in
                    options) EMU_OPTS_NOW="" ;;
                    "options "*) EMU_OPTS_NOW=$ec_what ;;
                esac
                emu_track; return 0 ;;
            124)
                EMU_DEAD=1
                echo "emulator: no answer after 15 s to '$ec_what'" >&2; sed 's/^/  /' "$TMP/emu.err" >&2 ;;
            *)
                sed 's/^/  /' "$TMP/ctl.err" >&2
                if ! emu_alive; then
                    echo "emulator exited:" >&2; sed 's/^/  /' "$TMP/emu.err" >&2
                fi ;;
        esac
        return 1
    }
    # Takes over the nodes and address of each attach the server
    # reported since the last call (READY, REPLUGGED, and RENUMERATED
    # after a renumeration or a reset that re-attached the device), in
    # order, so that EMU_USB and the rest name the device as it is now
    # and the outputs name every attach of the session generically. The
    # server prints such a line before the reply to any command it takes
    # in after the attach.
    emu_track() {
        total=$(wc -l <"$TMP/emu.out")
        [ "$total" -gt "$EMU_SEEN" ] || return 0
        tail -n +$((EMU_SEEN + 1)) "$TMP/emu.out" | head -n $((total - EMU_SEEN)) \
            | grep -E '^(READY|REPLUGGED|RENUMERATED) ' >"$TMP/emu.attach"
        EMU_SEEN=$total
        # A new attach is looked for afresh, though its address may repeat.
        if [ -s "$TMP/emu.attach" ]; then EMU_TTY_LOST=""; fi
        while IFS= read -r l; do emu_fields "$l"; done <"$TMP/emu.attach"
        # Before the next scenario line reads EMU_TTY.
        if [ "$EMU_CDC" = 1 ] && [ -s "$TMP/emu.attach" ] && [ ! -c "$EMU_TTY" ]; then
            emu_tty_find || true
        fi
        if [ "$EMU_PARPORT" = 1 ] && [ -s "$TMP/emu.attach" ]; then emu_parport || return 1; fi
        # The scenario's hook, once per batch of attaches (see the head of
        # this file). Its own commands come back here with nothing new.
        if [ -s "$TMP/emu.attach" ] && [ "$EMU_DRY" = 0 ]; then
            EMU_ATTACH_FAILED=0
            if ! emu_attached; then
                echo "$EMU_MODEL: the scenario's emu_attached failed" >&2
                EMU_ATTACH_FAILED=1
            fi
        fi
    }
    emu_start() {
        rm -rf "$EMU_STANDIN_DIR"
        if [ -n "$EMU_STANDIN" ]; then
            mkdir -p "$EMU_STANDIN_DIR" || return 1
            for n in $EMU_STANDIN; do ln -s "$EMU_ABS" "$EMU_STANDIN_DIR/$n" || return 1; done
        fi
        [ "$EMU_CDC" != 1 ] || emu_cdc_quiet
        [ "$EMU_TMC" != 1 ] || emu_tmc_quiet
        : >"$TMP/emu.out"; : >"$TMP/emu.err"
        EMU_DEAD=0
        # What emu_restart puts back, and the race line a case's failure
        # is held to (emu_case).
        EMU_OPTS_NOW=""
        EMU_CLOSING_NOW=""
        EMU_RACE_SEEN=$(emu_race_line)
        # Before any return: emu_stop's detach runs emu_track, which reads it,
        # and an unset one under set -u ends the whole run (exit 2).
        EMU_SEEN=0
        EMU_TCP_PORT=""
        emu_how="--attach --open-devices"
        [ "$EMU_TCP" != only ] || emu_how=""
        [ -z "$EMU_TCP" ] || emu_how="$emu_how --tcp 127.0.0.1:${EMU_TCP_KEEP:-0}"
        [ "$EMU_SYSFS" != 1 ] || emu_how="--sysfs $EMU_SYSFS_DIR"
        if [ "$EMU_BLE" = 1 ]; then
            # bluetoothd would claim the controller and connect a GATT client of
            # its own to the peripheral, in the cases' transactions.
            if pgrep -x bluetoothd >/dev/null 2>&1; then
                echo "$EMU_MODEL: bluetoothd is running; it would take the virtual controller (stop it for the session)" >&2
                return 1
            fi
            emu_how="--ble"
        fi
        # shellcheck disable=SC2086
        sudo -n "$EMU" serve "$EMU_MODEL" $EMU_OPTIONS --listen 127.0.0.1:0 $emu_how \
            --log "$EMULOG/$EMU_MODEL.log" --control "$EMU_CONTROL" --while-alive $$ \
            </dev/null >"$TMP/emu.out" 2>"$TMP/emu.err" 8<&- &
        EMUPID=$!
        emu_wait 0 '^READY ' || return 1
        if [ -n "$EMU_WRAP" ]; then
            # shellcheck disable=SC2086
            if ! $EMU_WRAP true </dev/null >"$TMP/wrap.err" 2>&1; then
                echo "$EMU_MODEL: EMU_WRAP ($EMU_WRAP) cannot run true:" >&2
                sed 's/^/  /' "$TMP/wrap.err" >&2
                return 1
            fi
        fi
        : >"$TMP/emu.sed"
        EMU_SEEN=0
        emu_track
        if [ -n "$EMU_TCP" ]; then
            EMU_TCP_PORT=$(sed -n 's/^TCP port=//p' "$TMP/emu.out")
            export EMU_TCP_PORT
            printf 's#(tcp-[a-z]+/127[.]0[.]0[.]1/)%s([^0-9]|$)#\\1PORT\\2#g\n' "$EMU_TCP_PORT" >>"$TMP/emu.sed"
        fi
        if [ -n "$EMU_ORACLE_PPCLAIM_SETTLE_MS" ] && [ -z "$EMU_PPCLAIM_SETTLE" ] && [ $no_oracle = 0 ]; then
            echo "$EMU_MODEL: no PPCLAIM settle for the oracle, tools/oracle-ppclaim-settle.c did not compile: ${EMU_PPCLAIM_SETTLE_ERR:-}" >&2
            return 1
        fi
        if [ "$EMU_PARPORT" = 1 ] && [ -z "$EMU_PARPORT_NAME" ]; then
            return 1
        fi
        if [ "$EMU_CDC" = 1 ]; then
            case "$EMU_TTY" in
                /dev/ttyACM*) ;;
                *)
                    echo "$EMU_MODEL: the device got no /dev/ttyACMn (nodes: $EMU_NODES); is the kernel's cdc_acm there? (modprobe cdc_acm)" >&2
                    return 1 ;;
            esac
        fi
    }
    # emu_fields LINE: the EMU_* values from a READY, REPLUGGED or
    # RENUMERATED line, and the rules that make its node names and address generic
    # in the outputs, added to those of the attaches before.
    emu_fields() {
        EMU_PORT=""; EMU_BUSID=""; EMU_USB=""; EMU_USBFS=""; EMU_NODES=""
        for kv in $1; do
            case "$kv" in
                port=*) EMU_PORT=${kv#port=} ;;
                busid=*) EMU_BUSID=${kv#busid=} ;;
                usb=*) EMU_USB=${kv#usb=} ;;
                usbfs=*) EMU_USBFS=${kv#usbfs=} ;;
                nodes=*) EMU_NODES=${kv#nodes=} ;;
            esac
        done
        first_node() { echo "$EMU_NODES" | tr ',' '\n' | grep -m1 "^$1" || true; }
        EMU_HIDRAW=$(first_node /dev/hidraw)
        EMU_TTY=$(first_node /dev/tty)
        EMU_USBTMC=$(first_node /dev/usbtmc)
        export EMU_PORT EMU_BUSID EMU_USB EMU_USBFS EMU_NODES EMU_HIDRAW EMU_TTY EMU_USBTMC
        # The node numbers and the device address change from one attach
        # to the next; the outputs name them generically.
        for n in $(echo "$EMU_NODES" | tr ',' ' ') $EMU_USBFS; do
            gen=$(echo "$n" | sed -E 's#^/dev/bus/usb/[0-9]+/[0-9]+$#/dev/bus/usb/BBB/DDD#; s#[0-9]+$#N#')
            printf 's#%s([^0-9]|$)#%s\\1#g\n' "$(echo "$n" | sed 's/[.]/\\./g')" "$gen" >>"$TMP/emu.sed"
        done
        if [ -n "$EMU_USB" ]; then
            printf 's#conn=%s([^0-9]|$)#conn=BUS.ADDR\\1#g\n' "$(echo "$EMU_USB" | sed 's/[.]/\\./g')" >>"$TMP/emu.sed"
        fi
    }
    # EMU_PARPORT=1, at each attach: the port uss720 and ppdev make of the
    # device, open to all, named in EMU_PARPORT_NAME (see the head of this file).
    emu_parport() {
        EMU_PARPORT_NAME=""
        export EMU_PARPORT_NAME
        [ -n "$EMU_BUSID" ] || return 0
        sudo -n modprobe ppdev 2>/dev/null
        sudo -n modprobe uss720 2>/dev/null
        pp_dev=/sys/bus/usb/devices/$EMU_BUSID
        for intf in "$pp_dev":*; do
            [ -e "$intf" ] || continue
            if [ -e "$intf/driver" ]; then
                drv=$(basename "$(readlink "$intf/driver")")
                [ "$drv" != uss720 ] || continue
                printf '%s' "$(basename "$intf")" | sudo -n tee "/sys/bus/usb/drivers/$drv/unbind" >/dev/null
            fi
            printf '%s' "$(basename "$intf")" | sudo -n tee /sys/bus/usb/drivers/uss720/bind >/dev/null 2>&1
        done
        pp_i=0
        while [ $pp_i -lt 100 ]; do
            for n in "$pp_dev"/ppdev/parport*; do
                [ -e "$n" ] || continue
                EMU_PARPORT_NAME=$(basename "$n")
            done
            [ -z "$EMU_PARPORT_NAME" ] || [ ! -e "/dev/$EMU_PARPORT_NAME" ] || break
            EMU_PARPORT_NAME=""
            sleep 0.05
            pp_i=$((pp_i + 1))
        done
        if [ -z "$EMU_PARPORT_NAME" ]; then
            echo "$EMU_MODEL: the device got no /dev/parportN; are the kernel's uss720 and ppdev there?" >&2
            sudo -n dmesg | grep -E 'uss720|parport' | tail -3 >&2
            return 1
        fi
        case "$no_oracle:$EMU_PARPORT_NAME" in
            1:* | *:parport[0-7]) ;;
            *)
                echo "$EMU_MODEL: the cable is $EMU_PARPORT_NAME: libieee1284 looks for ppdev at /dev/parport0 to 7 only, so sigrok-cli would find nothing. The kernel keeps a detached cable's number; reboot the machine." >&2
                return 1 ;;
        esac
        sudo -n chmod 0666 "/dev/$EMU_PARPORT_NAME" || return 1
        printf 's#%s([^0-9]|$)#parportN\\1#g\n' "$EMU_PARPORT_NAME" >>"$TMP/emu.sed"
    }
    # Detaches and ends the emulator, whatever state it is in: a
    # server that does not end after the detach is terminated, then
    # killed (a stopped one too, which a TERM alone would leave
    # waiting), so the session never waits on it for ever. The detach
    # traffic gets a section of its own.
    emu_stop() {
        emu_detaching || echo "$EMU_MODEL: the scenario's emu_detaching failed" >&2
        if [ "${EMU_DEAD:-0}" = 0 ]; then
            emu_cmd "section detach" >/dev/null 2>&1 && emu_cmd detach >/dev/null 2>&1
        fi
        if [ "$EMU_DEAD" = 1 ] && emu_alive; then
            echo "emulator: not answering; terminating it" >&2
        fi
        if [ "$EMU_DEAD" = 1 ] || ! emu_gone 200; then
            [ "$EMU_DEAD" = 1 ] || echo "emulator: still running 10 s after detach; terminating it" >&2
            emu_signal TERM
            if ! emu_gone 60; then
                echo "emulator: still running 3 s after SIGTERM; killing it" >&2
                emu_signal KILL
                emu_gone 60
            fi
        fi
        if emu_alive; then
            echo "emulator: pid $EMUPID survived SIGKILL; leaving it" >&2
            emu_status=1
        else
            wait "$EMUPID" 2>/dev/null
            emu_status=$?
        fi
        [ "$EMU_DEAD" = 0 ] || [ $emu_status != 0 ] || emu_status=1
        EMUPID=""
        [ "$EMU_CDC" != 1 ] || emu_cdc_unquiet
        [ "$EMU_TMC" != 1 ] || emu_tmc_unquiet
        sudo -n "$EMU" cleanup --locked >&2
        # The server removes its tree; one it could not end leaves it to us.
        [ "$EMU_SYSFS" != 1 ] || sudo -n rm -rf "$EMU_SYSFS_DIR"
        return $emu_status
    }
    # The kernel's last line about vusb's CMD_UNLINK race (emu_case), empty
    # when there is none or its log cannot be read.
    emu_race_line() {
        sudo -n dmesg 2>/dev/null | grep 'vhci_hcd: cannot find a urb of seqnum' | tail -n 1
    }
    # The session again, for emu_case after the kernel dropped the device:
    # the server ended as at the session's end (a lost device makes it exit
    # 1), the violations no case reported checked, its log kept as
    # MODEL.lost-N.log, a new server started on the same TCP port, and the
    # model's options and the tty's closing_wait the scenario set put back. Its scenario state
    # is otherwise its variables', and each case resets the model.
    emu_restart() {
        emu_stop
        er_st=$?
        case $er_st in
            0 | 1 | 2) ;;
            *) emu_fail "$EMU_MODEL session: the emulator exited with $er_st (before it started again)" ;;
        esac
        emu_outside_violations
        emu_case_v=0
        sudo -n mv "$EMULOG/$EMU_MODEL.log" "$EMULOG/$EMU_MODEL.lost-$emu_race_retries.log"
        er_opts=$EMU_OPTS_NOW
        er_closing=$EMU_CLOSING_NOW
        # The scenario keeps conn= of its TCP port in variables: the same port.
        EMU_TCP_KEEP=$EMU_TCP_PORT
        emu_start
        er_st=$?
        EMU_TCP_KEEP=""
        [ $er_st = 0 ] || return 1
        # Options apply from the next reset, which attaches the device as
        # the scenario had it.
        if [ -n "$er_opts" ] && { ! emu_cmd "$er_opts" >/dev/null || ! emu_cmd reset >/dev/null; }; then
            echo "$EMU_MODEL: the new session refused '$er_opts' or its reset" >&2
            return 1
        fi
        emu_conns
        if [ -n "$er_closing" ] && [ "$er_closing" != 3000 ]; then
            emu_tty_closing_wait "$er_closing"
        fi
        return 0
    }
    # The transaction lines of a section of the log, comments dropped.
    # The name goes through the environment: awk -v would turn its
    # backslashes into escapes.
    # Without --oracle: oxrok runs where sigrok-cli would have run before it,
    # and some of libsigrok's libraries detach a kernel driver from the
    # interface and leave it detached (libftdi: ftdi_sio). Each kernel
    # driver still bound to a vendor-specific interface (class ff) of
    # the device, whichever driver and interface, is unbound through
    # sysfs, as root, so that oxrok meets the device as in an --oracle run.
    # A class interface (HID, CDC, USBTMC) keeps its driver: both tools
    # reach it through the driver's node (hidraw, tty, usbtmc), which
    # the unbind would remove. A claim a process holds (usbfs, the
    # *_hold helpers of the scenarios) is left alone. (A future model
    # that both tools use through the tty of a vendor serial chip,
    # ftdi_sio or cp210x, would need its driver kept: none does yet.)
    # Each unbind is a section of the
    # session log of its own, so that whatever traffic it causes is in
    # no case's transactions.
    # EMU_TMC=1, before attaching: udev loads no usbtmc for an emulated interface of
    # its class, by taking away the modalias 80-drivers.rules loads by. A module that
    # is loaded still binds at the attach, which emu_unbind undoes.
    EMU_TMC_RULE=/run/udev/rules.d/70-oxrok-emu-usbtmc.rules
    emu_tmc_quiet() {
        sudo -n mkdir -p /run/udev/rules.d
        printf '%s\n' 'SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_interface", DEVPATH=="*/vhci_hcd.0/*", ATTR{bInterfaceClass}=="fe", ENV{MODALIAS}=""' \
            | sudo -n tee "$EMU_TMC_RULE" >/dev/null
        sudo -n udevadm control --reload
    }
    emu_tmc_unquiet() {
        [ -e "$EMU_TMC_RULE" ] || return 0
        sudo -n rm -f "$EMU_TMC_RULE"
        sudo -n udevadm control --reload
    }
    emu_unbind() {
        [ -n "$EMU_BUSID" ] || return 0
        un_class=ff
        if [ "$EMU_TMC" = 1 ]; then
            un_class=fe
            sudo -n udevadm settle -t 5 || echo "note: $1: udev has not settled" >&2
        fi
        for intf in /sys/bus/usb/devices/"$EMU_BUSID":*; do
            [ -e "$intf/driver" ] || continue
            drv=$(basename "$(readlink "$intf/driver")")
            [ "$drv" != usbfs ] || continue
            case " ${EMU_KEEP_BOUND:-} " in *" $drv "*) continue ;; esac
            [ "$(cat "$intf/bInterfaceClass" 2>/dev/null)" = "$un_class" ] || continue
            intf=$(basename "$intf")
            emu_cmd "section unbind $drv from $intf before $1" >/dev/null || return 1
            printf '%s' "$intf" | sudo -n tee "/sys/bus/usb/drivers/$drv/unbind" >/dev/null || return 1
        done
    }
    # EMU_CDC=1, before attaching: a ModemManager whose filter lets a
    # ttyACM through opens it and sends AT commands, which would land in
    # the case's transactions. Version 1.24's default filter forbids the
    # emulated device whatever its interface's protocol. For a version or
    # a setting that does not, the rule is udev's own way to keep it off,
    # in /run, for the emulated devices only.
    # DEVPATH: udev's SUBSYSTEMS and KERNELS must match one ancestor, and
    # vhci_hcd.0 is a platform device. emu_stop removes the rule.
    EMU_MM_RULE=/run/udev/rules.d/90-oxrok-emu-mm.rules
    emu_cdc_quiet() {
        systemctl is-active -q ModemManager 2>/dev/null || return 0
        sudo -n mkdir -p /run/udev/rules.d
        printf '%s\n' 'DEVPATH=="*/vhci_hcd.0/*", ENV{ID_MM_DEVICE_IGNORE}="1"' \
            | sudo -n tee "$EMU_MM_RULE" >/dev/null
        sudo -n udevadm control --reload
    }
    emu_cdc_unquiet() {
        [ -e "$EMU_MM_RULE" ] || return 0
        sudo -n rm -f "$EMU_MM_RULE"
        sudo -n udevadm control --reload
    }
    # emu_options [KEY=VALUE...], in a scenario: the model's options for the
    # cases that follow, none restoring EMU_OPTIONS. It then runs emu_conns,
    # which a scenario on a node defines to set its conn= variables from
    # $EMU_TTY and the like: a case fails if its tty moved after its line was
    # read, so read them after anything that re-attaches (a scenario calls
    # emu_conns itself first, and after an unplug this does).
    emu_options() {
        set -- options "$@"
        emu_cmd "$*" >/dev/null || emu_fail "$EMU_MODEL: the emulator refused '$*'"
        emu_conns
    }
    # emu_standin [KEY=VALUE...], in a scenario with EMU_STANDIN: the stand-in's
    # options for the cases that follow, none for its defaults. The stand-in
    # checks them when it runs, and logs a violation for one it lacks.
    emu_standin() {
        EMU_STANDIN_OPTIONS="$*"
        export EMU_STANDIN_OPTIONS
    }
    # EMU_STANDIN, after tool T's run: its stand-ins' lines, once they have
    # ended, or 2 s on with a line that one has not. A copy, as one left
    # running would write on into the file.
    emu_standin_done() {
        [ -n "$EMU_STANDIN" ] || return 0
        if ! flock -w 2 -x "$TMP/standin.$1" true 8<&-; then
            echo "standin: still running 2 s after the tool ended" >>"$TMP/standin.$1"
        fi
        cp "$TMP/standin.$1" "$TMP/standin.$1.done"
        rm -f "$TMP/standin.$1"
    }
    # emu_hex TEXT: TEXT as hex, printf's backslash escapes included, for a
    # model's option: an option's value can hold no space.
    emu_hex() {
        printf "$1" | od -v -An -tx1 | tr -d ' \n'
    }
    # emu_tty_closing_wait CENTISECONDS, in a scenario, before a case whose
    # device stops reading: how long the kernel holds a tool's close for
    # bytes still in flight (30 s by default), through TIOCSSERIAL as root.
    # It lasts until the next attach, so a scenario puts 3000 back after.
    # serial_struct's closing_wait is at offset 40 on Linux.
    emu_tty_closing_wait() {
        [ "$EMU_DRY" = 0 ] || return 0
        emu_cmd "section tty closing_wait $1" >/dev/null || return 1
        EMU_CLOSING_NOW=$1
        sudo -n python3 -I -c '
import fcntl, os, struct, sys
fd = os.open(sys.argv[1], os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
info = bytearray(128)
fcntl.ioctl(fd, 0x541E, info)
struct.pack_into("H", info, 40, int(sys.argv[2]))
fcntl.ioctl(fd, 0x541F, info)
' "$EMU_TTY" "$1" || emu_fail "$EMU_MODEL: could not set closing_wait"
    }
    # EMU_CDC=1, before each tool's run: the tty back at the state a new
    # attach has, then a fresh model that knows nothing of the opening
    # and closing that took. In a section of its own, as an unbind is.
    emu_tty_restore() {
        emu_cmd "section tty restore before $1" >/dev/null || return 1
        if [ ! -c "$EMU_TTY" ] && ! emu_tty_find; then
            echo "$1: no tty: EMU_TTY='$EMU_TTY', nodes '$EMU_NODES', busid '$EMU_BUSID'" >&2
            emu_tty_state >&2
            return 1
        fi
        stty -F "$EMU_TTY" 9600 cs8 -parenb -cstopb -crtscts -ixon -ixoff clocal hupcl raw -echo \
            || return 1
        emu_cmd reset >/dev/null
    }
    # What the kernel has of the device, for a run with no tty: the
    # device's directory, each interface's class and driver, the ttyACM
    # nodes there are, and the server's last attach lines. Then whether
    # the device went with the server knowing: its last events, the vhci
    # ports in use (a port the kernel dropped on its own is free there,
    # while the server holds it still), the server's last stderr lines and
    # the kernel's last about USB/IP and the bus.
    emu_tty_state() {
        ets_dir=/sys/bus/usb/devices/$EMU_BUSID
        if [ -n "$EMU_BUSID" ] && [ -d "$ets_dir" ]; then
            echo "  $ets_dir: configuration '$(cat "$ets_dir/bConfigurationValue" 2>/dev/null)'"
            for ets_if in "$ets_dir":*; do
                [ -d "$ets_if" ] || continue
                ets_drv=none
                [ -e "$ets_if/driver" ] && ets_drv=$(basename "$(readlink "$ets_if/driver")")
                echo "  ${ets_if##*/}: class $(cat "$ets_if/bInterfaceClass" 2>/dev/null), driver $ets_drv, tty $(ls "$ets_if/tty" 2>/dev/null | tr '\n' ' ')"
            done
        else
            echo "  no $ets_dir"
        fi
        echo "  nodes: $(ls /dev/ttyACM* 2>/dev/null | tr '\n' ' ')"
        echo "  attach lines: $(grep -E '^(READY|REPLUGGED|RENUMERATED) ' "$TMP/emu.out" | tail -n 3 | tr '\n' '|')"
        echo "  events: $(grep -E '^EVENT ' "$TMP/emu.out" | tail -n 3 | tr '\n' '|')"
        # One status file per controller: status, then status.1 and on.
        ets_ports=unavailable
        for ets_st in /sys/devices/platform/vhci_hcd.0/status /sys/devices/platform/vhci_hcd.0/status.[0-9]*; do
            [ -e "$ets_st" ] || continue
            [ "$ets_ports" != unavailable ] || ets_ports=
            if [ ! -r "$ets_st" ]; then
                ets_ports="$ets_ports${ets_st##*/} unreadable|"
                continue
            fi
            ets_ports=$ets_ports$(awk '$1 != "hub" && $3 != "004" { print $1 " " $2 " " $3 " " $7 }' "$ets_st" | tr '\n' '|')
        done
        echo "  vhci ports in use: ${ets_ports:-none}"
        echo "  emulator stderr: $(tail -n 3 "$TMP/emu.err" 2>/dev/null | tr '\n' '|')"
        if ets_kernel=$(sudo -n dmesg 2>/dev/null); then
            echo "  kernel:"
            printf '%s\n' "$ets_kernel" | grep -E 'vhci|usbip|usb [0-9]+-[0-9]|cdc_acm' | tail -n 8 | sed 's/^/    /'
        else
            echo "  kernel: dmesg unreadable"
        fi
    }
    # The device's ttyACMn from sysfs, when the attach line named none
    # or one that is gone: after a replug, cdc_acm can bind after the
    # server stopped waiting for nodes, and the line then lists no tty.
    # Waits up to 10 s; the node found is opened to all and named
    # generically in the outputs, as the server's own would be, and the
    # scenario's emu_conns sets its conn= variables again. Its variables
    # are its own: emu_case's t (the tool) and the like are the caller's.
    # The mode is set once udev has settled (it applies its own rules to a
    # new node, which would undo an earlier chmod), and checked. An attach
    # that got no tty in 10 s is not waited for again: the cases after it
    # fail at once rather than hold the emulator lock 10 s each.
    emu_tty_find() {
        [ -n "$EMU_BUSID" ] || return 1
        etf_key="$EMU_BUSID $EMU_USB"
        # After a wait that timed out for this attach, one look, no wait.
        etf_tries=100
        [ "${EMU_TTY_LOST:-}" != "$etf_key" ] || etf_tries=1
        etf_i=0
        while [ $etf_i -lt $etf_tries ]; do
            for etf_sys in /sys/bus/usb/devices/"$EMU_BUSID":*/tty/ttyACM*; do
                etf_node=/dev/${etf_sys##*/}
                [ -c "$etf_node" ] || continue
                sudo -n udevadm settle -t 5 || echo "note: $EMU_MODEL: udev has not settled" >&2
                sudo -n chmod 666 "$etf_node" || return 1
                if [ ! -r "$etf_node" ] || [ ! -w "$etf_node" ]; then
                    echo "note: $EMU_MODEL: $etf_node is not open to all after chmod" >&2
                    return 1
                fi
                echo "note: $EMU_MODEL: $etf_node found in sysfs (EMU_TTY was '$EMU_TTY')" >&2
                EMU_TTY=$etf_node
                EMU_NODES=${EMU_NODES:+$EMU_NODES,}$etf_node
                export EMU_TTY EMU_NODES
                printf 's#%s([^0-9]|$)#%s\\1#g\n' "$etf_node" "$(echo "$etf_node" | sed -E 's#[0-9]+$#N#')" >>"$TMP/emu.sed"
                emu_conns
                return 0
            done
            etf_i=$((etf_i + 1))
            [ $etf_i -lt $etf_tries ] && sleep 0.1
        done
        if [ "${EMU_TTY_LOST:-}" != "$etf_key" ]; then
            EMU_TTY_LOST=$etf_key
            echo "note: $EMU_MODEL: no tty for $EMU_BUSID in 10 s; the cases after this one look without waiting" >&2
        fi
        return 1
    }
    # EMU_CDC=1: the transactions as a tty's, see the head of this file.
    # Joined data longer than 1 KiB is its digest, as the fixtures have it.
    emu_tx_tty() {
        python3 -I -c '
import hashlib, re, sys
OUT = re.compile(r"bulk_out ([0-9a-f]{2}) ([0-9a-f]+|-) -> [0-9]+$")
IN = re.compile(r"bulk_in ([0-9a-f]{2}) [0-9]+ -> ([0-9a-f]+|-)$")
SETUP = re.compile(r"ctl_out 21 (20|22) ")
key, data, setup = None, "", []
line = "80250000000008 -> ok"
lines = "0000"
stalled = ""
def flush_data():
    global key, data
    if key and data:
        shown = data
        size = len(shown) // 2
        if size > 1024:
            shown = "@%d:%s" % (size, hashlib.sha256(bytes.fromhex(data)).hexdigest())
        if key[0] == "out":
            print("bulk_out %s %s -> %d" % (key[1], shown, size))
        else:
            print("bulk_in %s %d -> %s" % (key[1], size, shown))
    key, data = None, ""
def flush_setup():
    global setup, line, lines, stalled
    coding = [l for l in setup if l.split()[2] == "20"]
    if coding:
        last = coding[-1].split(" ", 5)[5]
        if last != line:
            print(coding[-1])
        line = last
    for l in setup:
        if l.split()[2] != "22":
            continue
        value = l.split()[3]
        if "stall" in l:
            if l != stalled:
                print(l)
            stalled = l
        elif value != lines:
            print(l)
            lines = value
    setup = []
def swap_parity(text):
    w = text.split(" ")
    if w[2] == "20" and len(w[5]) == 14 and w[5][10:12] in ("01", "02"):
        w[5] = w[5][:10] + ("02" if w[5][10:12] == "01" else "01") + w[5][12:]
    return " ".join(w)
for text in sys.stdin:
    text = text.rstrip("\n")
    m = OUT.match(text)
    k = ("out", m.group(1)) if m else None
    if not m:
        m = IN.match(text)
        k = ("in", m.group(1)) if m else None
    if m:
        flush_setup()
        if k != key:
            flush_data()
        key = k
        if m.group(2) != "-":
            data += m.group(2)
        continue
    flush_data()
    if SETUP.match(text):
        setup.append(swap_parity(text) if sys.argv[1] == "a" else text)
        continue
    flush_setup()
    print(text)
flush_data()
flush_setup()
' "$1"
    }
    # emu_case --bound DRV: binds DRV to the device's vendor interfaces, so that
    # each tool starts as on a fresh plug in, not after the other's detach. Its
    # probe is a section of its own. A kernel without DRV runs the case unbound,
    # with a note, as the transactions then show nothing else.
    emu_bind() {
        [ -n "$EMU_BUSID" ] || return 0
        bi_class=ff
        if [ "$EMU_TMC" = 1 ]; then
            bi_class=fe
            emu_cmd "section load $2 before $1" >/dev/null || return 1
            sudo -n modprobe "$2" 2>/dev/null
        fi
        if [ ! -d "/sys/bus/usb/drivers/$2" ]; then
            echo "note: $1: no $2 in this kernel, the case runs unbound"
            return 0
        fi
        for intf in /sys/bus/usb/devices/"$EMU_BUSID":*; do
            [ "$(cat "$intf/bInterfaceClass" 2>/dev/null)" = "$bi_class" ] || continue
            [ ! -e "$intf/driver" ] || continue
            intf=$(basename "$intf")
            emu_cmd "section bind $2 to $intf before $1" >/dev/null || return 1
            printf '%s' "$intf" | sudo -n tee "/sys/bus/usb/drivers/$2/bind" >/dev/null || return 1
        done
    }
    emu_tx() {
        EMU_SECTION="# section $1" awk '$0 == ENVIRON["EMU_SECTION"] { on = 1; next }
            /^# section / { on = 0 } on && !/^#/' "$EMULOG/$EMU_MODEL.log"
    }
    # The transactions of a --hangs case, made deterministic: a driver
    # that never ends may repeat its last steps for as long as the
    # timeout lets it, so where the log is periodic up to its end (a
    # period of at most EMU_HANG_PERIOD lines, default 512, seen at
    # least three times), it is cut after the first full period and a
    # `~` line says so. Three periods are all the cut checks: they do
    # not tell a loop that runs until the timeout from one that stops
    # after a few rounds, and the line claims no more than that. Of the periods, the one that keeps the fewest lines wins (an
    # outer loop over an inner one). A log without such a tail, a driver
    # that waits without a transfer, is kept whole.
    emu_hang_cut() {
        awk -v pmax="${EMU_HANG_PERIOD:-512}" '
            { l[NR] = $0 }
            END {
                n = NR; best = n; bp = 0
                for (p = 1; p <= pmax && 3 * p <= n && p < best; p++) {
                    # l[s..n] repeats with period p from s = j - p + 1.
                    j = n
                    while (j > p && l[j] == l[j - p]) j--
                    s = j - p + 1
                    if (n - s + 1 >= 3 * p && j < best) { best = j; bp = p }
                }
                for (i = 1; i <= best; i++) print l[i]
                if (bp) printf "~ the last %d lines repeat to the end (3 or more times)\n", bp
            }'
    }
    # EMU_TX_FOLD=1: runs of transactions of the same shape folded into
    # one line each (see the head of this file).
    emu_tx_fold() {
        python3 -I -c '
import hashlib, re, sys
digest = re.compile(r"@([0-9]+):([0-9a-f]{64})")
key, run = None, []
def flush():
    if len(run) > 1:
        h = hashlib.sha256("".join(l + "\n" for l in run).encode()).hexdigest()
        print(key.replace("\0", "fold=%d:%s" % (len(run), h)))
    else:
        for l in run:
            print(l)
for line in sys.stdin:
    line = line.rstrip("\n")
    m = list(digest.finditer(line))
    k = None
    if len(m) == 1 and line[:1] not in "!#~":
        k = line[:m[0].start(2)] + "\0" + line[m[0].end(2):]
    if k is not None and k == key:
        run.append(line)
        continue
    flush()
    key, run = k, [line]
flush()
'
    }
    emu_slug() {
        echo "$1" | tr 'A-Z' 'a-z' | sed -E 's/[^a-z0-9]+/-/g; s/^-//; s/-$//'
    }

    # A reset of its own before a case line that names the address: a
    # board the case's reset would re-attach (it renumerated in the case
    # before, or the options changed its descriptors) moves now, and
    # EMU_USB, read when the case line runs, follows. The case's reset
    # then changes nothing. Good for one run: a full case's second tool
    # meets a board the first one moved.
    emu_reset() { [ "$EMU_DRY" = 1 ] || emu_cmd reset >/dev/null; }

    # Puts a device an armed unplug took off the bus back on it, and
    # takes over the new attach's nodes and address.
    emu_replug() {
        emu_cmd replug >/dev/null
    }
    # emu_interrupt SKIP PID: once the emulator prints EVENT interrupt
    # after line SKIP of its output, sends SIGINT to the children of PID
    # (timeout's tool); gives up when PID has ended.
    emu_interrupt() {
        while kill -0 "$2" 2>/dev/null; do
            if tail -n +$(($1 + 1)) "$TMP/emu.out" | grep -q -x 'EVENT interrupt'; then
                pkill -INT -P "$2"
                return 0
            fi
            sleep 0.02
        done
    }

    # Builds tools/libsigrok-run.c once per run against the oracle's
    # libsigrok: the prefix sigrok-cli runs from (LIBSIGROK_PREFIX
    # overrides it), glib's headers, and the libsigrok.so sigrok-cli
    # loads, which the check after the build holds it to (the
    # --coverage build then counts the runner's runs in the same .gcda
    # files). Sets EMU_LIBSIGROK_RUN, or EMU_LIBSIGROK_ERR on failure.
    EMU_LIBSIGROK_RUN=""
    EMU_LIBSIGROK_ERR=""
    emu_libsigrok_run() {
        [ -z "$EMU_LIBSIGROK_RUN" ] || return 0
        [ -z "$EMU_LIBSIGROK_ERR" ] || return 1
        cli=$(command -v "$SIGROK_CLI") || { EMU_LIBSIGROK_ERR="no $SIGROK_CLI on PATH"; return 1; }
        prefix=${LIBSIGROK_PREFIX:-$(dirname "$(dirname "$cli")")}
        libdir=$prefix/lib
        [ -e "$libdir/libsigrok.so" ] || libdir=$prefix/lib64
        [ -e "$libdir/libsigrok.so" ] || { EMU_LIBSIGROK_ERR="no libsigrok.so under $prefix"; return 1; }
        # Not libsigrok.pc: its Requires.private ask for the -devel
        # package of every library libsigrok links, of which the runner
        # uses none. libsigrok.h needs glib's headers alone.
        if ! flags=$(pkg-config --cflags --libs glib-2.0 2>"$TMP/lsr.err"); then
            EMU_LIBSIGROK_ERR="pkg-config glib-2.0 (the glib headers, glib2-devel): $(head -1 "$TMP/lsr.err")"; return 1
        fi
        # shellcheck disable=SC2086
        if ! cc -std=gnu11 -O1 -o "$TMP/libsigrok-run" "$TOOLS/libsigrok-run.c" -I"$prefix/include" $flags \
                -L"$libdir" -lsigrok -Wl,-rpath,"$libdir" -Wl,-rpath-link,"$libdir" 2>"$TMP/lsr.err"; then
            EMU_LIBSIGROK_ERR="cc failed: $(head -3 "$TMP/lsr.err" | tr '\n' ' ')"; return 1
        fi
        a=$(ldd "$cli" | sed -n 's/^[[:space:]]*libsigrok\.so[^ ]* => \([^ ]*\).*/\1/p')
        b=$(ldd "$TMP/libsigrok-run" | sed -n 's/^[[:space:]]*libsigrok\.so[^ ]* => \([^ ]*\).*/\1/p')
        if [ -z "$a" ] || [ "$(readlink -f "$a")" != "$(readlink -f "$b")" ]; then
            EMU_LIBSIGROK_ERR="the runner loads libsigrok '$b', sigrok-cli '$a'"; return 1
        fi
        EMU_LIBSIGROK_RUN=$TMP/libsigrok-run
    }
    # The name of tool T (a or b) of the case running, for messages.
    emu_tname() {
        if [ "$1" = b ]; then echo oxrok
        elif [ "$libsig" = 1 ]; then echo libsigrok-run
        else echo sigrok-cli; fi
    }

    # emu_case NAME [--keep-header] [--stderr] [--names] [--filter SED]
    #          [--digest] [--expect-fail] [--no-output] [--driver ID]
    #          [--oracle-bug WHY [--oracle-hangs]] [--oracle-differs WHY] [--oxrok-fails WHY]
    #          [--unplug WHEN]
    #          [--interrupt WHEN] [--timeout S] [--hangs] [--record]
    #          [--libsigrok [--oxrok]] [--tx-filter SED] [--no-oracle-only] [--bound DRV] -- ARGS...
    #   The flags of case_, plus: --digest, the compared output ends
    #   with the SHA-256 of the whole output before --filter (a filter
    #   that keeps every 64th line of a frame still compares every
    #   byte); --expect-fail, the tools must exit
    #   with a failure; --no-output, the compared output must be empty
    #   (a --set prints nothing) rather than not empty; --driver, the
    #   driver the case uses when the model has several in EMU_DRIVER
    #   (default: the first); --oracle-bug, a full case that sigrok-cli
    #   cannot run because of the libsigrok bug WHY: sigrok-cli must
    #   fail (so a fix upstream shows up as a failing case, to be made
    #   an ordinary one), its stderr is kept in the golden SLUG.oracle,
    #   and oxrok alone is held to the .out and .tx goldens (runs of a
    #   repeated stderr line count once there, as a driver that loops
    #   on an error repeats its message as often as the time lets it).
    #   --oracle-differs, a full case where sigrok-cli exits 0 but is
    #   wrong because of the libsigrok bug WHY: sigrok-cli must exit 0
    #   and its output or transactions must differ from oxrok's; its
    #   stdout, prepared as the case says (never its stderr), is kept in
    #   the golden SLUG.oracle, oxrok is held to the .out and .tx
    #   goldens, and a sigrok-cli that matches oxrok fails the case
    #   ("oracle fixed?"). --expect-fail and --stderr then apply to
    #   oxrok alone (an oxrok that refuses what sigrok-cli runs).
    #   --oxrok-fails, a full case whose capture fails, for which sigrok-cli
    #   exits as ever: oxrok must exit 1 and say `capture failed: ` on stderr
    #   with WHY in its text (A|B when either can come, as the pace has it).
    #   In an --unplug case the last line of a refused start does as well,
    #   when the unplug gets there before the capture, and WHY is only a note,
    #   as what an unplug says depends on the pace. That line is taken
    #   out, and the rest is compared as always, without --oracle too. In a
    #   --record case the fixture says `# fails: WHY`.
    #   --unplug and --interrupt arm the emulator's event at WHEN
    #   (in=EP:N, out=EP:N or model; docs/USB.md) for each tool's run,
    #   which must fire it: the device leaves the bus and comes back
    #   after the run (a case that names the device by address or node
    #   gets the attach before the unplug), or the tool gets SIGINT.
    #   --timeout stops each tool after S seconds rather than
    #   EMU_CASE_TIMEOUT; a sigrok-cli under --oracle-bug that has to be
    #   stopped so fails as the case wants; with --oracle-hangs it must
    #   be stopped so, not fail any other way. --hangs, an oracle case
    #   where the C driver never ends: it passes when sigrok-cli is
    #   stopped by the timeout (and fails when it ends on its own), its
    #   transactions cut where they start repeating (emu_hang_cut), runs
    #   of a repeated output line counted once; sigrok-cli's stdout is
    #   lost with it, so such a case compares --stderr or --no-output.
    #   --oracle-env VAR=VALUE, in sigrok-cli's environment alone, to make
    #   a crash that depends on what the heap holds come every time;
    #   --no-oracle-only, a case that runs only without --oracle, for
    #   what sigrok-cli cannot run first (a flag it lacks, an address its
    #   upload would move); an --oracle run skips it, so its goldens come
    #   from an oxrok bless (EMU_BLESS=1 or missing), and its slug counts in
    #   every mode, so that an --oracle bless keeps them.
    #   --tx-filter, a sed -E script over each tool's transaction log
    #   before it is compared, for an order the C driver's timing decides;
    #   the case says what it hides. --libsigrok, a library-verified
    #   oracle case: libsigrok-run
    #   (tools/libsigrok-run.c, sigrok-cli's syntax, no limit needed,
    #   --stop-after N its own sample count) runs in sigrok-cli's place
    #   and alone, whatever oxrok has, held to the case's goldens like
    #   any oracle case; it takes --hangs, --timeout, --expect-fail,
    #   events and --gcov, not --oracle-bug, --oracle-differs or
    #   --record, and runs only under --oracle. --oxrok, with --libsigrok:
    #   a full case whose oracle is libsigrok-run, not sigrok-cli, for a
    #   driver sigrok-cli cannot drive once oxrok has it: same arguments,
    #   same goldens, and every flag of a full case.
    #   --record records oxrok's
    #   run of a full case with OXROK_USB_RECORD and OXROK_HID_RECORD
    #   (the USB one kept when both wrote) as the replay fixture
    #   tests/fixtures/DRIVER/emu-SLUG.txt, its stdout as emu-SLUG.out
    #   (DRIVER with - made _), which tests/emu_replay.rs replays through
    #   oxrok with OXROK_USB_REPLAY or OXROK_HID_REPLAY; like the goldens,
    #   EMU_BLESS=1 writes them and otherwise the recording must match
    #   them, so a recording that is not deterministic fails. The name
    #   neither starts nor ends with white space and holds no tab or
    #   newline: it is the section name in the log.
    # Whether the text $1 holds one of the |-separated reasons of $2.
    emu_fails_says() {
        printf '%s\n' "$2" | tr '|' '\n' | grep -qF -f - -- /dev/fd/3 3<<EOF
$1
EOF
    }

    emu_case_once() {
        name=$1; shift
        strip=1; which=stdout; names=0; filter_expr=""; expect=0; no_output=0; bug=""; digest=0
        event=""; case_timeout=$EMU_CASE_TIMEOUT; record=0; hangs=0; differs=""; libsig=0; oracle_hangs=0; libsig_full=0; tx_filter=""; no_oracle_only=0; bound=""; oracle_env=""; ofails=""; rec_fix=""
        driver=${EMU_DRIVER%% *}
        while [ $# -gt 0 ] && [ "$1" != "--" ]; do
            case "$1" in
                --keep-header) strip=0 ;;
                --stderr) which=stderr ;;
                --names) names=1 ;;
                --filter) filter_expr=$2; shift ;;
                --digest) digest=1 ;;
                --expect-fail) expect=1 ;;
                --no-output) no_output=1 ;;
                --driver) driver=$2; shift ;;
                --oracle-bug) bug=$2; shift ;;
                --oracle-hangs) oracle_hangs=1 ;;
                --oracle-differs) differs=$2; shift ;;
                --oxrok-fails) ofails=$2; shift ;;
                --unplug) event="unplug $2"; shift ;;
                --interrupt) event="interrupt $2"; shift ;;
                --timeout) case_timeout=$2; shift ;;
                --record) record=1 ;;
                --hangs) hangs=1 ;;
                --libsigrok) libsig=1 ;;
                --oxrok) libsig_full=1 ;;
                --tx-filter) tx_filter=$2; shift ;;
                --no-oracle-only) no_oracle_only=1 ;;
                --oracle-env) oracle_env=$2; shift ;;
                --bound) bound=$2; shift ;;
                *) emu_fail "$name: emu_case has no flag $1"; return ;;
            esac
            shift
        done
        [ $# -gt 0 ] && shift
        nargs=$#
        case "$name" in
            "" | [[:space:]]* | *[[:space:]] | *"$(printf '\t')"* | *"
"*)
                emu_fail "'$name': a case name is not empty, holds no tab or newline, and neither starts nor ends with white space"
                return ;;
        esac
        case "$name" in *"$filter"*) ;; *) return ;; esac
        slug=$(emu_slug "$name")
        case " $emu_slugs " in
            *" $slug "*) emu_fail "$name: another case of $EMU_MODEL has the file name $slug"; return ;;
        esac
        emu_slugs="$emu_slugs $slug"
        if [ $no_oracle_only = 1 ] && [ $no_oracle = 0 ]; then
            [ "$EMU_DRY" != 1 ] || emu_dry_noo=$((emu_dry_noo + 1))
            return
        fi
        case "$OXROK_DRIVERS" in *" $driver "*) mode=full; tools="a b" ;; *) mode=oracle; tools=a ;; esac
        # A library case is the runner's alone, whatever oxrok has,
        # unless it says --oxrok.
        label=$mode
        if [ $libsig = 1 ]; then
            if [ $libsig_full = 1 ]; then label="$mode, library"; else mode=oracle; tools=a; label=library; fi
        elif [ $libsig_full = 1 ]; then
            emu_fail "$name: --oxrok goes with --libsigrok"; return
        fi
        if [ "$EMU_DRY" != 1 ] && [ "${EMU_ATTACH_FAILED:-0}" = 1 ]; then
            emu_fail "$name: the scenario's emu_attached failed for this attach [$*]"; return
        fi
        if [ "$EMU_DRY" = 1 ]; then
            # A case of a driver EMU_FULL lists counts as full even when
            # oxrok -L lacks it: the model then gets its session, where
            # the case fails as in a normal run instead of being skipped.
            case "$mode:$libsig: $EMU_FULL " in full:* | *:0:*" $driver "*) emu_dry_full=$((emu_dry_full + 1)) ;; *) emu_dry_oracle=$((emu_dry_oracle + 1)) ;; esac
            return
        fi
        why=""
        # A driver the scenario says oxrok has must not quietly fall
        # back to an oracle case.
        if [ $mode = oracle ] && { [ $libsig = 0 ] || [ $libsig_full = 1 ]; }; then
            case " $EMU_FULL " in *" $driver "*) why="; oxrok -L lacks $driver, which EMU_FULL lists" ;; esac
        fi
        # Without --oracle: oxrok alone, and no case without it.
        if [ $no_oracle = 1 ]; then
            if [ $mode = oracle ]; then
                if [ -n "$why" ]; then emu_fail "$name (oracle):${why#;} [$*]"; else skipped=$((skipped + 1)); fi
                return
            fi
            tools=b
        fi
        if [ $libsig = 1 ]; then
            if [ $libsig_full = 0 ] && { [ -n "$bug" ] || [ -n "$differs" ] || [ $record = 1 ]; }; then
                emu_fail "$name (library): --libsigrok without --oxrok takes neither --oracle-bug, --oracle-differs nor --record"; return
            fi
            # Only when it will run: without --oracle there is no sigrok to build on.
            if [ "$tools" != b ] && ! emu_libsigrok_run; then
                emu_fail "$name (library): no libsigrok runner: $EMU_LIBSIGROK_ERR [$*]"; return
            fi
        fi
        # oxrok's port must end where the C driver hangs: such a full
        # case is an --oracle-bug one.
        if [ $hangs = 1 ] && { [ $mode = full ] || [ -n "$bug" ]; }; then
            why="$why; --hangs takes an oracle case (a full case whose sigrok-cli hangs is an --oracle-bug one)"
        fi
        if [ -n "$differs" ]; then
            [ $mode = full ] || why="$why; --oracle-differs needs oxrok's $driver"
            if [ -n "$bug" ] || [ $hangs = 1 ] || [ $record = 1 ]; then
                why="$why; --oracle-differs takes neither --oracle-bug, --hangs nor --record"
            fi
        fi
        if [ -n "$ofails" ] && [ $mode != full ]; then why="$why; --oxrok-fails needs oxrok's $driver"; fi
        tty0=$EMU_TTY
        for t in $tools; do
            if [ $t = b ]; then tool=$OXROK; elif [ $libsig = 1 ]; then tool=$EMU_LIBSIGROK_RUN; else tool=$SIGROK_CLI; fi
            if ! emu_cmd reset >/dev/null; then
                emu_fail "$name: the emulator did not answer"; return
            fi
            # After the reset: a reset that applies new options
            # renumerates the device, and its drivers bind again.
            # So does the replug after sigrok-cli's run in an --unplug
            # case: libftdi's detach would have left them off for oxrok,
            # whose USB layer gives back on release what it detached
            # (ftdi_sio's probe would land among oxrok's transactions).
            replugged=0
            case "$t: $event" in "b: unplug"*) replugged=1 ;; esac
            if [ -z "$bound" ] && { [ $no_oracle = 1 ] || [ $replugged = 1 ] || [ "$EMU_TMC" = 1 ]; } && ! emu_unbind "$name"; then
                emu_fail "$name: could not unbind the kernel drivers as sigrok-cli's run would have"; return
            fi
            if [ -n "$bound" ] && ! emu_bind "$name" "$bound"; then
                emu_fail "$name: could not bind $bound"; return
            fi
            if [ "$EMU_CDC" = 1 ] && ! emu_tty_restore "$t $name"; then
                emu_fail "$name: could not put the tty back"; return
            fi
            if [ "$EMU_CDC" = 1 ] && [ "$EMU_TTY" != "$tty0" ]; then
                case " $* " in
                    *"$tty0"[:\ ]*)
                        emu_fail "$name: the tty moved from $tty0 to $EMU_TTY after the scenario read it"; return ;;
                esac
            fi
            if ! emu_cmd "section $t $name" >/dev/null; then
                emu_fail "$name: the emulator did not answer"; return
            fi
            if [ -n "$event" ] && ! emu_cmd "arm $event" >/dev/null; then
                emu_fail "$name: the emulator refused 'arm $event'"; return
            fi
            evskip=$(wc -l <"$TMP/emu.out")
            # A tool that hangs on the model must not hold the lock for
            # ever; 124 is timeout's status. It runs in the background so
            # that a signal's trap runs at once, not when the tool ends.
            # A command run in the background starts with SIGINT ignored;
            # an interrupt case gives the tool the default that a
            # terminal's Ctrl-C meets.
            # shellcheck disable=SC2086
            case "$event" in
                interrupt*) set -- env --default-signal=INT $EMU_WRAP "$tool" "$@" ;;
                *) set -- $EMU_WRAP "$tool" "$@" ;;
            esac
            preload=""
            if { [ $hangs = 1 ] || [ $oracle_hangs = 1 ]; } && [ $t = a ] && [ -n "$EMU_TERM_EXIT" ]; then
                preload=$EMU_TERM_EXIT
            fi
            if [ -n "$EMU_ORACLE_USB_FLOOR_MS" ] && [ $t = a ] && [ -n "$EMU_USB_FLOOR" ]; then
                preload="$preload${preload:+ }$EMU_USB_FLOOR"
                set -- env EMU_ORACLE_USB_FLOOR_MS="$EMU_ORACLE_USB_FLOOR_MS" "$@"
            fi
            if [ -n "$EMU_ORACLE_PPCLAIM_SETTLE_MS" ] && [ $t = a ] && [ -n "$EMU_PPCLAIM_SETTLE" ]; then
                preload="$preload${preload:+ }$EMU_PPCLAIM_SETTLE"
                set -- env EMU_ORACLE_PPCLAIM_SETTLE_MS="$EMU_ORACLE_PPCLAIM_SETTLE_MS" "$@"
            fi
            if [ -n "$preload" ]; then
                set -- env LD_PRELOAD="$preload" "$@"
            fi
            if [ -n "$oracle_env" ] && [ $t = a ]; then
                set -- env "$oracle_env" "$@"
            fi
            if [ $record = 1 ] && [ $t = b ]; then
                rm -f "$TMP/rec.usb" "$TMP/rec.hid"
                set -- env OXROK_USB_RECORD="$TMP/rec.usb" OXROK_HID_RECORD="$TMP/rec.hid" "$@"
            fi
            if [ -n "$EMU_STANDIN" ]; then
                rm -f "$TMP/standin.$t" "$TMP/standin.$t.done"
                : >"$TMP/standin.$t"
                set -- env PATH="$EMU_STANDIN_DIR:$PATH" EMU_STANDIN_LOG="$TMP/standin.$t" "$@"
            fi
            # stdin is /dev/null, whatever the harness was launched with,
            # as sigrok-cli stops a capture at any key or at EOF. A case
            # that interrupts it gets a FIFO that stays quiet instead, or
            # a --continuous capture would be over before the signal.
            stdin=/dev/null
            case $event in
                interrupt*)
                    stdin=$TMP/quiet-stdin
                    [ -p "$stdin" ] || mkfifo "$stdin"
                    ;;
            esac
            timeout -k 5 "$case_timeout" "$@" <>"$stdin" >"$TMP/$t.out" 2>"$TMP/$t.err" 8<&- &
            TOOLPID=$!
            shift $(($# - nargs))
            WATCHPID=""
            case "$event" in
                interrupt*) emu_interrupt "$evskip" "$TOOLPID" 8<&- & WATCHPID=$! ;;
            esac
            wait "$TOOLPID"
            st=$?
            [ $t = b ] || a_st=$st
            TOOLPID=""
            if [ -n "$WATCHPID" ]; then kill "$WATCHPID" 2>/dev/null; wait "$WATCHPID" 2>/dev/null; fi
            if [ $st = 124 ] && { [ -z "$bug" ] || [ $t = b ]; } && [ $hangs = 0 ]; then
                why="$why; $(basename "$tool") timed out after $case_timeout s"
            fi
            if [ -n "$bug" ] && [ $t = a ]; then
                [ $st = 0 ] && why="$why; sigrok-cli no longer fails ($bug fixed?): make it an ordinary case"
                if [ $oracle_hangs = 1 ]; then
                    case $st in
                        124 | 137) ;;
                        *) why="$why; sigrok-cli exited $st before the timeout, where --oracle-hangs says it never ends" ;;
                    esac
                fi
            elif [ -n "$differs" ] && [ $t = a ]; then
                [ $st = 0 ] || why="$why; sigrok-cli exited $st, where --oracle-differs says it exits 0"
            elif [ -n "$ofails" ] && [ $t = b ]; then
                [ $st = 1 ] || why="$why; oxrok exited $st, where --oxrok-fails says it exits 1 ($ofails)"
                # The reason goes before anything is compared. An unplug can
                # get there before the capture does: the error of the start
                # it refused, the last line, instead. Which error an unplug
                # gives depends on the pace, so its text is not held to WHY.
                ofails_unplug=0
                case $event in unplug*) ofails_unplug=1 ;; esac
                if grep -q '^capture failed: .' "$TMP/b.err"; then
                    ofails_said=$(grep '^capture failed: .' "$TMP/b.err" | tail -n 1)
                    sed -i '/^capture failed: /d' "$TMP/b.err"
                elif [ $ofails_unplug = 1 ]; then
                    ofails_said=$(tail -n 1 "$TMP/b.err")
                    sed -i '$d' "$TMP/b.err"
                else
                    ofails_said=""
                fi
                if [ -z "$ofails_said" ]; then
                    why="$why; oxrok gave no 'capture failed: ' line ($ofails)"
                elif [ $ofails_unplug = 0 ] && ! emu_fails_says "$ofails_said" "$ofails"; then
                    why="$why; oxrok said '$ofails_said', where --oxrok-fails says '$ofails'"
                fi
            elif [ $hangs = 1 ]; then
                # 137: timeout's KILL, 5 s after a TERM that did not end it.
                case $st in
                    124 | 137) ;;
                    *) why="$why; $(basename "$tool") exited $st before the timeout, where --hangs says it never ends" ;;
                esac
            else
                if [ $expect = 0 ] && [ $st != 0 ]; then why="$why; $(basename "$tool") exited $st"; fi
                if [ $expect = 1 ] && [ $st = 0 ]; then why="$why; $(basename "$tool") did not fail"; fi
            fi
            # Once the run's status is checked (emu_cmd sets st): a
            # renumeration the run caused is reported by the next reply, so the
            # outputs name its address generically and the next case
            # line reads it in EMU_USB.
            if ! emu_cmd sync >/dev/null; then
                emu_fail "$name: the emulator did not answer"; return
            fi
            emu_standin_done $t
            case "$event" in
                unplug*)
                    if ! emu_replug; then emu_fail "$name: the emulator did not replug the device"; return; fi ;;
            esac
            if [ -n "$event" ] && ! tail -n +$((evskip + 1)) "$TMP/emu.out" | grep -q -x "EVENT ${event%% *}"; then
                why="$why; the armed ${event%% *} never fired under $(basename "$tool")"
            fi
        done
        for t in $tools; do
            tname=$(emu_tname $t)
            emu_tx "$t $name" >"$TMP/$t.tx"
            v=$(grep -c '^!' "$TMP/$t.tx")
            # The session's count is the server log's; a stand-in's violations
            # are the case's alone.
            emu_case_v=$((emu_case_v + v))
            if [ -n "$EMU_STANDIN" ]; then
                cat "$TMP/standin.$t.done" >>"$TMP/$t.tx"
                v=$(grep -c '^!' "$TMP/$t.tx")
            fi
            if [ "$EMU_CDC" = 1 ]; then
                emu_tx_tty "$t" <"$TMP/$t.tx" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.tx"
            fi
            # libusb's backend reads string descriptors at listing, which nusb and
            # sigrok-cli don't. The kernel's own reads when a reset enumerates the
            # device again (USBTMC's reset at the open of a Siglent, between the
            # configuration descriptor and SET_CONFIGURATION) are in every tool's
            # log and in the goldens, so they stay, and line numbers in a case's
            # --tx-filter count the same on both backends.
            if [ "$EMU_TMC" = 1 ] && [ $t = b ] && [ "${OXROK_USB_BACKEND:-}" = libusb ]; then
                awk '/^ctl_in 00 06 0200 / { e = 1 } /^ctl_out 00 09 / { e = 0 }
                    /^ctl_in 00 06 03[0-9a-f][0-9a-f] / && !e { next } { print }' \
                    "$TMP/$t.tx" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.tx"
            fi
            if [ -n "$tx_filter" ]; then
                sed -E "$tx_filter" "$TMP/$t.tx" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.tx"
            fi
            # The fold runs before the --hangs cut, so the cut sees folded
            # lines: a loop that repeats a digested transfer of one shape
            # folds into a single line whose count is however many rounds
            # ran before the timeout, and the period the cut looks for is
            # gone. Do not set EMU_TX_FOLD=1 on a model whose --hangs
            # cases loop over such a transfer.
            if [ "$EMU_TX_FOLD" = 1 ]; then
                emu_tx_fold <"$TMP/$t.tx" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.tx"
            fi
            if [ $hangs = 1 ]; then
                emu_hang_cut <"$TMP/$t.tx" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.tx"
            fi
            # The attach's node names and address made generic first, so
            # that --filter and --names see the text the goldens hold.
            for f in out err; do
                sed -E -f "$TMP/emu.sed" "$TMP/$t.$f" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.$f"
            done
            # Under --oracle-differs sigrok-cli exits 0: its stdout is
            # what it got wrong, whatever --stderr says for oxrok.
            if [ -n "$differs" ] && [ $t = a ]; then
                which_case=$which; which=stdout; to_cmp $t; which=$which_case
            else
                to_cmp $t
            fi
            # The version line goes even with --keep-header, so goldens
            # do not change with the tools' versions.
            sed -E '1{/^(libsigrok|sigrok-cli|oxrok) /d;}' "$TMP/$t.cmp" >"$TMP/$t.n"
            mv "$TMP/$t.n" "$TMP/$t.cmp"
            # A hung driver repeats its message as often as time allows.
            if [ $hangs = 1 ]; then uniq "$TMP/$t.cmp" >"$TMP/$t.n" && mv "$TMP/$t.n" "$TMP/$t.cmp"; fi
            if [ "$v" != 0 ]; then
                why="$why; violations under $tname: $(grep -m1 '^!' "$TMP/$t.tx")"
            fi
            # Full or oracle, an empty output is a case that never got to
            # the device, unless --no-output asks for it.
            # (Under --oracle-differs an empty sigrok-cli output is what
            # the .oracle golden holds, and oxrok's must differ from it.)
            if { [ -n "$bug" ] || [ -n "$differs" ]; } && [ $t = a ]; then continue; fi
            if [ $no_output = 0 ] && ! [ -s "$TMP/$t.cmp" ]; then why="$why; no output from $tname"; fi
            if [ $no_output = 1 ] && [ -s "$TMP/$t.cmp" ]; then why="$why; output from $tname where none was expected"; fi
        done
        if [ $no_oracle = 1 ]; then
            [ $record = 1 ] && [ -z "$bug" ] && emu_record "$@"
            emu_no_oracle "$@"
            return
        fi
        if [ -n "$bug" ]; then
            emu_oracle_bug "$@"
            return
        fi
        if [ -n "$differs" ]; then
            emu_oracle_differs "$@"
            return
        fi
        [ $record = 1 ] && emu_record "$@"
        if [ $mode = full ]; then
            cmp -s "$TMP/a.cmp" "$TMP/b.cmp" || why="$why; outputs differ"
            cmp -s "$TMP/a.tx" "$TMP/b.tx" || why="$why; transactions differ"
        fi
        golden=$EMU_GOLDEN/$EMU_MODEL/$slug
        blessed=""
        if [ "$EMU_BLESS" = 1 ]; then
            mkdir -p "$EMU_GOLDEN/$EMU_MODEL"
            cp "$TMP/a.cmp" "$golden.out"; cp "$TMP/a.tx" "$golden.tx"; rm -f "$golden.oracle"
            blessed=" (golden written)"
        elif [ -f "$golden.out" ] && [ -f "$golden.tx" ]; then
            for t in $tools; do
                cmp -s "$golden.out" "$TMP/$t.cmp" || why="$why; $(emu_tname $t) output differs from $slug.out"
                cmp -s "$golden.tx" "$TMP/$t.tx" || why="$why; $(emu_tname $t) transactions differ from $slug.tx"
            done
        elif [ $mode = oracle ]; then
            why="$why; no golden $golden.out/.tx (EMU_BLESS=1 writes it)"
        fi
        if [ -z "$why" ]; then
            pass=$((pass + 1))
            echo "PASS $name ($label, $(wc -l <"$TMP/a.tx" | tr -d ' ') transactions)$blessed"
        else
            emu_fail "$name ($label):${why#;} [$*]"
            if [ $mode = full ] && ! cmp -s "$TMP/a.cmp" "$TMP/b.cmp"; then
                diff "$TMP/a.cmp" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
            elif [ $mode = full ] && ! cmp -s "$TMP/a.tx" "$TMP/b.tx"; then
                diff "$TMP/a.tx" "$TMP/b.tx" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.out" ] && ! cmp -s "$golden.out" "$TMP/a.cmp"; then
                diff "$golden.out" "$TMP/a.cmp" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.tx" ] && ! cmp -s "$golden.tx" "$TMP/a.tx"; then
                diff "$golden.tx" "$TMP/a.tx" | head -${DIFF_LINES:-6}
            fi
        fi
    }

    # emu_case runs the case through emu_case_once, and once more when it
    # failed after the kernel dropped the device: vhci_hcd can send a URB's
    # CMD_UNLINK ahead of its CMD_SUBMIT, vusb before 0.2.2 answered the unlink as
    # if the URB were done and then the submit as well, and vhci_hcd, given
    # back a URB it no longer has, closes the connection ("cannot find a urb
    # of seqnum" in its log; docs/ROADMAP.md, "Harness and CI"). The device
    # is then gone for the rest of the session, and every case after that
    # one would fail ("could not put the tty back" in a CDC model). Only
    # with a new such line since the session started: a device that leaves
    # in an unplug case can be oxrok's or the model's doing. The session
    # starts again (emu_restart) and the case runs again in full, from its
    # first tool; the second run's result is the case's, so a case that
    # fails for itself fails as before. The first run's lines are shown,
    # prefixed, then a RETRY line that says why, and on GitHub a warning.
    # At most EMU_RACE_RETRIES (default 3) cases of a session run twice.
    emu_case() {
        if [ "$EMU_DRY" = 1 ]; then emu_case_once "$@"; return; fi
        # After a restart, the lost attach's nodes and address in the
        # arguments (a scenario reads them once, in variables) are the
        # device's now.
        if [ -s "$TMP/lost" ]; then
            emu_retarget_rules
            if [ -s "$TMP/case.sed" ]; then
                ecr_args=""
                for ecr_a in "$@"; do
                    ecr_a=$(printf '%s\n' "$ecr_a" | sed -E -f "$TMP/case.sed")
                    ecr_args="$ecr_args '$(printf '%s' "$ecr_a" | sed "s/'/'\\\\''/g")'"
                done
                eval "set -- $ecr_args"
            fi
        fi
        ecr_fail=$fail; ecr_pass=$pass; ecr_skipped=$skipped; ecr_slugs=$emu_slugs
        ecr_bless="$bless_new $bless_changed $bless_same $bless_failed $bless_fix_new $bless_fix_changed"
        ecr_attach="$EMU_TTY $EMU_HIDRAW $EMU_USBTMC $EMU_USBFS $EMU_USB $EMU_PARPORT_NAME"
        emu_case_once "$@" >"$TMP/case.out"
        ecr_race=""
        if [ "$fail" != "$ecr_fail" ] && [ "$emu_retrying" = 0 ] && [ "$emu_race_retries" -lt "${EMU_RACE_RETRIES:-3}" ]; then
            ecr_race=$(emu_race_line)
            [ "$ecr_race" != "$EMU_RACE_SEEN" ] || ecr_race=""
        fi
        if [ -z "$ecr_race" ]; then
            cat "$TMP/case.out"
            return
        fi
        sed 's/^/  first run: /' "$TMP/case.out"
        ecr_name=$1
        echo "RETRY $ecr_name: the kernel dropped the device ($ecr_race), vusb's CMD_UNLINK race; the session starts again and the case runs once more"
        [ -z "${GITHUB_ACTIONS:-}" ] || echo "::warning title=emulator case run twice::$EMU_MODEL: $ecr_name: the kernel dropped the device ($ecr_race), vusb's CMD_UNLINK race; the case ran again in a new session"
        emu_race_retries=$((emu_race_retries + 1))
        emu_race_total=$((emu_race_total + 1))
        fail=$ecr_fail; pass=$ecr_pass; skipped=$ecr_skipped
        read -r bless_new bless_changed bless_same bless_failed bless_fix_new bless_fix_changed <<BLESS
$ecr_bless
BLESS
        # The attach the case started with, and the one it lost (a replug
        # in the case moves it).
        for ecr_v in "$ecr_attach" "$EMU_TTY $EMU_HIDRAW $EMU_USBTMC $EMU_USBFS $EMU_USB $EMU_PARPORT_NAME"; do
            # shellcheck disable=SC2086
            printf '%s\n' $ecr_v >>"$TMP/lost"
        done
        if ! emu_restart; then
            emu_fail "$ecr_name: the session did not start again after the kernel dropped the device"
            return
        fi
        emu_slugs=$ecr_slugs
        emu_retrying=1
        emu_case "$@"
        emu_retrying=0
    }
    # The rules of $TMP/case.sed that make each node or address of a lost
    # attach ($TMP/lost) the one of that kind the device has now, where
    # they differ: one the device has again is left alone.
    emu_retarget_rules() {
        : >"$TMP/case.sed"
        sort -u "$TMP/lost" | while IFS= read -r err_old; do
            case "$err_old" in
                /dev/tty*) err_new=$EMU_TTY; err_pre="" ;;
                /dev/hidraw*) err_new=$EMU_HIDRAW; err_pre="" ;;
                /dev/usbtmc*) err_new=$EMU_USBTMC; err_pre="" ;;
                /dev/bus/usb/*) err_new=$EMU_USBFS; err_pre="" ;;
                parport*) err_new=$EMU_PARPORT_NAME; err_pre="" ;;
                # An address, in conn=BUS.ADDR or conn=usbtmc/BUS.ADDR.
                [0-9]*.[0-9]*) err_new=$EMU_USB; err_pre="(conn=(usbtmc/)?)" ;;
                *) continue ;;
            esac
            [ -n "$err_new" ] && [ "$err_old" != "$err_new" ] || continue
            err_re=$(echo "$err_old" | sed 's/[.]/\\./g')
            if [ -n "$err_pre" ]; then
                printf 's#%s%s([^0-9]|$)#\\1%s\\3#g\n' "$err_pre" "$err_re" "$err_new"
            else
                printf 's#%s([^0-9]|$)#%s\\1#g\n' "$err_re" "$err_new"
            fi
        done >"$TMP/case.sed"
    }

    # emu_case --record: oxrok's recording of the case (each session it
    # opened, in order), the attach's node names made generic, the bus
    # and address dropped from a USB device line and the timed out reads
    # from a HID recording (their number depends on the pace of the run;
    # a HID replay answers a timeout wherever the recording has no read
    # next), with the case name and one `# arg:` line per argument; and
    # oxrok's stdout, node names made generic and the version line
    # dropped (tests/emu_replay.rs drops it from the replay's alike).
    # Written under EMU_BLESS=1, else compared.
    emu_record() {
        if [ $mode != full ] || [ -n "$event" ] || [ $which != stdout ] || [ $expect = 1 ]; then
            why="$why; --record takes a full case that succeeds, without events or --stderr"
            return
        fi
        rec=""
        for k in usb hid; do
            if [ -s "$TMP/rec.$k" ]; then rec=$TMP/rec.$k; break; fi
        done
        if [ -z "$rec" ]; then why="$why; oxrok recorded no USB or HID session"; return; fi
        {
            sed -n 1p "$rec"
            echo "# emu $EMU_MODEL: $name"
            [ -z "$ofails" ] || echo "# fails: $ofails"
            for a in "$@"; do printf '# arg: %s\n' "$a"; done | sed -E -f "$TMP/emu.sed"
            sed -E -f "$TMP/emu.sed" "$rec" | sed -E '1d; /^device /s/ bus=[0-9]+ addr=[0-9]+//' |
                if [ "$rec" = "$TMP/rec.hid" ]; then sed -E '/^read [0-9]+ -> -$/d'; else cat; fi
        } >"$TMP/rec.txt"
        sed -E '1{/^oxrok /d;}' "$TMP/b.out" >"$TMP/rec.out"
        fix=$EMU_FIXTURES/$(echo "$driver" | tr - _)/emu-$slug
        if [ "$EMU_BLESS" = 1 ] && [ $no_oracle = 0 ]; then
            mkdir -p "$(dirname "$fix")"
            cp "$TMP/rec.txt" "$fix.txt"; cp "$TMP/rec.out" "$fix.out"
        elif [ "$EMU_BLESS" != 0 ] && [ $no_oracle = 1 ]; then
            # An oxrok bless: emu_no_oracle writes the fixture with the
            # goldens, once the case's checks have passed. Under
            # EMU_BLESS=missing each file there is is compared here.
            rec_fix=$fix
            if [ "$EMU_BLESS" = missing ]; then
                if [ -f "$fix.txt" ] && ! cmp -s "$fix.txt" "$TMP/rec.txt"; then
                    why="$why; the recording differs from $(basename "$fix").txt"
                    diff "$fix.txt" "$TMP/rec.txt" | head -${DIFF_LINES:-6}
                fi
                if [ -f "$fix.out" ] && ! cmp -s "$fix.out" "$TMP/rec.out"; then
                    why="$why; oxrok output differs from $(basename "$fix").out"
                fi
            fi
        elif [ -f "$fix.txt" ] && [ -f "$fix.out" ]; then
            if ! cmp -s "$fix.txt" "$TMP/rec.txt"; then
                why="$why; the recording differs from $(basename "$fix").txt"
                diff "$fix.txt" "$TMP/rec.txt" | head -${DIFF_LINES:-6}
            fi
            cmp -s "$fix.out" "$TMP/rec.out" || why="$why; oxrok output differs from $(basename "$fix").out"
        else
            why="$why; no fixture $fix.txt/.out (EMU_BLESS=1 records it)"
        fi
    }

    # emu_bless_write all|absent SRC DST...: an oxrok bless of each
    # file DST from SRC, every one that is absent or differs (all) or
    # only the absent ones; counts them in bw_new and bw_changed.
    emu_bless_write() {
        bw_mode=$1; shift
        while [ $# -ge 2 ]; do
            # A write that fails fails the case (why), which the bless
            # then counts as not written, rather than as a new golden.
            if [ ! -f "$2" ]; then
                if mkdir -p "$(dirname "$2")" && cp "$1" "$2"; then
                    bw_new=$((bw_new + 1))
                else
                    why="$why; could not write $2"
                fi
            elif [ "$bw_mode" = all ] && ! cmp -s "$1" "$2"; then
                if cp "$1" "$2"; then
                    bw_changed=$((bw_changed + 1))
                else
                    why="$why; could not write $2"
                fi
            fi
            shift 2
        done
    }

    # The end of a full emu_case without --oracle, --oracle-bug and
    # --oracle-differs ones too: oxrok against the .out and .tx goldens.
    # Only when every other check of the case passed (why is empty),
    # EMU_BLESS=1 first writes each golden and --record fixture file that
    # is absent or differs; EMU_BLESS=missing compares each file there is
    # and then, if all of them matched, writes the absent ones. The
    # .oracle golden is never written.
    emu_no_oracle() {
        golden=$EMU_GOLDEN/$EMU_MODEL/$slug
        blessed=""
        g_new=0; g_changed=0; f_new=0; f_changed=0
        if [ "$EMU_BLESS" = 1 ] && [ -z "$why" ]; then
            bw_new=0; bw_changed=0
            emu_bless_write all "$TMP/b.cmp" "$golden.out" "$TMP/b.tx" "$golden.tx"
            g_new=$bw_new; g_changed=$bw_changed
            if [ -n "$rec_fix" ]; then
                bw_new=0; bw_changed=0
                emu_bless_write all "$TMP/rec.txt" "$rec_fix.txt" "$TMP/rec.out" "$rec_fix.out"
                f_new=$bw_new; f_changed=$bw_changed
            fi
        fi
        if [ -f "$golden.out" ]; then
            cmp -s "$golden.out" "$TMP/b.cmp" || why="$why; oxrok output differs from $slug.out"
        fi
        if [ -f "$golden.tx" ]; then
            cmp -s "$golden.tx" "$TMP/b.tx" || why="$why; oxrok transactions differ from $slug.tx"
        fi
        if { [ ! -f "$golden.out" ] || [ ! -f "$golden.tx" ]; } && [ "$EMU_BLESS" != missing ]; then
            why="$why; no golden $golden.out/.tx to hold oxrok to"
        fi
        if [ "$EMU_BLESS" = missing ] && [ -z "$why" ]; then
            bw_new=0; bw_changed=0
            emu_bless_write absent "$TMP/b.cmp" "$golden.out" "$TMP/b.tx" "$golden.tx"
            g_new=$bw_new
            if [ -n "$rec_fix" ]; then
                bw_new=0; bw_changed=0
                emu_bless_write absent "$TMP/rec.txt" "$rec_fix.txt" "$TMP/rec.out" "$rec_fix.out"
                f_new=$bw_new
            fi
        fi
        if [ "$EMU_BLESS" != 0 ]; then
            if [ -n "$why" ]; then
                bless_failed=$((bless_failed + 1))
            elif [ $g_changed != 0 ]; then
                bless_changed=$((bless_changed + 1)); blessed=" (golden changed)"
            elif [ $g_new != 0 ]; then
                bless_new=$((bless_new + 1)); blessed=" (golden written)"
            else
                bless_same=$((bless_same + 1))
            fi
            if [ $f_changed != 0 ]; then
                bless_fix_changed=$((bless_fix_changed + 1))
            elif [ $f_new != 0 ]; then
                bless_fix_new=$((bless_fix_new + 1))
            fi
        fi
        if [ -z "$why" ]; then
            pass=$((pass + 1))
            echo "PASS $name (full, oxrok only: no oracle; $(wc -l <"$TMP/b.tx" | tr -d ' ') transactions)$blessed"
        else
            emu_fail "$name (full, no oracle):${why#;} [$*]"
            if [ -f "$golden.out" ] && ! cmp -s "$golden.out" "$TMP/b.cmp"; then
                diff "$golden.out" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.tx" ] && ! cmp -s "$golden.tx" "$TMP/b.tx"; then
                diff "$golden.tx" "$TMP/b.tx" | head -${DIFF_LINES:-6}
            fi
        fi
    }

    # The end of an emu_case --oracle-bug: oxrok against the .out and .tx
    # goldens, sigrok-cli's failure against the .oracle golden.
    emu_oracle_bug() {
        [ $mode = full ] || why="$why; --oracle-bug needs oxrok's $driver"
        # A sigrok-cli the timeout stopped may have been in the middle
        # of a line (libsigrok writes its "sr: " first): a last line
        # without its newline, or that prefix alone, is not part of what
        # it failed with. The libusb line of a retried open of a
        # renumerated device comes at random (docs/USB.md).
        case $a_st in
            124 | 137)
                [ -z "$(tail -c 1 "$TMP/a.err")" ] || sed -i '$d' "$TMP/a.err"
                sed -i -E '${/^sr: *$/d;}' "$TMP/a.err" ;;
        esac
        sed -i '/LIBUSB_ERROR_ACCESS/d' "$TMP/a.err"
        # A crash: whether timeout(1) says "dumped core" depends on the
        # host's core pattern and limit. libsigrok may have written its
        # "sr: " first. The exit status has shown it failed.
        sed -i -E '/timeout: the monitored command dumped core$/d; ${/^sr: *$/d;}' "$TMP/a.err"
        # glibc's words for a heap check that aborts depend on its version and on the
        # heap's layout, not on the driver: one line says one happened.
        sed -i -E 's/^(double free or corruption|free\(\): |malloc\(\): |malloc_consolidate\(\): |corrupted |munmap_chunk\(\): |realloc\(\): ).*$/glibc: a heap check failed/' "$TMP/a.err"
        # The core's line on a refused start, for a driver whose connection
        # id is the address that changes with each attach (greatfet).
        sed -i -E 's|( device (usbtmc/)?)[0-9]+\.[0-9]+( acquisition\.)$|\1BUS.ADDR\3|' "$TMP/a.err"
        # The core's line after it, on a driver that removes a source it never
        # added, holds a pointer.
        sed -i -E 's/(non-existing event source) 0x[0-9a-f]+/\1 ADDR/' "$TMP/a.err"
        golden=$EMU_GOLDEN/$EMU_MODEL/$slug
        blessed=""
        if [ "$EMU_BLESS" = 1 ]; then
            mkdir -p "$EMU_GOLDEN/$EMU_MODEL"
            cp "$TMP/b.cmp" "$golden.out"; cp "$TMP/b.tx" "$golden.tx"; uniq "$TMP/a.err" >"$golden.oracle"
            blessed=" (golden written)"
        elif [ -f "$golden.out" ] && [ -f "$golden.tx" ] && [ -f "$golden.oracle" ]; then
            cmp -s "$golden.out" "$TMP/b.cmp" || why="$why; oxrok output differs from $slug.out"
            cmp -s "$golden.tx" "$TMP/b.tx" || why="$why; oxrok transactions differ from $slug.tx"
            uniq "$TMP/a.err" >"$TMP/a.uniq"
            cmp -s "$golden.oracle" "$TMP/a.uniq" || why="$why; sigrok-cli fails otherwise than $slug.oracle"
        else
            why="$why; no golden $golden.out/.tx/.oracle (EMU_BLESS=1 writes it)"
        fi
        if [ -z "$why" ]; then
            pass=$((pass + 1))
            echo "PASS $name (oxrok only, sigrok-cli fails: $bug; $(wc -l <"$TMP/b.tx" | tr -d ' ') transactions)$blessed"
        else
            emu_fail "$name (oracle bug):${why#;} [$*]"
            if [ -f "$golden.oracle" ] && ! cmp -s "$golden.oracle" "$TMP/a.uniq"; then
                diff "$golden.oracle" "$TMP/a.uniq" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.out" ] && ! cmp -s "$golden.out" "$TMP/b.cmp"; then
                diff "$golden.out" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.tx" ] && ! cmp -s "$golden.tx" "$TMP/b.tx"; then
                diff "$golden.tx" "$TMP/b.tx" | head -${DIFF_LINES:-6}
            fi
        fi
    }

    # The end of an emu_case --oracle-differs: oxrok against the .out and
    # .tx goldens, sigrok-cli's output against the .oracle golden, and
    # the two tools must still differ.
    emu_oracle_differs() {
        if cmp -s "$TMP/a.cmp" "$TMP/b.cmp" && cmp -s "$TMP/a.tx" "$TMP/b.tx"; then
            why="$why; sigrok-cli now matches oxrok (oracle fixed? $differs): make it an ordinary case"
        fi
        golden=$EMU_GOLDEN/$EMU_MODEL/$slug
        blessed=""
        if [ "$EMU_BLESS" = 1 ]; then
            mkdir -p "$EMU_GOLDEN/$EMU_MODEL"
            cp "$TMP/b.cmp" "$golden.out"; cp "$TMP/b.tx" "$golden.tx"; cp "$TMP/a.cmp" "$golden.oracle"
            blessed=" (golden written)"
        elif [ -f "$golden.out" ] && [ -f "$golden.tx" ] && [ -f "$golden.oracle" ]; then
            cmp -s "$golden.out" "$TMP/b.cmp" || why="$why; oxrok output differs from $slug.out"
            cmp -s "$golden.tx" "$TMP/b.tx" || why="$why; oxrok transactions differ from $slug.tx"
            cmp -s "$golden.oracle" "$TMP/a.cmp" || why="$why; sigrok-cli output differs from $slug.oracle"
        else
            why="$why; no golden $golden.out/.tx/.oracle (EMU_BLESS=1 writes it)"
        fi
        if [ -z "$why" ]; then
            pass=$((pass + 1))
            echo "PASS $name (oxrok pinned, sigrok-cli differs: $differs; $(wc -l <"$TMP/b.tx" | tr -d ' ') transactions)$blessed"
        else
            emu_fail "$name (oracle differs):${why#;} [$*]"
            if [ -f "$golden.oracle" ] && ! cmp -s "$golden.oracle" "$TMP/a.cmp"; then
                diff "$golden.oracle" "$TMP/a.cmp" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.out" ] && ! cmp -s "$golden.out" "$TMP/b.cmp"; then
                diff "$golden.out" "$TMP/b.cmp" | head -${DIFF_LINES:-6}
            elif [ -f "$golden.tx" ] && ! cmp -s "$golden.tx" "$TMP/b.tx"; then
                diff "$golden.tx" "$TMP/b.tx" | head -${DIFF_LINES:-6}
            fi
        fi
    }

    # One model: lock, clean up, attach, cases, detach, unlock.
    # Violations no case reported: during the attach or the detach, or
    # logged after a case had read its section.
    emu_outside_violations() {
        total=$(grep -c '^!' "$EMULOG/$EMU_MODEL.log")
        n=$((total - emu_case_v))
        if [ "$n" != 0 ]; then
            emu_fail "$EMU_MODEL session: $n violations outside what the cases checked"
            awk '/^# section / { s = substr($0, 11) } /^!/ { print "  [" s "] " $0 }' "$EMULOG/$EMU_MODEL.log" | head -5
        fi
    }
    emu_session() {
        [ -e "$EMU_LOCK" ] || (umask 0; : >>"$EMU_LOCK")
        if ! exec 8<"$EMU_LOCK"; then emu_fail "$EMU_MODEL: cannot open $EMU_LOCK"; return; fi
        if ! flock -n 8; then
            echo "waiting for $EMU_LOCK (another emulator session)"
            if ! flock -w "$EMU_LOCK_WAIT" 8; then
                exec 8<&-
                emu_fail "$EMU_MODEL: $EMU_LOCK still held after $EMU_LOCK_WAIT s"; return
            fi
        fi
        # Under the lock: a scenario keeps its own form of a stand-in in this
        # directory, which every run on the host shares (sysclk-sla5032's has its
        # sync word), and a run just starting must not write over it.
        if ! sh "$TOOLS/emu-firmware.sh" "$EMU_FIRMWARE_DIR" >"$TMP/fw.out" 2>&1; then
            emu_fail "firmware stand-ins"; cat "$TMP/fw.out"
        fi
        # A run that crashed may have left its device attached.
        sudo -n "$EMU" cleanup --locked || echo "emulator cleanup failed; carrying on with a free port"
        if [ $gcov = 1 ]; then
            emu_gcov zero || emu_fail "$EMU_MODEL: emu-gcov.sh zero failed"
        fi
        emu_slugs=""
        emu_case_v=0
        emu_race_retries=0
        emu_retrying=0
        : >"$TMP/lost"
        bless_new=0; bless_changed=0; bless_same=0; bless_failed=0; bless_fix_new=0; bless_fix_changed=0; bless_removed=0
        if emu_start; then
            emu_cases
            emu_stop
            st=$?
            [ $st = 0 ] || [ $st = 2 ] || emu_fail "$EMU_MODEL session: the emulator exited with $st"
            emu_outside_violations
        else
            emu_fail "$EMU_MODEL: the emulator did not start"
            emu_stop >/dev/null 2>&1
        fi
        if [ $gcov = 1 ]; then
            if emu_gcov report >"$TMP/gcov.txt"; then
                if [ -z "$filter" ]; then
                    mkdir -p "$EMU_GOLDEN/$EMU_MODEL"
                    cp "$TMP/gcov.txt" "$EMU_GOLDEN/$EMU_MODEL/gcov.txt"
                    echo "gcov: $EMU_GOLDEN/$EMU_MODEL/gcov.txt: $(grep '^  total' "$TMP/gcov.txt" | tr -s ' ' | tr '\n' ';')"
                else
                    # A subset of the cases says nothing about the whole.
                    cat "$TMP/gcov.txt"
                fi
            else
                emu_fail "$EMU_MODEL: emu-gcov.sh report failed; gcov.txt left as it was"
            fi
        fi
        exec 8<&-
        # Goldens no case wrote, after a full run of the model.
        if [ -z "$filter" ] && [ -d "$EMU_GOLDEN/$EMU_MODEL" ]; then
            for g in "$EMU_GOLDEN/$EMU_MODEL"/*.out; do
                [ -f "$g" ] || continue
                slug=$(basename "$g" .out)
                case " $emu_slugs " in *" $slug "*) continue ;; esac
                if [ "$EMU_BLESS" = 1 ]; then
                    rm -f "$g" "${g%.out}.tx" "${g%.out}.oracle"; echo "removed golden $slug of $EMU_MODEL: no case has it"
                    bless_removed=$((bless_removed + 1))
                else
                    echo "note: golden $slug of $EMU_MODEL belongs to no case (EMU_BLESS=1 removes it)"
                fi
            done
        fi
        if [ $no_oracle = 1 ] && [ "$EMU_BLESS" != 0 ]; then
            line="bless $EMU_MODEL: $bless_new new, $bless_changed changed, $bless_same unchanged, $bless_failed not written (case failed)"
            [ $((bless_fix_new + bless_fix_changed)) = 0 ] || line="$line; --record fixtures: $bless_fix_new new, $bless_fix_changed changed"
            [ $bless_removed = 0 ] || line="$line; $bless_removed removed (no case has them)"
            echo "$line"
            bless_lines="$bless_lines$line
"
        fi
    }

    # emu_gcov zero|report: tools/emu-gcov.sh on each of the model's
    # libsigrok driver directories, then on the shared sources it names
    # (EMU_GCOV_SHARED); fails when one of them fails.
    emu_gcov() {
        gst=0
        for d in ${EMU_GCOV:-$EMU_DRIVER}; do sh "$TOOLS/emu-gcov.sh" "$d" "$1" || gst=1; done
        if [ -n "$EMU_GCOV_SHARED" ]; then
            # shellcheck disable=SC2086
            sh "$TOOLS/emu-gcov.sh" --shared "$1" $EMU_GCOV_SHARED || gst=1
        fi
        return $gst
    }

    # What the session of a model took, the wait for EMU_LOCK included,
    # and how many failures it added.
    emu_session_timed() {
        emu_t0=$(date +%s); emu_fail0=$fail
        emu_session
        emu_secs=$(($(date +%s) - emu_t0))
        echo "time $EMU_MODEL: $emu_secs s, $((fail - emu_fail0)) failed"
        [ -z "${EMU_TIMES:-}" ] || echo "$EMU_MODEL $emu_secs $((fail - emu_fail0))" >>"$EMU_TIMES"
    }

    # A model whose scenario can't run here, by name: on standard output, and on
    # GitHub as a warning and in the step summary, as the vhci-hcd probe does.
    emu_skip_model() {
        skipped_models=$((skipped_models + 1))
        echo "SKIP $EMU_MODEL: $1"
        if [ -n "${GITHUB_ACTIONS:-}" ]; then
            echo "::warning title=emulator model skipped::$EMU_MODEL: $1"
        fi
        if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
            echo "skipped: emulator model $EMU_MODEL: $1" >>"$GITHUB_STEP_SUMMARY"
        fi
    }
    found=""
    for f in "$TOOLS"/emu/*.sh; do
        [ -f "$f" ] || continue
        EMU_MODEL=""; EMU_OPTIONS=""; EMU_DRIVER=""; EMU_GCOV=""; EMU_GCOV_SHARED=""; EMU_FULL=""; EMU_TX_FOLD=""; EMU_CDC=""; EMU_TMC=""; EMU_TCP=""; EMU_TCP_PORT=""; EMU_BLE=""; EMU_ORACLE_USB_FLOOR_MS=""; EMU_SYSFS=""; EMU_WRAP=""; EMU_STANDIN=""; unset EMU_STANDIN_OPTIONS
        EMU_ORACLE_PPCLAIM_SETTLE_MS=""; EMU_PARPORT=""; EMU_PARPORT_NAME=""
        emu_cases() { emu_fail "$f: no emu_cases function"; }
        emu_conns() { :; }
        emu_attached() { :; }
        emu_detaching() { :; }
        EMU_KEEP_BOUND=""; EMU_SKIP=""; EMU_ATTACH_FAILED=0
        . "$f"
        [ -n "$EMU_MODEL" ] || { emu_fail "$f: no EMU_MODEL"; continue; }
        if [ -n "$emu_models" ]; then
            case " $emu_models " in *" $EMU_MODEL "*) ;; *) continue ;; esac
        fi
        found="$found $EMU_MODEL"
        if [ -n "$EMU_SKIP" ]; then
            emu_skip_model "$EMU_SKIP"
            continue
        fi
        # Without --oracle: a model without a full case is not attached; its
        # cases are counted by running the scenario with emu_case and
        # emu_cmd doing nothing else (in a subshell, no device named).
        if [ $no_oracle = 0 ]; then
            # An --oracle run drops --no-oracle-only cases: a model with no other
            # says so by name rather than passing with nothing run.
            noo=$(
                set +u
                EMU_DRY=1; emu_dry_full=0; emu_dry_oracle=0; emu_dry_noo=0; emu_slugs=""
                EMU_PORT=""; EMU_BUSID=""; EMU_USB=""; EMU_USBFS=""; EMU_NODES=""
                EMU_HIDRAW=""; EMU_TTY=""; EMU_USBTMC=""
                emu_cases >/dev/null 2>&1 8<&-
                echo "$((emu_dry_full + emu_dry_oracle)) $emu_dry_noo"
            )
            if [ "${noo%% *}" = 0 ] && [ "${noo#* }" != 0 ]; then
                skipped=$((skipped + ${noo#* }))
                emu_skip_model "all ${noo#* } cases are --no-oracle-only: run it without --oracle"
                continue
            fi
        fi
        if [ $no_oracle = 1 ]; then
            dry=$(
                set +u
                EMU_DRY=1; emu_dry_full=0; emu_dry_oracle=0; emu_dry_noo=0; emu_slugs=""
                EMU_PORT=""; EMU_BUSID=""; EMU_USB=""; EMU_USBFS=""; EMU_NODES=""
                EMU_HIDRAW=""; EMU_TTY=""; EMU_USBTMC=""; EMU_PARPORT_NAME=parport0
                emu_cases >/dev/null 2>&1 8<&-
                echo "$emu_dry_full $emu_dry_oracle"
            )
            case "$dry" in
                [0-9]*" "[0-9]*) ;;
                *) emu_fail "$EMU_MODEL: counting its cases failed ('$dry'); running its session"; dry="1 0" ;;
            esac
            if [ "${dry%% *}" = 0 ]; then
                skipped=$((skipped + ${dry#* }))
                echo "SKIP $EMU_MODEL: ${dry#* } oracle-only cases (oxrok has no ${EMU_DRIVER%% *} driver)"
                continue
            fi
        fi
        emu_session_timed
    done
    for m in $emu_models; do
        case " $found " in *" $m "*) ;; *) emu_fail "--emu-model $m: no tools/emu/*.sh sets EMU_MODEL=$m" ;; esac
    done
fi

if [ $no_oracle = 1 ]; then
    # Nothing compared is no evidence: a run that skipped every case fails.
    # A model skipped by name (EMU_SKIP) has said why, on GitHub too.
    [ $((pass + fail)) != 0 ] || [ $skipped_models != 0 ] || emu_fail "no case ran ($skipped skipped)"
    by_name=""
    [ $skipped_models = 0 ] || by_name=", $skipped_models models skipped by name"
    # The bless lines of several models again, together, after the cases' output.
    [ "$(printf '%s' "$bless_lines" | grep -c '^bless ')" -lt 2 ] || printf '%s' "$bless_lines"
    echo "$pass passed, $fail failed: $((pass + fail)) ran, $skipped skipped (oracle-only, run with --oracle)$by_name"
elif [ $skipped != 0 ] || [ $skipped_models != 0 ]; then
    echo "$pass passed, $fail failed, $skipped skipped"
else
    echo "$pass passed, $fail failed"
fi
if [ $emu_race_total != 0 ]; then
    echo "$emu_race_total cases ran twice after the kernel dropped the device (RETRY lines)"
    [ -z "${GITHUB_STEP_SUMMARY:-}" ] \
        || echo "emulator: $emu_race_total cases ran twice after the kernel dropped the device (vusb's CMD_UNLINK race; RETRY lines in the log)" >>"$GITHUB_STEP_SUMMARY"
fi
[ $fail = 0 ]
