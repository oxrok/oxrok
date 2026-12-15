# The PX Logic analyzers (emu/src/models/px-logic.rs): 16c0:05dc with the
# manufacturer string PX, registers over bulk endpoints, the MCU firmware
# and the two FPGA stages uploaded by the driver. Sourced by
# tools/diffcli.sh --emu; see docs/USB.md, "Writing a device model".
#
# The C driver is not sigrok's: it is the one proposed to sigrok in pull
# request 284, which the oracle carries (oxrok/libsigrok,
# src/hardware/px-logic; tools/oracle-build.sh builds it).
#
# The emulator attaches at high speed, so every case is the analyzer on a
# USB 2 port, where the driver warns and holds its transfers to 600000
# bytes.
#
# First run against that oracle on 2026-12-14, which is where the marks
# come from: each --oracle-bug, --oracle-differs and --oxrok-fails case
# is what sigrok-cli did there. No analyzer has run any of this.
EMU_MODEL=px-logic
EMU_DRIVER=px-logic
# oxrok has the driver: its cases must run full.
EMU_FULL=px-logic
EMU_GCOV_SHARED="src/usb.c"

# Claims interface 0 of the attached device through usbfs, as another
# program would, and holds it until px_release (at most 120 s, so an
# interrupted run leaves nothing behind). The device must not be
# re-attached meanwhile: the cases between keep its descriptors. A claim
# is no transfer, so the model sees nothing of it.
px_hold() {
    [ "$EMU_DRY" = 0 ] || return 0 # diffcli counting cases: no device, nothing to claim
    timeout 120 python3 -I -c '
import fcntl, os, signal, struct, sys
d = "/sys/bus/usb/devices/" + sys.argv[1]
bus, dev = (int(open(d + f).read()) for f in ("/busnum", "/devnum"))
fd = os.open("/dev/bus/usb/%03d/%03d" % (bus, dev), os.O_RDWR)
fcntl.ioctl(fd, 0x8004550f, struct.pack("I", 0))  # USBDEVFS_CLAIMINTERFACE
print("held", flush=True)
signal.pause()
' "$EMU_BUSID" >"$TMP/px-hold" 2>&1 &
    HOLDPID=$!
    i=0
    until grep -q '^held$' "$TMP/px-hold"; do
        i=$((i + 1))
        if [ $i -gt 100 ] || ! kill -0 $HOLDPID 2>/dev/null; then
            emu_fail "px-logic: could not claim the interface: $(cat "$TMP/px-hold")"
            return 1
        fi
        sleep 0.1
    done
}

px_release() {
    kill $HOLDPID 2>/dev/null
    wait $HOLDPID 2>/dev/null
    HOLDPID=""
}

emu_cases() {
    P=px-logic
    # The place on the bus and the address, in --scan, --show and --get.
    C='s#usb/[0-9]+-[0-9.]+#usb/BUS-PORT#; s/conn(=|: )[0-9]+\.[0-9]+/conn\1BUS.ADDR/g'
    # oxrok's log prefix as sigrok-cli's: only the prefix goes.
    N='s/^oxrok: [a-z]+: px-logic: /sr: px-logic: /'
    # The driver's own messages on stderr, without the prefix; a retried
    # open of a renumerated device is libusb's to time.
    E="$N; /px-logic: /!d; s/.*px-logic: //; /LIBUSB_ERROR_ACCESS/d"
    # The last stderr line, the tool's own, with oxrok's wording of a
    # refused option as sigrok-cli's.
    L='$!d; s/(invalid argument).*$/\1./'
    # What a capture is held to: the first 64 samples, the trigger marker
    # and, through --digest, the SHA-256 of the whole output.
    B='1,5b; /^T:/b; d'
    CH=0,1,2,3
    S=1000
    R=10M

    # A Logic 32 with current MCU firmware and no bitstream, as after
    # power on: every open uploads the two FPGA stages.
    emu_options
    emu_case "by address" --digest --filter "$B" -- -d $P:conn=$EMU_USB -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "scan" --keep-header --filter "$C" -- -d $P --scan
    emu_case "show" --keep-header --filter "$C" -- -d $P --show
    emu_case "show PWM0" --keep-header --filter "$C" -- -d $P -g PWM0 --show
    emu_case "show Logic" --keep-header --filter "$C" -- -d $P -g Logic --show
    emu_case "default capture" --record --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "all channels" --digest --filter '1,40!d' -- -d $P -c samplerate=$R --samples $S -O hex
    emu_case "by ids" --digest --filter "$B" -- -d $P:conn=16c0.05dc -C $CH -c samplerate=$R --samples $S -O bits
    # A bus that is not there, and the ids of a device that is there and
    # is no analyzer: a root hub.
    emu_case "another address" --keep-header --no-output -- -d $P:conn=99.99 --scan
    emu_case "another device" --keep-header --no-output -- -d $P:conn=1d6b.0002 --scan

    # The sample width follows the highest channel: 1 to 4 bytes.
    emu_case "channels to 7" --digest --filter '1,3!d' -- -d $P -C 0,7 -c samplerate=$R --samples $S -O bits
    emu_case "channels to 15" --digest --filter '1,3!d' -- -d $P -C 3,9,15 -c samplerate=$R --samples $S -O bits
    emu_case "channels to 23" --digest --filter '1,3!d' -- -d $P -C 1,17,23 -c samplerate=$R --samples $S -O bits
    emu_case "channels to 31" --digest --filter '1,5!d' -- -d $P -C 0,16,24,31 -c samplerate=$R --samples $S -O bits
    emu_case "one channel" --digest --filter '1,2!d' -- -d $P -C 5 -c samplerate=$R --samples $S -O bits
    # Only a PWM channel: the C driver divides by the count of logic
    # channels, 0.
    emu_case "no logic channel" --oracle-bug "protocol.c:745: ALIGN_CH_FLOOR() divides by the number of enabled logic channels, 0" --expect-fail --stderr --filter "$L" -- -d $P -C P0 -c samplerate=$R --samples $S -O bits

    for r in 4M 5M 20M 25M 50M 100M 125M 200M 250M 400M 500M 800M 1G; do
        emu_case "samplerate $r" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$r --samples $S -O bits
    done
    # A rate the list has not and the divider makes.
    emu_case "samplerate 12500k" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=12500k --samples $S -O bits
    # Under 3.2768 MHz the C driver's transfer size is 0 pages and its
    # buffers of 0 bytes are not allocated: the listed 1 and 2 MHz never
    # start. oxrok asks for one page a channel.
    ZERO="protocol.c:745, 852: under 3.2768 MHz the transfer size is 0 and g_try_malloc0(0) is NULL, taken for no memory, so the start fails"
    for r in 1M 2M 3125k; do
        emu_case "samplerate $r" --oracle-bug "$ZERO" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$r --samples $S -O bits
    done
    # Rates no clock makes: C takes them and fails the start, oxrok
    # refuses the setting, each with the driver's message and before
    # anything is written.
    emu_case "samplerate 3M" --expect-fail --stderr --filter "$E" -- -d $P -C 0,15 -c samplerate=3M --samples $S -O bits
    emu_case "samplerate 300M" --expect-fail --stderr --filter "$E" -- -d $P -C 0,15 -c samplerate=300M --samples $S -O bits

    emu_case "64 samples" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$R --samples 64 -O bits
    emu_case "1 sample" -- -d $P -C 0,15 -c samplerate=$R --samples 1 -O bits
    emu_case "200k samples" --digest --filter '1~4096!d' -- -d $P -C 0,15 -c samplerate=100M --samples 200k -O bits
    emu_case "2M samples" --digest --filter '1~65536!d' -- -d $P -C 0,15 -c samplerate=100M --samples 2M -O bits
    emu_case "time limit" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=5M --time 10 -O bits
    emu_case "continuous" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$R:continuous=on --samples $S -O bits
    emu_case "filter" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$R:filter=on --samples $S -O bits
    emu_case "falling clock edge" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=$R:clock_edge=falling --samples $S -O bits
    emu_case "clock edge of no name" --expect-fail --stderr --filter "$L" -- -d $P -C 0,15 -c samplerate=$R:clock_edge=both --samples $S -O bits
    for t in 0.1 1.2 3.3 6.0; do
        emu_case "threshold $t" --digest --filter '1,3!d' -- -d $P -c voltage_threshold=$t-$t:samplerate=$R -C 0,15 --samples $S -O bits
    done
    # The lower of the two is the threshold.
    emu_case "threshold of two levels" --digest --filter '1,3!d' -- -d $P -c voltage_threshold=1.0-2.0:samplerate=$R -C 0,15 --samples $S -O bits
    emu_case "threshold 7" --oracle-differs "api.c:580-583: any threshold is taken, and over 6.668 V its duty is sent over its period" --expect-fail --stderr --filter "$L" -- -d $P -c voltage_threshold=7-7:samplerate=$R -C 0,15 --samples $S -O bits
    emu_case "captureratio above 100" --expect-fail --stderr --filter "$L" -- -d $P -c captureratio=150 --samples $S
    for k in conn continuous samplerate limit_samples voltage_threshold filter captureratio clock_edge triggerslope; do
        emu_case "get $k" --filter "s/^'[0-9]+\.[0-9]+'\$/BUS.ADDR/" -- -d $P --get $k
    done

    # The PWM outputs: a setting writes the output's registers.
    for k in enabled output_frequency output_duty_cycle; do
        emu_case "get PWM0 $k" -- -d $P -g PWM0 --get $k
    done
    emu_case "set PWM0 frequency and duty" --no-output -- -d $P -g PWM0 --set -c output_frequency=1000:output_duty_cycle=25
    emu_case "set PWM1 on" --no-output -- -d $P -g PWM1 --set -c output_frequency=62.5e6:enabled=on
    emu_case "set PWM1 off" --no-output -- -d $P -g PWM1 --set -c enabled=off
    # Every setting writes the whole output. sigrok-cli sends them in its
    # hash table's order, the output on before its duty; oxrok switches
    # it on last.
    emu_case "set PWM0, three settings" --oracle-differs "a choice, not a C bug: sigrok-cli sends the settings of one -c in its hash table's order (session.c:700), frequency, enabled, duty, and oxrok switches an output on last" --no-output -- -d $P -g PWM0 --set -c output_frequency=1000:output_duty_cycle=25:enabled=on
    emu_case "PWM frequency 0" --expect-fail --stderr --filter "$E" -- -d $P -g PWM0 --set -c output_frequency=0
    emu_case "PWM frequency over the clock" --no-output -- -d $P -g PWM0 --set -c output_frequency=1e9
    emu_case "set in group Logic" --expect-fail --stderr --filter "$L" -- -d $P -g Logic --set -c samplerate=1M

    # Triggers: the model looks for them in its counter.
    emu_case "trigger 1 rising" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R -t 1=r --samples $S -O bits
    emu_case "trigger 2 falling" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R -t 2=f --samples $S -O bits
    emu_case "trigger 3 edge" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R -t 3=e --samples $S -O bits
    emu_case "trigger levels" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R -t 0=1,1=0,2=1 --samples $S -O bits
    emu_case "trigger on channel 19" --digest --filter "$B" -- -d $P -C 0,19 -c samplerate=$R -t 19=r --samples $S -O bits
    for ratio in 0 10 50 100; do
        emu_case "trigger ratio $ratio" --record --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:captureratio=$ratio -t 3=r --samples $S -O bits
    done
    emu_case "trigger ratio continuous" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:captureratio=50:continuous=on -t 3=r --samples $S -O bits
    # The trigger cuts the first transfer's samples in two packets of
    # unequal size, which libsigrok's csv output cannot take.
    emu_case "trigger position" --oracle-bug "output/csv.c sizes its buffer by the first logic packet and overruns it with a larger one (\"Expecting 301 samples, got 723\", then glibc's heap check)" --filter '/,1$/!d; =' -- -d $P -C 0,3 -c samplerate=$R:captureratio=30 -t 3=r --samples $S -O csv:trigger=true:header=false
    emu_case "trigger on a disabled channel" --expect-fail --stderr --filter "$L" -- -d $P -C $CH -c samplerate=$R -t 9=r --samples $S -O bits
    # A trigger's place that is the first sample of a transfer: 32768
    # samples a transfer of one channel at 4 MHz.
    emu_case "trigger at a transfer's start" --digest --filter '/^T:/!d; =' -- -d $P -C 0 -c samplerate=4M:captureratio=1 -t 0=r --samples 3276700 -O bits
    emu_case "trigger across transfers" --digest --filter '/^T:/!d; =' -- -d $P -C 0,15 -c samplerate=100M:captureratio=80 -t 15=r --samples 200k -O bits
    # The external input, low in the model: its low level holds at once.
    emu_case "external trigger low" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:triggerslope=0 --samples $S -O bits
    emu_options ti=1
    emu_case "external trigger high" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R:triggerslope=1:captureratio=20 --samples $S -O bits
    emu_options trigger-polls=3
    emu_case "trigger after three polls" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R -t 1=r --samples $S -O bits
    emu_options
    # Triggers that never come: two stages, which both drivers merge
    # into a level low and high at once, and an edge of the idle external
    # input. sigrok-cli has no SIGINT handler.
    NOINT="sigrok-cli has no SIGINT handler, so nothing stops the session"
    emu_case "interrupt waiting for two stages" --interrupt in=0:12 --oracle-bug "$NOINT" --no-output --timeout 15 --tx-filter '/^interrupt$/q' -- -d $P -C $CH -c samplerate=$R -t 2=01 --samples $S -O bits
    emu_case "interrupt waiting for the external edge" --interrupt in=0:12 --oracle-bug "$NOINT" --no-output --timeout 15 --tx-filter '/^interrupt$/q' -- -d $P -C $CH -c samplerate=$R:triggerslope=r --samples $S -O bits

    # The other variants.
    for m in 16pro 16plus 16base; do
        emu_options model=$m
        emu_case "$m scan" --keep-header --filter "$C" -- -d $P --scan
        emu_case "$m show" --keep-header --filter "$C" -- -d $P --show
        emu_case "$m capture" --digest --filter "$B" -- -d $P -C 0,7,8,15 -c samplerate=$R --samples $S -O bits
    done
    # A rate over the variant's list: neither driver holds it back.
    emu_case "16base at 1 GHz" --digest --filter '1,3!d' -- -d $P -C 0,15 -c samplerate=1G --samples $S -O bits
    emu_options variant=4
    emu_case "a variant of no name" --keep-header --no-output -- -d $P --scan
    emu_case "a variant of no name, said" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    # Another device on the shared id.
    emu_options manufacturer=obdev.at
    emu_case "another manufacturer" --keep-header --no-output -- -d $P --scan

    # The FPGA already runs a bitstream: nothing is uploaded.
    emu_options fpga=1
    emu_case "bitstream running" --record --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "bitstream running, show" --keep-header --filter "$C" -- -d $P --show
    # What an earlier capture left in the registers is what the open
    # reads: 10 MHz on the falling edge, streaming with the filter, a
    # limit, both PWM outputs and the external trigger.
    emu_options fpga=1 reg=14:f reg=18:9 reg=0:a reg=2024:3e8 reg=2028:1 reg=40:1 reg=44:1e847 reg=48:7a12 reg=50:f reg=54:4 reg=3c:3
    emu_case "settings of an earlier capture" --keep-header --filter "$C" -- -d $P --show
    for g in PWM0 PWM1; do
        emu_case "settings of an earlier capture, $g" --keep-header --filter "$C" -- -d $P -g $g --show
    done
    for d in 99 49 24 19 4 3 1 0 7; do
        emu_options fpga=1 reg=14:7 reg=18:$(printf %x $d)
        emu_case "divider $d read back" -- -d $P --get samplerate
    done
    emu_options fpga=1 reg=14:2 reg=18:1
    emu_case "a divided base clock read back" -- -d $P --get samplerate
    emu_options fpga=1 reg=3c:9
    emu_case "an external mode of no name read back" -- -d $P --get triggerslope
    # Registers no running bitstream has: the FPGA gets its bitstream.
    emu_options fpga=1 reg=18:64
    emu_case "a divider over 99" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options fpga=1 reg=20:ffffffff
    emu_case "a capture left stopped" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options fpga=1 reg=14:10
    emu_case "reserved clock bits" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits

    # The interface held by another program: the scan cannot claim it.
    emu_options fpga=1
    emu_reset
    px_hold
    emu_case "claimed by another program" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_case "claimed by another program, scan" --keep-header --no-output -- -d $P --scan
    px_release

    # MCU firmware of another version: the scan uploads the image and
    # restarts the MCU, the analyzer comes back at another address and
    # the open gives the FPGA its bitstream whatever it runs.
    emu_options mcu=56900027
    emu_case "MCU upload" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "MCU upload, scan" --keep-header --filter "$C" -- -d $P --scan
    emu_options mcu=56900000 fpga=1
    emu_case "MCU upload from the boot loader's version" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    # An MCU that takes its image slowly or in part (issue 37). The model
    # takes it after 1 s, ten times the C driver's timeout: C restarts the
    # MCU after 100 ms with none of it in, oxrok waits and uploads it
    # whole.
    emu_options mcu=56900027 mcu-late=1000
    emu_case "MCU upload, slow" --oracle-differs "protocol.c:34, 1427-1433: MCU_PROGRAM_DELAY is 100 ms and a timeout is taken for the MCU writing its flash, so the MCU is restarted with none of the image in and the capture runs on the old firmware" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    # Part of the image, after which the transfer ends: both drivers stop
    # the scan without restarting the MCU; oxrok says what to do.
    emu_options mcu=56900027 mcu-takes=20480
    emu_case "MCU upload in part" --oracle-bug "protocol.c:1428: a part of the MCU image ends the scan with the transfer's message alone, nothing on the analyzer's state or what to do" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    # None of it within oxrok's 10 s: no restart either.
    emu_options mcu=56900027 mcu-late=20000
    emu_case "MCU upload never taken" --oracle-differs "protocol.c:1427-1433: a timeout of the MCU image is taken for the MCU writing its flash and the MCU is restarted whatever went out (here nothing), so the capture runs on the old firmware" --expect-fail --stderr --filter "$E" --timeout 40 -- -d $P --samples $S
    # The older ids with current firmware.
    emu_options ids=old
    emu_case "older ids" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_case "older ids, scan" --keep-header --filter "$C" -- -d $P --scan
    emu_case "by older ids" --keep-header --filter "$C" -- -d $P:conn=1a86.5237 --scan
    # The older ids and older firmware: the analyzer comes back on the
    # new ids, which the C driver does not look for.
    emu_options ids=old mcu=56900027
    emu_case "older ids, MCU upload" --oracle-bug "protocol.c:1501: after the MCU's restart the open looks for the ids it scanned, and the new firmware has others" --digest --filter "$B" --timeout 30 -- -d $P -C $CH -c samplerate=$R --samples $S -O bits

    # Faults.
    emu_options fpga-late=3
    emu_case "bitstream runs late" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options fpga-late=300
    emu_case "bitstream never runs" --expect-fail --stderr --filter "$E" --timeout 30 -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options stall-reg=2058
    emu_case "variant unread" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_options stall-reg=2034
    emu_case "version unread" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_options mute-reg=2034
    emu_case "version unanswered" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_options stall-reg=2018
    emu_case "upload window refused" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_options fpga=1 stall-reg=2024
    emu_case "settings unread" --expect-fail --stderr --filter "$E" -- -d $P --samples $S
    emu_options fpga=1 stall-reg=1c
    emu_case "a setting refused" --expect-fail --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options fpga=1 nack-reg=14
    emu_case "a setting not acknowledged" --expect-fail --stderr --filter "$E" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    emu_options fpga=1 nack-reg=40
    emu_case "a PWM setting not acknowledged" --expect-fail --stderr --filter "$E" -- -d $P -g PWM0 --set -c output_frequency=1000
    emu_options fpga=1 stall-status=3
    emu_case "trigger polls refused" --digest --filter "$B" -- -d $P -C $CH -c samplerate=$R --samples $S -O bits
    # What ends a capture in error. The C driver logs it and ends the
    # capture as any other; oxrok fails it.
    emu_options fpga=1 stall-in=1
    emu_case "a sample transfer stalls" --oxrok-fails "stalled" --stderr --filter "$E" -- -d $P -C 0,15 -c samplerate=100M --samples 200k -O bits
    emu_options fpga=1 ragged=1
    emu_case "part of a frame" --oxrok-fails "part of a frame" --stderr --filter "$E" -- -d $P -C 0,15 -c samplerate=100M --samples 200k -O bits
    emu_options fpga=1
    # Gone while the trigger is waited for (two stages, which never come):
    # the C driver polls on for ever, each poll an error.
    emu_case "unplug waiting for the trigger" --oracle-bug "protocol.c:1319: a failed trigger poll is only logged and the wait goes on, also on a device that is gone" --oracle-hangs --oxrok-fails "gone" --unplug in=0:8 --no-output --timeout 15 --tx-filter '/^unplug$/q' -- -d $P -C $CH -c samplerate=$R -t 2=01 --samples $S -O bits
    # Gone with transfers in flight. The C driver never ends there either:
    # the halt waits for the count of transfers in flight to reach 0, and
    # a resubmission that failed was counted (protocol.c:899). What it
    # logs first is its threads' to race for, so no .oracle pins it and the
    # case runs oxrok alone.
    emu_case "unplug in a capture" --no-oracle-only --oxrok-fails "gone" --unplug in=2:1 --filter '1,3!d' --timeout 15 --tx-filter '/^unplug$/q' -- -d $P -C 0,15 -c samplerate=100M --samples 2M -O bits

    emu_options
}
