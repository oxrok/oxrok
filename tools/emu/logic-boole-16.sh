# The Near Field Supply Logic Boole 16 (emu/src/models/logic-boole-16.rs):
# an FX3 that takes its firmware and comes back as 04b4:00f1, an FPGA that
# takes its design through the firmware, registers behind two vendor
# requests, and a stream of run-length words. Sourced by tools/diffcli.sh
# --emu; see docs/USB.md, "Writing a device model".
#
# The C driver is not sigrok's: it is the one the board's maker wrote,
# which the oracle carries (oxrok/libsigrok, src/hardware/logic-boole-16;
# tools/oracle-build.sh builds it).
#
# The emulator attaches at high speed, so every case is the board on a
# USB 2 port, with packets of 512 bytes.
#
# Run on 2026-12-30 (Linux 7.3.10, vhci-hcd) against the oracle's C
# driver (oxrok/libsigrok 95003926): 127 of the 128 cases run under both
# tools with the same output and transactions; one is --oracle-differs
# (a slow samplerate, whose divider the C driver works out twice) and
# none --oracle-bug. Three are --oxrok-fails (a request or a read that
# fails in a capture, and an unplug: the C driver ends such a capture as
# any other), and three trigger refusals drop two reads of sigrok-cli's
# with --tx-filter (T below). gcov of the C driver: 92.6%, 883 of 954
# lines (tests/emu/logic-boole-16/gcov.txt); docs/DEVICES.md names what
# is not reached and why. Two of the cases are recorded for
# tests/emu_replay.rs, both on a board with its firmware and its design,
# so that no renumeration is replayed.
EMU_MODEL=logic-boole-16
EMU_DRIVER=logic-boole-16
# oxrok has the driver: its cases must run full.
EMU_FULL=logic-boole-16
EMU_GCOV_SHARED="src/usb.c"

# The two stand-ins. The driver checks both files, so the plain ones of
# tools/emu-firmware.sh would not load: the firmware is an FX3 image
# (CY, two flag bytes, a section for the RAM at 0x40003000 and one for
# the TCM at 0x100, the entry, the sum of the data words), and the
# bitstream has the sync word AA 99 55 66 within its first 256 bytes.
# Their contents are SHA-256 blocks of the file's name, fx3_image() and
# bitstream() of the model, which holds an upload to them byte for byte.
# lb16_standin firmware [sum|short|header|nosum|outside|notcy|notram|missing] and
# lb16_standin gateware [nosync|other|missing] write a broken one
# instead; the cases that use one write the good one back after them.
lb16_standin() {
    python3 -I - "$SIGROK_FIRMWARE_DIR" "$1" "${2:-good}" <<'PY'
import hashlib, os, struct, sys
dirname, which, how = sys.argv[1:4]
def blocks(name, size):
    return b"".join(hashlib.sha256(f"{name}:{i}".encode()).digest()
                    for i in range((size + 31) // 32))[:size]
if which == "firmware":
    name = "logic-boole-16-firmware.img"
    payload = blocks(name, 10000 + 256)
    sections = [(0x40003000, payload[:10000]), (0x100, payload[10000:])]
    if how == "outside":
        sections[1] = (0x3ffc, sections[1][1])
    out = {"notcy": b"XY\x1c\xb0", "notram": b"CY\x1d\xb0"}.get(how, b"CY\x1c\xb0")
    total = 0
    for address, data in sections:
        out += struct.pack("<II", len(data) // 4, address) + data
        total += sum(struct.unpack(f"<{len(data) // 4}I", data))
    if how == "sum":
        total += 1
    out += struct.pack("<III", 0, 0x40003000, total & 0xffffffff)
    if how == "short":
        out = out[:5000]
    elif how == "header":
        out = out[:8]
    elif how == "nosum":
        out = out[:-4]
else:
    name = "logic-boole-16-gateware.bin"
    sync = b"\x00\x00\x00\x00" if how == "nosync" else b"\xaa\x99\x55\x66"
    out = b"\xff" * 16 + sync + blocks(name, 20000 - 20)
    if how == "other":
        out = out[:5000] + bytes([out[5000] ^ 1]) + out[5001:]
dest = os.path.join(dirname, name)
if how == "missing":
    if os.path.exists(dest):
        os.remove(dest)
    sys.exit(0)
try:
    with open(dest, "rb") as f:
        if f.read() == out:
            sys.exit(0)
except FileNotFoundError:
    pass
with open(dest + ".tmp", "wb") as f:
    f.write(out)
os.replace(dest + ".tmp", dest)
PY
}

# Claims interface 0 of the attached board through usbfs, as another
# program would, and holds it until lb16_release (at most 120 s, so an
# interrupted run leaves nothing behind). The board must not be
# re-attached meanwhile: the cases between keep its descriptors. A claim
# is no transfer, so the model sees nothing of it.
lb16_hold() {
    [ "$EMU_DRY" = 0 ] || return 0 # diffcli counting cases: no device, nothing to claim
    timeout 120 python3 -I -c '
import fcntl, os, signal, struct, sys
d = "/sys/bus/usb/devices/" + sys.argv[1]
bus, dev = (int(open(d + f).read()) for f in ("/busnum", "/devnum"))
fd = os.open("/dev/bus/usb/%03d/%03d" % (bus, dev), os.O_RDWR)
fcntl.ioctl(fd, 0x8004550f, struct.pack("I", 0))  # USBDEVFS_CLAIMINTERFACE
print("held", flush=True)
signal.pause()
' "$EMU_BUSID" >"$TMP/lb16-hold" 2>&1 &
    HOLDPID=$!
    i=0
    until grep -q '^held$' "$TMP/lb16-hold"; do
        i=$((i + 1))
        if [ $i -gt 100 ] || ! kill -0 $HOLDPID 2>/dev/null; then
            emu_fail "logic-boole-16: could not claim the interface: $(cat "$TMP/lb16-hold")"
            return 1
        fi
        sleep 0.1
    done
}

lb16_release() {
    kill $HOLDPID 2>/dev/null
    wait $HOLDPID 2>/dev/null
    HOLDPID=""
}

emu_cases() {
    P=logic-boole-16
    lb16_standin firmware && lb16_standin gateware \
        || emu_fail "logic-boole-16: could not write the stand-ins"
    # The address, in --scan, --show and --get: the board comes back at
    # another one after the firmware load.
    C='s/conn(=|: )[0-9]+\.[0-9]+/conn\1BUS.ADDR/g'
    # oxrok's log prefix as sigrok-cli's: only the prefix goes.
    N='s/^oxrok: [a-z]+: logic-boole-16: /sr: logic-boole-16: /'
    # The driver's own messages on stderr, without the prefix.
    E="$N; /logic-boole-16: /!d; s/.*logic-boole-16: //"
    # The last stderr line, the tool's own.
    L='$!d'
    # A value the driver refuses: sigrok-cli prints the error's name
    # ("invalid samplerate", "invalid argument"), oxrok says what the
    # value may be. That the set is refused, and of which option, stays.
    A='s/: invalid (samplerate|argument).*$/: invalid./'
    # What a capture is held to: its first lines, the trigger marker and,
    # through --digest, the SHA-256 of the whole output.
    B='1,5b; /^T:/b; d'
    # A start a request's STALL refuses with no message of the driver's:
    # sigrok-cli's last line is its own, oxrok's the error.
    F='$!d; s/^(Failed to start session\.|device error: endpoint stalled)$/start refused/'
    # A trigger the driver cannot take. The C driver finds out as the
    # capture starts, after it has read the status and the registers
    # (lb16_acquisition_start(), protocol.c:870-891, convert_trigger() being
    # the last of them); oxrok before a capture's first request
    # (Device::check_capture, and Trigger::check for the stages). Those two
    # reads, when they end sigrok-cli's transactions, are all that goes:
    # the open before them is compared, and so is anything oxrok would
    # send after it.
    T='$!N; /^ctl_in 40 b0 [^\n]*\nctl_in 40 d1 [^\n]*$/{ $d; }; P; D'
    CH=A0,A1,A2,A3
    S=1000
    R=1M

    # The board as it is plugged in: the FX3's boot loader, an empty FPGA.
    # The scan loads the firmware, the open the design.
    emu_options
    emu_case "scan from the boot loader" --keep-header --filter "$C" -- -d $P --scan
    emu_options
    emu_case "capture from the boot loader" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits

    # The firmware runs, the FPGA is empty: as after another program's
    # scan. Every open of these cases loads the design.
    emu_options flashed=1
    emu_case "scan" --keep-header --filter "$C" -- -d $P --scan
    emu_case "show" --keep-header --filter "$C" -- -d $P --show
    emu_case "show pod A" --keep-header --filter "$C" -- -d $P -g A --show
    emu_case "show pod B" --keep-header --filter "$C" -- -d $P -g B --show
    emu_case "by address" --digest --filter "$B" -- -d $P:conn=$EMU_USB -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "by ids" --digest --filter "$B" -- -d $P:conn=04b4.00f1 -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "another address" --keep-header --no-output -- -d $P:conn=99.99 --scan
    emu_case "another device" --keep-header --no-output -- -d $P:conn=1d6b.0002 --scan

    # The firmware and the design both run: nothing is loaded.
    emu_options flashed=1 fpga=1
    emu_case "default capture" --record --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "all channels" --digest --filter '1,40!d' -- -d $P -c samplerate=$R --samples $S -O hex
    emu_case "one channel" --digest --filter '1,2!d' -- -d $P -C B7 -c samplerate=$R --samples $S -O bits
    for r in 100 1k 500k 1M 25M 40M 100M 200M; do
        emu_case "samplerate $r" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$r --samples $S -O bits
    done
    # A rate the list has not: the nearest that 200 MHz divides into.
    emu_case "samplerate 3M" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=3M --samples $S -O bits
    # A slow rate. config_set() keeps the rate the divider gives, cut to
    # whole hertz (api.c:483-484: 31 Hz asked for, 200 MHz / 6451613, is
    # kept as 30), and lb16_acquisition_start() works the divider out
    # again from what was kept:
    #     rate = lb16_nearest_samplerate(devc->fastest, devc->samplerate,
    #         &divider);
    #     devc->samplerate = rate;            (protocol.c:883-885)
    # so the capture runs at 200 MHz / 6666667 and calls itself 29 Hz, and
    # the next one in the session would be slower again. oxrok keeps the
    # divider of the rate that was asked for.
    emu_case "samplerate 31" --oracle-differs "lb16_acquisition_start() works the divider out again from the rate config_set() cut to whole hertz, protocol.c:883-885: 31 Hz asked for runs at divider 6666666, as 29 Hz" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=31 --samples 64 -O bits
    emu_case "get samplerate after 3M" -- -d $P -c samplerate=3M --get samplerate
    emu_case "samplerate 300M" --expect-fail --stderr --filter "$L; $A" -- -d $P -C A0,B7 -c samplerate=300M --samples $S -O bits
    emu_case "1 sample" -- -d $P -C A0,B7 -c samplerate=$R --samples 1 -O bits
    emu_case "64 samples" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$R --samples 64 -O bits
    # More than a buffer of the FX3, and more than a read.
    emu_case "20k samples" --digest --filter '1~4096!d' -- -d $P -C A0,B7 -c samplerate=$R --samples 20k -O bits
    emu_case "1M samples" --digest --filter '1~65536!d' -- -d $P -C A0,B7 -c samplerate=100M --samples 1M -O bits
    emu_case "time limit" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$R --time 10 -O bits
    emu_case "time and sample limit" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$R --time 10 --samples 100 -O bits

    # Thresholds: for the device both pods, for a pod its own.
    for t in 0.6 1.65 2.5 6.0; do
        emu_case "threshold $t" --digest --filter '1,3!d' -- -d $P -c voltage_threshold=$t-$t:samplerate=$R -C A0,B7 --samples $S -O bits
    done
    emu_case "threshold of pod B" --digest --filter '1,3!d' -- -d $P -g B -c voltage_threshold=2.5-2.5 -C A0,B7 --samples $S -O bits
    emu_case "threshold of two levels" --digest --filter '1,3!d' -- -d $P -c voltage_threshold=1.0-2.0:samplerate=$R -C A0,B7 --samples $S -O bits
    emu_case "threshold 7" --expect-fail --stderr --filter "$E" -- -d $P -c voltage_threshold=7-7 -C A0,B7 --samples $S -O bits
    emu_case "threshold 0.1" --expect-fail --stderr --filter "$E" -- -d $P -c voltage_threshold=0.1-0.1 -C A0,B7 --samples $S -O bits
    emu_case "threshold of high below low" --expect-fail --stderr --filter "$L; $A" -- -d $P -c voltage_threshold=2.0-1.0 -C A0,B7 --samples $S -O bits
    emu_case "2T samples" --expect-fail --stderr --filter "$E" -- -d $P -C A0,B7 -c samplerate=$R --samples 2T -O bits
    emu_case "captureratio above 100" --expect-fail --stderr --filter "$L; $A" -- -d $P -c captureratio=150 --samples $S
    for k in conn samplerate limit_samples limit_time voltage_threshold captureratio; do
        emu_case "get $k" --filter "s/^'[0-9]+\.[0-9]+'\$/BUS.ADDR/" -- -d $P --get $k
    done
    emu_case "get threshold of pod B" -- -d $P -g B --get voltage_threshold

    # The trigger is the FPGA's. The inputs are a counter that goes up
    # every 4 samples, so A1 rises at sample 8.
    emu_case "trigger on a rising edge" --record --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -t A1=r -O bits:trigger=true
    emu_case "trigger on a level" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -t A2=1 -O bits
    emu_case "trigger on an edge and a level" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=f,A3=1 -O bits
    emu_case "trigger of two stages" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -t A2=10 -O bits
    for c in 0 10 50 100; do
        emu_case "captureratio $c" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:captureratio=$c --samples $S -t A3=r -O bits
    done
    emu_case "trigger with a time limit" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:captureratio=20 --time 5 -t A3=r -O bits
    # The trigger at sample 512, and a tenth of the capture wanted before
    # it: the board kept more, which the driver drops.
    emu_case "trigger later than what is kept" --digest --filter "$B" -- -d $P -C A0,A7 -c samplerate=$R:captureratio=10 --samples $S -t A7=r -O bits:trigger=true
    # The same with 110 samples wanted before it, which begin in a word.
    emu_case "trigger later, from within a word" --digest --filter "$B" -- -d $P -C A0,A7 -c samplerate=$R:captureratio=11 --samples $S -t A7=r -O bits:trigger=true
    emu_case "trigger on either edge" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -t A2=e -O bits:trigger=true
    # Two edges in a stage: the FPGA would wait for either.
    emu_case "trigger of two edges" --expect-fail --stderr --filter "$E" --tx-filter "$T" -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=r,A1=f -O bits
    # Five stages: the C driver's "The board has 4 trigger stages."
    # (protocol.c:723-727), oxrok's Trigger::check when the trigger is set.
    # Only the wording of that one message is made the same.
    emu_case "trigger of five stages" --expect-fail --stderr --filter "$N; s/.*(The board has 4 trigger stages|Only 4 trigger stages are supported)\..*/Only 4 trigger stages./; /^Only 4/!d" --tx-filter "$T" -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=10101 -O bits
    # sigrok-cli refuses a trigger on a channel that is off, and oxrok as
    # it does, so the driver's own skip of one (protocol.c:689-690) is not
    # reached.
    emu_case "trigger on a channel that is off" --expect-fail --stderr -- -d $P -C A0,A1 -c samplerate=$R --samples $S -t B0=1 -O bits

    # The interface held by another program: the scan claims nothing and
    # lists the board, the open cannot have it.
    emu_options flashed=1 fpga=1
    emu_reset
    lb16_hold
    emu_case "claimed by another program" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_case "claimed by another program, scan" --keep-header --filter "$C" -- -d $P --scan
    lb16_release

    # Inputs that never change: a word for every 65536 samples.
    emu_options flashed=1 fpga=1 period=0
    emu_case "quiet inputs" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$R --samples 200k -O bits

    # The boards and their firmware.
    emu_options flashed=1 fpga=1 mark=0
    emu_case "a V1.0.0" --keep-header --filter "$C" -- -d $P --show
    emu_case "a V1.0.0 at 4 V" --expect-fail --stderr --filter "$E" -- -d $P -c voltage_threshold=4-4 --samples $S
    emu_options flashed=1 fpga=1 mark=none
    emu_case "a board with no mark" --keep-header --stderr --filter "$C; $N" -- -d $P --scan
    export LOGICBOOLE_BOARD=1.0.1
    emu_case "a board named in the environment" --keep-header --filter "$C" -- -d $P --show
    export LOGICBOOLE_BOARD=V1.0.0
    emu_case "a board named with its V" --keep-header --filter "$C" -- -d $P --scan
    export LOGICBOOLE_BOARD=9.9
    emu_case "a board named as none is" --keep-header --stderr --filter "$C; $N" -- -d $P --scan
    unset LOGICBOOLE_BOARD
    emu_options flashed=1 fpga=1 mark=9
    emu_case "a mark nobody knows" --keep-header --stderr --filter "$C; $N" -- -d $P --scan
    emu_options flashed=1 fpga=1 fw=2
    emu_case "firmware version 2" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options flashed=1 product=FX3BulkLoop
    emu_case "another device with the ids" --keep-header --no-output -- -d $P --scan
    emu_options flashed=1 fpga=1 serial=0
    emu_case "no serial number" --keep-header --filter "$C" -- -d $P --scan

    # The designs.
    emu_options flashed=1 design=3
    emu_case "a design too old" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 fastest=100
    emu_case "a design of 100 MS/s" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=100M --samples $S -O bits
    emu_case "200M on a design of 100 MS/s" --expect-fail --stderr --filter "$L; $A" -- -d $P -C A0,B7 -c samplerate=200M --samples $S -O bits
    emu_options flashed=1 fpga=1 stages=1
    emu_case "two stages on a design of one" --expect-fail --stderr --filter "$E" --tx-filter "$T" -- -d $P -C $CH --samples $S -t A2=10 -O bits

    # Files that are not what they should be: each fails before the board
    # is written to.
    emu_options
    for how in sum short header nosum outside notcy notram missing; do
        lb16_standin firmware $how
        emu_case "firmware file $how" --keep-header --stderr --filter "$E" -- -d $P --scan
    done
    lb16_standin firmware
    emu_options flashed=1
    for how in nosync other missing; do
        lb16_standin gateware $how
        emu_case "gateware file $how" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    done
    lb16_standin gateware

    # Faults of the board.
    emu_options dead=1
    emu_case "an FX3 that does not return" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options product=FX3BulkLoop
    emu_case "an FX3 that returns as another device" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options corrupt=1
    emu_case "a read back that differs" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options flashed=1 not_ready=1
    emu_case "the FPGA does not get ready" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 no_done=1
    emu_case "the FPGA does not start" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 unlocked=1
    emu_case "the clock does not start" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 stall=b4:2
    emu_case "the design is refused midway" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 stall=b5
    emu_case "the end of the design is refused" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 stall=d1:1
    emu_case "the new design does not answer" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 stall=d1:2
    emu_case "the new design stops answering" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=b0
    emu_case "no status in the scan" --keep-header --no-output -- -d $P --scan
    emu_options flashed=1 fpga=1 stall=b0:2
    emu_case "no status in the open" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    # The design that does not answer is loaded again.
    emu_options flashed=1 fpga=1 stall=d1:1
    emu_case "the design does not answer in the open" --digest --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=d1:2
    emu_case "the thresholds cannot be read" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=d0:1
    emu_case "the thresholds are refused" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=b0:3
    emu_case "no status as the capture starts" --expect-fail --stderr --filter "$F" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=d1:4
    emu_case "the design does not answer as the capture starts" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=d0:3
    emu_case "a setting is refused" --expect-fail --stderr --filter "$F" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=d1:5
    emu_case "the settings cannot be read back" --expect-fail --stderr --filter "$F" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 deaf=0c
    emu_case "the thresholds are not taken" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 deaf=08
    emu_case "the settings are not taken" --expect-fail --stderr --filter "$E" -- -d $P -C $CH -c samplerate=100M --samples $S -O bits
    emu_options flashed=1 fpga=1 busy=1
    emu_case "a board still busy" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 running=1
    emu_case "a capture left running" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits -l 3
    emu_options flashed=1 fpga=1 stall=c2
    emu_case "the stream does not start" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 stall=c4:1
    emu_case "RUN is refused" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    for f in pib=7 lost=3 thrown=1 overflow=2 no_end=1 stall=b0:5 stall=d1:6; do
        emu_options flashed=1 fpga=1 $f
        emu_case "after the capture, $f" --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    done
    # A status poll that fails is tried again 20 ms later.
    emu_options flashed=1 fpga=1 stall=b0:4
    emu_case "a status poll is refused" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    # RUN cannot be lowered. The C driver sets its failed flag
    # (begin_ending(), protocol.c:1084-1086), drops what the reads bring
    # from then on, which is the whole capture, and ends as any other:
    # sigrok-cli prints nothing and exits 0.
    emu_options flashed=1 fpga=1 stall=c4:2
    emu_case "RUN stays high" --oxrok-fails "endpoint stalled" --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits

    # A read that fails, and a board that leaves USB while the capture
    # waits for a trigger that does not come. The C driver logs either
    # (receive_transfer(), protocol.c:793-797; poll_board(), 1112-1115),
    # sets its failed flag and ends the session as any other, so sigrok-cli
    # exits 0 with whatever came before; for oxrok the capture failed.
    emu_options flashed=1 fpga=1 stall_in=1
    emu_case "a read is refused" --oxrok-fails "stalled" --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options flashed=1 fpga=1 period=0
    emu_case "unplug waiting for the trigger" --oxrok-fails "gone" --unplug in=0:18 --no-output --timeout 15 --tx-filter '/^unplug$/q' -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=1 -O bits

    emu_options
}
