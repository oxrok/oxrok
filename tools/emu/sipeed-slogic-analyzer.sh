# The Sipeed SLogic16 U3 and SLogic32 U3 logic analyzers
# (emu/src/models/sipeed-slogic-analyzer.rs): vendor USB devices, 359f:3031
# and 359f:3032, with no firmware to upload. Sourced by tools/diffcli.sh
# --emu; see docs/USB.md, "Writing a device model".
#
# The C driver is not sigrok's: it is the vendor's, proposed to sigrok in
# pull request 275, which the oracle carries (oxrok/libsigrok,
# src/hardware/sipeed-slogic-analyzer; tools/oracle-build.sh builds it).
#
# The emulator attaches at high speed, so every case is the analyzer on a
# USB 2 port, where the driver holds the rate to 320 MHz over the channel
# count: 16 channels at 20 MHz, 8 at 40, 4 at 80.
#
# First run against that oracle on 2026-11-30, which is where the marks
# come from: each --oracle-bug, --oracle-differs and --oxrok-fails case
# is what sigrok-cli did there. No analyzer has run any of this.
#
# The C driver arms the analyzer again when a run's transfers have timed
# out with nothing, the first after 50 ms and the last of 16 after 110 ms.
# A host that holds a transfer up for that long, as a loaded one does
# with the model's 3.6 MB of a triggered capture, then sees a run started
# over that had started. oxrok waits 500 ms at least, and the oracle runs
# with no USB timeout under that, so both start over at the same point of
# the cases where a run really brings nothing.
EMU_ORACLE_USB_FLOOR_MS=500
EMU_MODEL=sipeed-slogic-analyzer
EMU_DRIVER=sipeed-slogic-analyzer
# oxrok has the driver: its cases must run full.
EMU_FULL=sipeed-slogic-analyzer
# The driver's core, libslogic, is in a directory of its own.
G=src/hardware/sipeed-slogic-analyzer/slogic
EMU_GCOV_SHARED="$G/slogic.c $G/slogic_data.c $G/slogic_usb.c $G/slogic16u3.c $G/slogic32u3.c src/usb.c"

emu_cases() {
    W=sipeed-slogic-analyzer
    # oxrok's log prefix as sigrok-cli's: only the prefix goes, the text
    # stays compared.
    N='s/^oxrok: [a-z]+: oxrok::drivers::sipeed_slogic_analyzer[a-z0-9_:]*: /sr: sipeed-slogic-analyzer: /'
    # The driver's own messages on stderr, without sigrok-cli's prefix.
    E="$N; /sipeed-slogic-analyzer: /!d; s/.*sipeed-slogic-analyzer: //"
    # The last stderr line, sigrok-cli's own.
    L='$!d'
    # oxrok's wording of a refused option as sigrok-cli's.
    A='s/(invalid argument).*$/\1./'
    # What a capture's report says of its timing, and of the C driver's
    # queue, which oxrok has none of.
    R='s/ (mbps|fit_n|span_ms|cold_ms|q_peak_mb)=[^ ]+//g'
    # The place on the bus, in --scan and --show.
    C='s#usb/[0-9]+-[0-9.]+#usb/BUS-PORT#'
    # What a capture is held to: the first 64 samples, the trigger marker
    # and, through --digest, the SHA-256 of the whole output.
    CH=D0,D1,D2,D7,D8,D15
    B='1,8b; /^T:/b; d'
    S=1000

    # A 16U3 on a USB 2 port, the model's default.
    emu_options
    emu_case "scan" --keep-header --filter "$C" -- -d $W --scan
    # oxrok lists one option more, the size of the sample transfers.
    TS="a choice, not a C bug: oxrok has transfer_size, the size of the sample transfers, which the C driver picks itself"
    emu_case "show" --oracle-differs "$TS" --keep-header --filter "$C" -- -d $W --show
    emu_case "show LA" --keep-header --filter "$C" -- -d $W -g LA --show
    emu_case "default capture" --record --digest --filter "$B" -- -d $W -C $CH --samples $S -O bits
    emu_case "all channels" --digest --filter '1,40!d' -- -d $W --samples $S -O hex
    for r in 5M 8M 10M 16M 20M; do
        emu_case "samplerate $r" --digest --filter '1,3!d' -- -d $W -C D0,D15 -c samplerate=$r --samples $S -O bits
    done
    # A rate the mode has not on this link: the C driver warns and takes
    # the highest, oxrok refuses.
    WRAP_RATE="api.c:309-313: a samplerate the mode and the link have not is replaced by the highest, with a warning"
    emu_case "a rate over the link" --oracle-differs "$WRAP_RATE" --expect-fail --stderr --filter "$L; $A" -- -d $W -C D0,D15 -c samplerate=25M --samples $S -O bits
    emu_case "a rate of no table" --oracle-differs "$WRAP_RATE" --expect-fail --stderr --filter "$L; $A" -- -d $W -C D0,D15 -c samplerate=1M --samples $S -O bits
    emu_case "eight channels" --digest --filter "$B" -- -d $W -c logic_channels=8 --samples $S -O bits
    emu_case "eight channels 40M" --digest --filter '1,3!d' -- -d $W -c logic_channels=8:samplerate=40M --samples $S -O bits
    emu_case "four channels" --digest --filter "$B" -- -d $W -c logic_channels=4 --samples $S -O bits
    emu_case "four channels 80M" --digest --filter '1,3!d' -- -d $W -c logic_channels=4:samplerate=80M --samples $S -O bits
    # Recorded, with the default capture. No triggered capture is: the
    # driver takes transfers on one thread while another looks for the
    # trigger, so how many it has taken when the trigger is found, which a
    # recording holds, is theirs to race for.
    emu_case "four channels 1001 samples" --record --digest --filter '1,3!d' -- -d $W -c logic_channels=4 --samples 1001 -O bits
    emu_case "channels by selection D0" --digest --filter '1,3!d' -- -d $W -C D0 --samples $S -O bits
    emu_case "channels by selection D5" --digest --filter '1,3!d' -- -d $W -C D1,D5 --samples $S -O bits
    emu_case "logic_channels 5" --oracle-differs "api.c:322-325: a channel count that is no mode is replaced by all the channels, with a warning" --expect-fail --stderr --filter "$L; $A" -- -d $W -c logic_channels=5 --samples $S -O bits
    # The settings go first and the selection after them, in both tools:
    # D9 widens the mode to 16 channels, whose 20 MHz the rate is held to.
    emu_case "a selection widens the mode" --digest --filter '1,3!d' -- -d $W -c logic_channels=4:samplerate=80M -C D0,D9 --samples $S -O bits
    emu_case "a selection narrows the mode" --digest --filter '1,3!d' -- -d $W -c logic_channels=16:samplerate=10M -C D2 --samples $S -O bits
    emu_case "200k samples" --digest --filter '1~4096!d' -- -d $W -C D0,D15 --samples 200k -O bits
    emu_case "2M samples" --digest --filter '1~65536!d' -- -d $W -C D0,D15 --samples 2M -O bits
    emu_case "time limit" --digest --filter '1,3!d' -- -d $W -C D0,D15 -c samplerate=5M --time 10 -O bits
    for t in 0 1.0 3.3 6; do
        emu_case "threshold $t" --digest --filter '1,3!d' -- -d $W -c voltage_threshold=$t-$t -C D0,D15 --samples $S -O bits
    done
    emu_case "threshold of two levels" --digest --filter '1,3!d' -- -d $W -c voltage_threshold=1.0-2.0 -C D0,D15 --samples $S -O bits
    emu_case "threshold 7" --oracle-differs "slogic.c:370-373: a threshold outside 0 to 6 V is sent as the nearer end" --expect-fail --stderr --filter "$L; $A" -- -d $W -c voltage_threshold=7-7 -C D0,D15 --samples $S -O bits
    emu_case "pattern usb test" --digest --filter '1,3!d' -- -d $W -c "pattern=USB connection test" -C D0,D15 --samples $S -O bits
    # The analyzer's own pattern, as the vendor measured it: a counter with
    # its bits 0 to 2 inverted.
    emu_case "pattern emulation" --digest --filter "$B" -- -d $W -c "pattern=Emulation" -C $CH --samples $S -O bits
    emu_case "pattern of no name" --oracle-differs "api.c:338-342: a pattern of no name is taken for the inputs" --expect-fail --stderr --filter "$L; $A" -- -d $W -c "pattern=none" -C D0,D15 --samples $S -O bits
    emu_case "captureratio above 100" --expect-fail --stderr --filter "$L; $A" -- -d $W -c captureratio=150 --samples $S
    for k in samplerate limit_samples captureratio pattern voltage_threshold logic_channels; do
        emu_case "get $k" -- -d $W --get $k
    done
    emu_case "get conn" --expect-fail --stderr --filter "$L" -- -d $W --get conn
    # transfer_size, which sigrok-cli has no name for: 400004 bytes come in
    # two transfers of the driver's own 229376 ("200k samples"), in seven
    # of 65536, and with 500k, more than the capture needs, in one of
    # 425984, its own bytes rounded up to 32 KiB.
    emu_case "get transfer_size" --no-oracle-only -- -d $W --get transfer_size
    emu_case "transfer size 64 KiB" --no-oracle-only --digest --filter '1~4096!d' -- -d $W -C D0,D15 -c transfer_size=65536 --samples 200k -O bits
    emu_case "transfer size 500k" --no-oracle-only --digest --filter '1~4096!d' -- -d $W -C D0,D15 -c transfer_size=500k --samples 200k -O bits
    emu_case "transfer size over 128 MiB" --no-oracle-only --expect-fail --stderr --filter "$L; $A" -- -d $W -c transfer_size=200m --samples $S

    emu_case "by address" --digest --filter "$B" -- -d $W:conn=$EMU_USB -C $CH --samples $S -O bits
    emu_case "by ids" --digest --filter "$B" -- -d $W:conn=359f.3031 -C $CH --samples $S -O bits
    # A bus that is not there: the emulated device's own address moves
    # with every attach, and on a long session comes by any address of
    # its bus.
    emu_case "another address" --keep-header --no-output -- -d $W:conn=99.99 --scan
    # The ids of a device that is there and is no analyzer: a root hub.
    emu_case "another device" --keep-header --no-output -- -d $W:conn=1d6b.0002 --scan

    # The trigger is the host's, a single stage; the model sends 16
    # transfers a run so that their number is not the stop's.
    emu_options transfers=16
    emu_case "trigger D1 rising" --digest --filter "$B" -- -d $W -C $CH -t D1=r --samples $S -O bits
    emu_case "trigger D2 falling" --digest --filter "$B" -- -d $W -C $CH -t D2=f --samples $S -O bits
    emu_case "trigger D7 edge" --digest --filter "$B" -- -d $W -C $CH -t D7=e --samples $S -O bits
    emu_case "trigger levels" --digest --filter "$B" -- -d $W -C $CH -t D0=1,D1=0,D2=1 --samples $S -O bits
    emu_case "trigger two stages" --expect-fail --stderr --filter "$E" -- -d $W -C $CH -t D2=01 --samples $S -O bits
    for ratio in 0 50 100; do
        emu_case "trigger ratio $ratio" --digest --filter "$B" -- -d $W -C $CH -t D8=r -c captureratio=$ratio --samples $S -O bits
    done
    emu_case "trigger eight channels" --digest --filter "$B" -- -d $W -c logic_channels=8 -t D7=r --samples $S -O bits
    emu_case "trigger four channels" --digest --filter "$B" -- -d $W -c logic_channels=4 -t D3=f --samples $S -O bits
    emu_case "trigger position" --filter '/,1$/!d; =' -- -d $W -C D0,D8 -t D8=r -c captureratio=30 --samples $S -O csv:trigger=true:header=false
    emu_case "trigger on a disabled channel" --expect-fail --stderr --filter "$L" -- -d $W -c logic_channels=8 -t D9=r --samples $S -O bits
    # A level that holds on the first sample after those kept from before
    # the trigger. The C scan skips each word of 64 bits in which no bit of
    # the trigger's changes, as if the sample before it had been tried: D15
    # is low from the start, and C fires where it falls, at sample 65536.
    emu_case "trigger level that already holds" --oracle-differs "slogic_data.c:334-343: a word in which no bit of the trigger's changes is skipped, though the sample before it, the last kept from before the trigger, was never tried" --digest --filter "$B" -- -d $W -C $CH -t D15=0 --samples $S -O bits

    # One transfer of 32766 samples, in which D15 never rises: the stream
    # then stops, which ends the wait after a second.
    emu_options transfers=1
    # The C driver says "acquisition stall" once for each transfer that
    # then times out, as many as the time lets it: the report's end is
    # what is compared.
    emu_case "trigger that never comes" --oxrok-fails "no samples for 1 s" --stderr --filter "$E; $R; /^acquisition stall: aborting capture\.\$/d" --timeout 15 -- -d $W -C $CH -c samplerate=5M -t D15=r --samples $S -O bits
    emu_case "interrupt waiting for the trigger" --interrupt in=2:1 --oracle-bug "sigrok-cli has no SIGINT handler, so nothing stops the session" --no-output --timeout 15 -- -d $W -C $CH -c samplerate=5M -t D15=r --samples $S -O bits

    # A 32U3: four bytes a sample, no partial first word, and two clock
    # bases, of which the driver walks to the second.
    emu_options model=32u3
    emu_case "32u3 scan" --keep-header --filter "$C" -- -d $W --scan
    emu_case "32u3 show" --oracle-differs "$TS" --keep-header --filter "$C" -- -d $W --show
    emu_case "32u3 default capture" --digest --filter "$B" -- -d $W -C D0,D1,D8,D16,D24,D31 --samples $S -O bits
    emu_case "32u3 sixteen channels" --digest --filter '1,3!d' -- -d $W -c logic_channels=16:samplerate=20M -C D0,D15 --samples $S -O bits
    emu_case "32u3 four channels 80M" --digest --filter '1,3!d' -- -d $W -c logic_channels=4:samplerate=80M --samples $S -O bits
    emu_case "32u3 pattern emulation" --digest --filter "$B" -- -d $W -c "pattern=Emulation" -C D0,D3,D16,D17,D22,D23 --samples $S -O bits

    # Other clock bases than the analyzer's: the driver takes 800 MHz
    # where there is one, and else a base the rate divides.
    emu_options bases=1400,800
    emu_case "the second base" --digest --filter '1,3!d' -- -d $W -C D0,D15 --samples $S -O bits
    emu_options bases=1400
    emu_case "no 800 MHz base" --digest --filter '1,3!d' -- -d $W -C D0,D15 --samples $S -O bits
    emu_case "no base the rate divides" --expect-fail --stderr --filter "$E" -- -d $W -C D0,D15 -c samplerate=16M --samples $S -O bits

    # Faults.
    for w in stop run reset; do
        emu_options stall=$w
        emu_case "$w refused" --expect-fail --stderr --filter "$E" -- -d $W --samples $S
    done
    for n in 1 2 3 5; do
        emu_options stall-aux=$n
        emu_case "mailbox command $n refused" --expect-fail --stderr --filter "$E" -- -d $W --samples $S
    done
    for w in header payload; do
        emu_options stall-read=$w
        emu_case "mailbox $w unread" --expect-fail --stderr --filter "$E" -- -d $W --samples $S
    done
    emu_options busy=3
    emu_case "mailbox ready late" --digest --filter "$B" -- -d $W -C $CH --samples $S -O bits
    emu_options busy=9
    emu_case "mailbox never ready" --expect-fail --stderr --filter "$E" -- -d $W --samples $S
    emu_options swallow=1
    emu_case "a run swallowed" --digest --filter "$B" --timeout 15 -- -d $W -C $CH --samples $S -O bits
    # With 16 transfers queued, each of which times out before the driver
    # arms the analyzer again.
    emu_options swallow=1 transfers=16
    emu_case "a run swallowed, 16 transfers" --digest --filter "$B" --timeout 15 -- -d $W -C $CH -t D1=r --samples $S -O bits
    emu_options swallow=2
    # What ends a capture in error. The C driver logs it and ends the
    # capture as any other; oxrok fails it.
    emu_case "two runs swallowed" --oxrok-fails "also when started again" --stderr --filter "$E; $R" --timeout 15 -- -d $W -C $CH --samples $S -O bits
    emu_options transfers=1
    emu_case "the samples stop" --oxrok-fails "no samples for 1 s" --digest --filter '1,3!d' --timeout 15 -- -d $W -C D0,D15 --samples 200k -O bits
    emu_options stall-in=2
    emu_case "a sample transfer stalls" --oxrok-fails "stalled" --filter '1,3!d' --timeout 15 -- -d $W -C D0,D15 --samples 200k -O bits
    emu_options
    emu_case "unplug in a capture" --oxrok-fails "gone" --unplug in=2:1 --filter '1,3!d' --timeout 15 --tx-filter '/^unplug$/q' -- -d $W -C D0,D15 --samples 2M -O bits
    # A firmware older than the driver is known to work with: the serial
    # number is its build time. The capture runs, and the open says where
    # the update is, which the C driver does not.
    emu_options serial=202512191855
    emu_case "old firmware" --no-oracle-only --stderr --filter "$E" -- -d $W -C $CH --samples $S -O bits
    emu_options stale=1000
    emu_case "an old capture's samples" --digest --filter "$B" -- -d $W -C $CH --samples $S -O bits

    emu_options
}
