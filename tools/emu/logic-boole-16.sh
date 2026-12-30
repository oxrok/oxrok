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
# NOT YET RUN. These cases were written with the driver and the model,
# on a machine with no vhci-hcd, and no golden is recorded: no case has
# run under either tool. The first run with --oracle decides each mark
# (--oracle-bug, --oracle-differs, --oxrok-fails) and the filters, and
# this paragraph goes with it.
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
# lb16_standin firmware [sum|short|outside|notcy|missing] and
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
    out = b"XY\x1c\xb0" if how == "notcy" else b"CY\x1c\xb0"
    total = 0
    for address, data in sections:
        out += struct.pack("<II", len(data) // 4, address) + data
        total += sum(struct.unpack(f"<{len(data) // 4}I", data))
    if how == "sum":
        total += 1
    out += struct.pack("<III", 0, 0x40003000, total & 0xffffffff)
    if how == "short":
        out = out[:5000]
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
    # What a capture is held to: its first lines, the trigger marker and,
    # through --digest, the SHA-256 of the whole output.
    B='1,5b; /^T:/b; d'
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
    emu_case "get samplerate after 3M" -- -d $P -c samplerate=3M --get samplerate
    emu_case "samplerate 300M" --expect-fail --stderr --filter "$L" -- -d $P -C A0,B7 -c samplerate=300M --samples $S -O bits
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
    emu_case "captureratio above 100" --expect-fail --stderr --filter "$L" -- -d $P -c captureratio=150 --samples $S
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
    # Two edges in a stage: the FPGA would wait for either.
    emu_case "trigger of two edges" --expect-fail --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=r,A1=f -O bits
    emu_case "trigger of five stages" --expect-fail --stderr --filter "$L" -- -d $P -C $CH -c samplerate=$R --samples $S -t A0=10101 -O bits
    # A match on a channel that is off counts for nothing.
    emu_case "trigger on a channel that is off" --digest --filter "$B" -- -d $P -C A0,A1 -c samplerate=$R --samples $S -t B0=1 -O bits

    # Inputs that never change: a word for every 65536 samples.
    emu_options flashed=1 fpga=1 period=0
    emu_case "quiet inputs" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=$R --samples 200k -O bits

    # The boards and their firmware.
    emu_options flashed=1 fpga=1 mark=0
    emu_case "a V1.0.0" --keep-header --filter "$C" -- -d $P --show
    emu_case "a V1.0.0 at 4 V" --expect-fail --stderr --filter "$E" -- -d $P -c voltage_threshold=4-4 --samples $S
    emu_options flashed=1 fpga=1 mark=none
    emu_case "a board with no mark" --keep-header --stderr --filter "$C; $N" -- -d $P --scan
    emu_case "a board named in the environment" --oracle-env LOGICBOOLE_BOARD=1.0.1 --keep-header --filter "$C" -- -d $P --show
    emu_options flashed=1 fpga=1 fw=2
    emu_case "firmware version 2" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options flashed=1 product="FX3 Bulk Loop"
    emu_case "another device with the ids" --keep-header --no-output -- -d $P --scan
    emu_options flashed=1 fpga=1 serial=0
    emu_case "no serial number" --keep-header --filter "$C" -- -d $P --scan

    # The designs.
    emu_options flashed=1 design=3
    emu_case "a design too old" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 fpga=1 fastest=100
    emu_case "a design of 100 MS/s" --digest --filter '1,3!d' -- -d $P -C A0,B7 -c samplerate=100M --samples $S -O bits
    emu_case "200M on a design of 100 MS/s" --expect-fail --stderr --filter "$L" -- -d $P -C A0,B7 -c samplerate=200M --samples $S -O bits
    emu_options flashed=1 fpga=1 stages=1
    emu_case "two stages on a design of one" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -t A2=10 -O bits

    # Files that are not what they should be: each fails before the board
    # is written to.
    emu_options
    for how in sum short outside notcy missing; do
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
    emu_options corrupt=1
    emu_case "a read back that differs" --keep-header --stderr --filter "$E" -- -d $P --scan
    emu_options flashed=1 not_ready=1
    emu_case "the FPGA does not get ready" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 no_done=1
    emu_case "the FPGA does not start" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
    emu_options flashed=1 unlocked=1
    emu_case "the clock does not start" --expect-fail --stderr --filter "$E" -- -d $P -C $CH --samples $S -O bits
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
    for f in pib=7 lost=3 thrown=1 overflow=2 no_end=1; do
        emu_options flashed=1 fpga=1 $f
        emu_case "after the capture, $f" --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    done

    emu_options
}
