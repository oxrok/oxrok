# The oxrok command line

`oxrok` accepts the sigrok-cli flags for the common flows and prints the
same output, byte for byte after the first header line (which names the
tool). The reference is sigrok-cli 0.8.0-git with libsigrok 0.6.0-git
(the current upstream code); `tools/diffcli.sh` runs the documented
flows through both tools and diffs them. Where 0.5.2 differed (the CSV
time column started one period late, the VCD body had no blank line
and single spaces), oxrok follows 0.6.

## Differences from sigrok-cli

Deliberate, and kept small:

- A capture that fails exits 1 and says why on stderr, as
  [Exit status](#exit-status) has it. sigrok-cli exits 0 on most of
  them.
- The header line of the logic outputs says `oxrok <version>` instead of
  `libsigrok <version>`. Same for `$version` and `$scope` in VCD files,
  `sigrok version` in session metadata and the CSV comment header.
  libsigrok's VCD reader prefixes the scope name to the channels of a
  file oxrok wrote (`oxrok.D0`); oxrok's reader treats both scope names
  as its own.
- A log line is `oxrok: LEVEL: SOURCE: message`, where sigrok-cli
  prints `sr: PREFIX: message`. A driver's SOURCE is its id
  (`bkprecision-1856d`), or the module's name for a module with
  several (`serial-dmm`, `scpi-pps`), near libsigrok's `LOG_PREFIX`;
  the rest of oxrok logs under its Rust module path
  (`oxrok::cli::pipeline`).
- `META samplerate: N` lines are printed only when the `analog` output
  is selected with `-O analog`. sigrok-cli prints them whenever a file
  input or a driver reports a sample rate, even into binary output.
- Analog packets go to the `analog` output only when the selected output
  cannot show them (`bits`, `hex`, `ascii`, `binary`). sigrok-cli also
  prints stray `A0: ...` lines next to `csv` and `vcd` output.
- The `binary` input parses `samplerate=200k` as 200 kHz. sigrok-cli
  reads it as 200 Hz, since it ignores the suffix for this option.
- A size with a fraction keeps its suffix: `samplerate=12.5M` is
  12.5 MHz. libsigrok's `sr_parse_sizestring()` skips the suffix after
  the fraction, so sigrok-cli sets 12 Hz (and a bare `12.5` makes it
  read past the string); oxrok refuses a bare fraction.
- The VCD input reads undefined bits (`x`, `z`, `u`, `-`) as 0 with one
  warning. sigrok-cli stops with an error. `--strict` turns every
  warning into a failed run, at any `-l` level, which gives the
  sigrok-cli behaviour for scripts that want it.
- Triggers: `-t` takes several stages separated by `;`, e.g.
  `-t 'D0=r;D1=1'`. One stage is written as in sigrok-cli. On top of
  that, when the device supports it (the parser rejects what it does
  not):
  - `D0=r*5` fires on the fifth rising edge, `D0=r*5c` on the fifth in
    a row: an edge while the stage's other conditions do not hold starts
    the count over.
  - `D0=1>100` fires once D0 has been high for more than 100 samples,
    `D0=1>50us` with a time, converted with the sample rate set by `-c`
    (in state mode, clock cycles).
  - `D0=f<50us` is a pulse width: it fires on the falling edge that ends
    a high pulse shorter than 50 us (`<100` in samples), `D0=r<50us` on
    the rising edge that ends a low one. `D0=f>10us<50us` takes a pulse
    longer than 10 us and shorter than 50 us, and `D0=f>10us` one longer
    than 10 us, at its end; `D0=1>10us` fires 10 us into it instead.
    Both ends are strict, and a time that is not a whole number of
    samples is rounded so that no width that qualifies is left out: down
    after `>`, up after `<` (so `>` with a time below one sample takes
    every pulse). One rising or falling edge a stage; its
    levels and range (`D0=f<50us,D1=1`) are those of the sample where
    the pulse ends. A pulse that had already begun when the capture
    started, or when an earlier stage fired, does not count.
  - `D0-D2=3..5` fires while the value on D2 D1 D0 (D0 least
    significant) is within 3..5, `D0-D2=!7` while it is not 7. Decimal
    or `0x` hex.
  - `D0=r|D1=r` fires on either stage, `D0=r&D1=r` once both have fired
    in any order. Exactly two stages.

  Counts, durations and ranges belong to the stage their token is in.
  The devices with a software trigger (demo, fx2lafw) take all of them,
  as does the LogicPort with two stages, but for the pulse widths, see
  `docs/DEVICES.md`. fx2lafw rejects a range on its analog channel or
  with any channel disabled and, in a trigger that uses these forms, a
  stage whose conditions are all on disabled channels. sigrok-cli
  rejects these forms. `>`, `;`, `|` and `&` need quoting in a shell.
- `rigol-ds` converts `horiz_triggerpos` to seconds with the number
  of horizontal divisions; libsigrok multiplies by the number of
  timebases in its table.
- `microchip-pickit2` talks HID reports instead of raw USB, so it also
  works on macOS, where libsigrok cannot claim the device.
- The demo device honours triggers (sigrok's ignores them): samples
  before the trigger are dropped, except the capture ratio's share of
  the sample limit, and the trigger is marked in the output.
- `--show` marks the current value in a float range list such as the
  LogicPort's `voltage_threshold`. sigrok-cli computes that list by
  accumulating the step, so its values never equal the current one and
  it marks none.
- `-I module --show` and `-O module --show` print the same option
  names with oxrok's own wording.
- `fx2lafw` sends frame packets only when `limit_frames` is not 1.
  libsigrok wraps every capture in a frame and re-arms once more before
  stopping, so its `bits` output ends with `FRAME-END` and
  `FRAME-BEGIN` lines. oxrok's fx2lafw sends the header before the
  first frame begins, so csv output from it starts with the frame
  separator (an empty line by default); libsigrok's begins that frame
  before the header, which sigrok-cli does not pass to its output.
- On the USBee AX with A0 enabled, triggers match the logic byte of
  each 16 bit sample. libsigrok's soft trigger takes one byte per
  sample (the logic channels, `soft-trigger.c:53`) on a stream of two
  (`protocol.c:439`): it matches the ADC's bytes as logic samples,
  starts the data at about twice the trigger offset, and sends the
  pre-trigger samples as logic packets of interleaved bytes, with no
  analog values.
- A trigger on an analog channel (`-t A0=r` on the USBee AX) is
  refused. sigrok-cli accepts it, and its soft trigger reads A0 as
  logic bit 8 (`soft-trigger.c:149`), on one-byte samples the next
  byte of the stream.
- The csv output writes logic and analog columns side by side
  correctly. libsigrok's csv indexes the analog samples by the column
  number over all channels (`output/csv.c:491`), so with logic columns
  first an analog column shows another sample's value and reads past
  its buffer.
- The demo device's default logic pattern is `oxrok`, a bitmap of that
  word. The other pattern names are the same. Disabled channels read low
  individually; sigrok's demo masks by the number of enabled channels.
- A `.sr` file written by oxrok is created when the first data arrives
  and finished at the end of the capture, in one pass. sigrok-cli reopens
  the archive for every chunk.

- `ftdi-la` reports `conn`: the device line reads `ftdi-la:conn=1.5`
  and `--get conn` answers the bus.address. libsigrok's driver never
  sets the conn it advertises, so sigrok-cli prints no `conn=` and
  `--get conn` fails with "invalid argument".
- `ftdi-la` keeps the samplerate in 64 bits: `samplerate=4295967296`
  fails with libftdi's "Unsupported baudrate", where libsigrok's
  `uint32_t` turns it into 1 MHz.
- `ftdi-la` gives the FTDI chip's port A back to the kernel's serial
  driver when it closes, so `/dev/ttyUSBn` comes back after a capture;
  sigrok-cli (through libftdi) leaves it detached.
- `saleae-logic16` refuses a sample rate whose data stays under 8000
  bytes a second (`-C 0 -c samplerate=1k`) with "Unable to sample at
  1000Hz.". libsigrok computes its transfer plan before it checks the
  rate, divides by zero (`api.c:544`), and sigrok-cli dies of SIGFPE.
- `chronovu-la` honours `--samples` and `--time`: the device still sends
  its whole memory, and oxrok outputs only what was asked. libsigrok
  stores both limits, never reads them, and outputs all 8 Mi samples (4
  Mi on the LA16).
- `chronovu-la` on the LA16 marks the trigger at the sample that met it,
  also for edge-only triggers. libsigrok compares single bytes against a
  16 bit mask, so `-t 0=1` gives a 1 byte packet that crashes `hex` and
  `bits` and shifts `csv`, and an edge-only trigger gives no marker. One
  limit: an edge channel already at its new level on sample 0 counts as
  the edge, so if the device kept samples before its trigger the marker
  can land on sample 0, ahead of the real edge.
- `chronovu-la` ends a capture whose device is unplugged, logging each
  failure once. libsigrok recurses on the failed write until the stack
  overflows.
- `chronovu-la` waits for a trigger for 10 s plus the capture time at
  the rate set, in reads at least 16 ms apart. libsigrok waits 10 s of
  wall time at any rate, which on a real LA8 is shorter than a full
  memory takes below about 833 kHz.
- `chronovu-la` resets the sequencer and closes the chip on a stop, so
  the next capture needs the device opened again. libsigrok only removes
  its source and sends the end (`api.c:502-508`), leaving the device
  mid-capture.
- `chronovu-la` opens the device the scan found. libftdi opens the first
  with those ids and that product string, so of two boards libsigrok
  opens the first for both.
- asix-sigma: a capture that wrapped the memory has the whole last row
  more than sigrok-cli's: 448 samples for a dense signal at up to 50
  MHz. At 100 and 200 MHz an event is 2 and 4 samples, and a sparse
  signal repeats samples across gaps, so the number differs.
- asix-sigma: a trigger in the first 28 events of the memory gets a
  marker; sigrok-cli prints none.
- asix-sigma: `external_clock_source=16` with `external_clock=1`
  captures as sigrok-cli does, with a warning on stderr.
- asix-sigma: a forced stop that never completes ends the capture with
  "Could not poll for post-trigger state." after 1000 mode reads, or 100
  once a stop was asked for; sigrok-cli keeps polling.
- `ikalogic-scanaplus` ends a capture on whichever of `--time` and
  `--samples` is reached first. libsigrok tests the sample limit first
  on each decoded read (protocol.c:358-367), so `--time 1 --samples
  300000` gives 300000 samples there and 100000 here.
- `ikalogic-scanaplus` decodes the stream correctly after a short or odd
  read. libsigrok's output is shifted or split then
  (protocol.c:345-352).
- `ikalogic-scanaplus` gives port A back to the kernel's serial driver
  when it closes, at the scan's close too, like `ftdi-la`.
- p-ols: captures that sigrok-cli crashes on or never ends (a limit not
  a multiple of 4, 4 stages, `captureratio=100`) complete. All 32
  channels at 200 MHz and a board without a memory size are refused with
  a message.
- p-ols: on a slow board `samplerate` reads the rate it starts at, not
  0.
- All drivers: a scan option the driver does not list is refused
  ("Unknown scan option 'conn'.", exit 1); sigrok-cli prints nothing and
  exits 0, as libsigrok finds no device. `zeroplus-logic-cube` takes
  `conn=` without listing it.
- `-c` checks every option of every `-c` before sending any: its scope,
  its key, its value, that the key can be set in that scope, and what
  the core refuses for every driver (`limit_samples=0`). It then sends
  `enabled=off` first, the others in the order given and `enabled=on`
  last, stopping at the first error, so an output goes on only if every
  setpoint was accepted. In a capture, `enabled=on` waits until the rest
  of the command line was accepted, just before the start. sigrok-cli
  sets them in its hash table's order (session.c:700-701), and each -c
  in turn, so it may have switched an output by the time it refuses a
  later option; this shows on a device where setting an option talks to
  the hardware (Kingst PWM, relays, power supplies). Separate `-c` keep
  sigrok-cli's order except for `enabled`.
- The last `enabled` of a scope counts. A device-wide `enabled=off`
  drops an `enabled=on` given before it on a channel group, where
  sigrok-cli pulses that output. `-c enabled=on -c
  channel_group=R1:enabled=off` (all but R1) keeps its order, so R1 has
  power between the two.
  An `enabled` from another `-c` that this drops gets a warning naming it, which fails a
  `--strict` run. A pulse takes two runs.
- A failed start leaves the output as it is, as in sigrok-cli and as a
  finished capture does: the state before is not known and the device
  may be gone. oxrok says so on stderr ("The capture failed with the
  output on: it was left on.").
- `channel_group=` is the scope only as the first element of a `-c` or
  `--get`, as in sigrok-cli; later on it is an unknown option. An empty
  first element (`-c :enabled=on`) is refused; sigrok-cli dies on an
  assertion. An empty group name (`channel_group=`, `-g ""`) is refused
  too, where sigrok-cli takes it as device-wide: a shell variable that
  came out empty should not switch every output. This is a decision of
  2026-11-05, for now; `EMPTY_GROUP_IS_DEVICE_WIDE` in `src/cli/parse.rs`
  says how to undo it. `global`, in any case, is device-wide in both.
  Group names match without case on every driver.
- A boolean in `-c` or `-d` must be `true`, `yes`, `on`, `1`, `false`,
  `no`, `off` or `0`, in any case; anything else is refused.
  `sr_parse_boolstring()` takes an empty string as true, matches
  prefixes (`1x`) and takes the rest as false.
- A boolean output option (`-O csv:header=`) takes the same words in any
  case; sigrok-cli takes only `true`, `yes`, `false` and `no` in lower
  case and refuses the rest ("Unable to convert", so also `header=TRUE`,
  `on`, `off`, `1`, `0`). `-O csv:header=` with an empty value is the
  default; sigrok-cli refuses it.
- A time limit whose samples overflow saturates; sigrok-cli's
  multiplication wraps (session.c:61) and gives a limit unrelated to the
  time.
- "Failed to open device" carries the reason ("Failed to open device:
  device is busy."), in `--show` as in a capture; sigrok-cli stops at
  "device.".
- A refused value says why ("Failed to set device option 'samplerate':
  invalid argument: it cannot be 0."); sigrok-cli stops at "invalid
  argument.". The line before it is the same text under oxrok's log
  prefix.
- `-d driver:key` without a value and `--show`: oxrok stops at the error
  before any output; sigrok-cli has printed the driver's functions and
  scan options first, then gives the same error and exit status.
- kingst-la2016 captures stop at `--samples`, and a rate whose divider
  does not fit 16 bits is refused.
- `dreamsourcelab-dslogic`: `--get clock_edge` answers the edge set;
  sigrok-cli always prints `rising`.
- `dreamsourcelab-dslogic`: on the first DSLogic, the threshold after
  open reads `0.7-1.4`, the bitstream loaded; sigrok-cli reports
  `1.4-3.6`.
- `dreamsourcelab-dslogic`: `voltage_threshold` outside 0 to 5 V is
  refused; sigrok-cli writes an out of range DAC value and exits 0.
- `dreamsourcelab-dslogic`: a trigger position above about 10 % of a 256
  Mibit board's memory is honoured up to 90 %; sigrok-cli caps it at
  about 10 %.
- `dreamsourcelab-dslogic`: a STALLed or short trigger packet logs
  "Failed to read the trigger position" and ends the capture; sigrok-cli
  hangs.
- `dreamsourcelab-dslogic`: a trigger of more than one stage, `0=rf`
  included, is refused ("Only 1 trigger stages are supported.");
  sigrok-cli writes every stage to stage 0 and exits 0.
- `dreamsourcelab-dslogic`: a trigger on the capture's last sample works
  with `-O hex`; sigrok-cli dies of SIGSEGV.
- `dreamsourcelab-dslogic`: a transfer cut inside an atom gives 0 for
  the bits it lacks; sigrok-cli reads what the buffer held before.
- hantek-4032l: `-c limit_samples=N` with N of 2^32 or more is refused,
  where sigrok-cli takes the lower 32 bits.
- hantek-4032l: a failed configure or get command ends the capture with
  a logged error, where sigrok-cli runs until killed.
- hantek-4032l: a device gone during the data logs one line, where
  sigrok-cli logs one per transfer in flight.
- hantek-4032l: two trigger stages are refused with "Only 1 trigger
  stages are supported." where sigrok-cli says "Only one trigger stage
  supported for now."
- hantek-4032l: a Ctrl-C ends the capture.
- `sysclk-lwla`: a `conn=` that matches nothing or is invalid lists no
  device, where sigrok-cli lists every LWLA.
- `sysclk-lwla`: a read that fails during a capture still passes on the
  samples decoded so far, where sigrok-cli drops those not yet in a full
  packet.
- `sysclk-lwla`: a rate the divider cannot reach logs a warning, which
  fails under `--strict`.
- `sysclk-lwla`: Ctrl-C ends the capture with the device's whole stop
  sequence and passes on the samples decoded so far.
- zeroplus-logic-cube: `conn=` is accepted, not listed. `--show` lists
  no scan option, as sigrok-cli. The device line names `conn=` only when
  it was given or more than one board is found.
- zeroplus-logic-cube: a samplerate not listed fails with "Unsupported
  samplerate", where sigrok-cli crashes or takes it.
- zeroplus-logic-cube: a failed or short read ends the capture rather
  than repeating samples.
- zeroplus-logic-cube: warnings for a second edge, and for a channel
  asked high and low.
- zeroplus-logic-cube: Ctrl-C stops a capture, which sigrok-cli cannot.
- A driver that ends each capture itself and has no limit keys
  (lecroy-logicstudio) starts a capture with -O, -o or -t alone;
  sigrok-cli prints its help there and cannot capture with this driver
  at all. --samples, --time, --frames and --continuous are refused
  alike.
- `lecroy-logicstudio` without a trigger refuses the capture, leaving
  the output file alone; libsigrok would wait for ever.
- hantek-dso: `--get num_hdiv` and `--get num_vdiv` print 10 and 8;
  sigrok-cli fails.
- hantek-dso: a frame with a trigger offset of 0 is written normally;
  sigrok-cli aborts on a double free.
- hantek-dso: the paths on which sigrok-cli never ends (an empty data
  transfer, an unplug, a DSO-5200's 9 bit frames) end. After an empty
  transfer oxrok reads on: on the model that gives the whole frame; on a
  device where an empty packet means no more, the frame ends with an
  error.
- hantek-dso: `-c` pairs are set as given; the order changes only the
  interim commands, and a capture resends all settings.
- `saleae-logic-pro`: a `conn=` that names no board selects none, where
  libsigrok then selects every Logic Pro (`api.c:219-236`), and the
  firmware goes only to boards the conn names (`api.c:194-212`). A short
  transfer gives only its own samples, where libsigrok converts all 16
  KiB of the buffer, stale bytes included (`protocol.c:906`). The
  messages "Failed to do I2C wake read" and "Failed FPGA register
  read-back" print the byte they check (`protocol.c:341`, `540`).
- `saleae-logic-pro`: the first failed transfer fails the capture, with a
  warning; libsigrok drops that transfer and goes on until its idle
  timeout. It has no limit, so a stream that runs out (1 s with no transfer)
  fails the capture too (exit 1). That and a failed authentication also
  warn where libsigrok is silent at the default log level, so `--strict`
  fails those runs. A firmware file whose last part isn't
  flagged final is a failed upload here, where libsigrok logs "Missing
  final part." and calls it a success (`api.c:111-116`); the board is
  listed either way.
- `saleae-logic-pro --continuous` stops on Ctrl-C, not on any key: oxrok
  doesn't read stdin. sigrok-cli stops at once when stdin is at EOF.
- hantek-6xxx: `--samples N` gives N samples; sigrok-cli passes on the
  whole transfer: 256 for 8, 1,048,576 for 1,000,000.
- hantek-6xxx: a rate, range or coupling the scope refuses fails the
  start; sigrok-cli logs it and goes on, with samples labelled at the
  setting it asked for.
- hantek-6xxx: a rate off the list reads back as the 100 kHz it runs at;
  sigrok-cli says the rate asked for, and its csv time column follows
  it.
- hantek-6xxx: with CH1 disabled, CH2 keeps its name; sigrok-cli calls
  it CH1.
- hantek-6xxx: `coupling=DC` on a DC-only board reads back DC;
  sigrok-cli says AC.
- hantek-6xxx: `--get num_vdiv` answers; sigrok-cli says not applicable.
- hantek-6xxx: `vdiv=1.28V`, `57.6mV` and `17.6mV` work on the ISDS205B;
  sigrok-cli cannot parse them.
- hantek-6xxx: a capture whose transfers come back empty or fail ends,
  where sigrok-cli waits for ever.
- hantek-6xxx: Ctrl-C ends the capture, where sigrok-cli dies.
- uni-t-dmm: The ids of `uni-t-dmm` also accept no `conn=` and
  `conn=hid...` (through the HID layer, `serialcomm=` too), where
  sigrok-cli finds no device. `conn=VID.PID` of another chip's cable
  goes there too, and off Linux so does a CH9325 cable the HID layer
  sees. A `conn=` that is no USB adds a line naming the `-ser` driver. A
  report count above 7 is cut to 7. The csv and analog outputs match on
  a capture that ends in a USB error, although oxrok's driver sends the
  end packet the C does not.
- testo: A conn= that names nothing finds nothing, where sigrok-cli
  selects every device.
- testo: oxrok completes what sigrok-cli does not: two measurements of
  one unit, another order of measurements (sigrok-cli skips some),
  answers of 65 bytes or more, and captures after a bad prefix or an
  overrun (it asks again).
- testo: oxrok ends what sigrok-cli waits on for ever: a device that
  does not answer, after Testo's suggested 7 s and at least 256 reads;
  failing reads after 256; damaged answers after 16 in a row.
- testo: Answers of 65 bytes or more fail in sigrok-cli only when one
  transfer holds two packets, so it depends on the chip's latency timer.
- testo: The analog and csv outputs print NaN as printf does, `nan` and
  `-nan`.
- `sysclk-sla5032`: `--samples` is honoured: sigrok-cli prints what the
  device's rounded depths hold (1024 samples for a limit of 512).
- `sysclk-sla5032`: `conn=` matching nothing, or a bad spec, lists
  nothing; sigrok-cli lists the device.
- `sysclk-sla5032`: a chunk that ends in the 2 s timeout with data is
  written out; sigrok-cli drops it and prints nothing. Records claiming
  over 2^31 samples give the limit's samples; sigrok-cli prints none.
- `sysclk-sla5032`: warnings "The FPGA's key step failed" and "The
  capture ended early" (a failure, no samples, or a chunk with no end
  marker); these fail the capture (exit 1), where sigrok-cli exits 0. A
  failed key step only warns.
- ikalogic-scanalogic2: `-t` with two stages is refused where sigrok-cli
  captures without a trigger. A serial over 2^31 prints as it is, not
  negative. A sample packet lacking bytes the capture uses ends it with
  an error, where sigrok-cli repeats old samples. `samplerate=2.5M`
  works, where sigrok-cli reads 2. `conn=` is refused by name where
  sigrok-cli's `--scan` finds nothing, silently.
- kecheng-kc-330b: `sample_interval` is in ms (125, 500, 1000, 2000,
  5000, 10000, 60000). sigrok-cli's `--get` prints (1, 8), and its set
  and `--show` die.
- kecheng-kc-330b: `--show` and a plain `--get` send nothing, while
  sigrok-cli's close configures.
- kecheng-kc-330b: A `--set` that really changes a setting sends a
  configure outside memory mode, which clears the meter's log by the C's
  comment. sigrok-cli's `--set` sends nothing. A set to the current
  value sends nothing in either.
- kecheng-kc-330b: A log read clears nothing unless another setting was
  asked for along with it.
- kecheng-kc-330b: oxrok takes `conn=`.
- kecheng-kc-330b: A live capture retries bad answers, 5 in a row at
  most; sigrok-cli hangs.
- kecheng-kc-330b: oxrok's USB timeouts are 100 to 250 ms against the
  C's 5 to 40.
- lascar-el-usb: `--samples N` cuts the output at N samples per channel,
  and the whole memory is still read. sigrok-cli ignores the limit.
- lascar-el-usb: half degrees and half percents are kept (23.5 where
  sigrok-cli says 23).
- lascar-el-usb: a device that stops sending or halts its endpoint ends
  the capture after 30 reads with an error line, and it failed (exit 1).
  sigrok-cli never ends.
- greatfet: a limit inside a byte of packed sample memory gives exactly
  the limit, where sigrok-cli gives up to 7 more.
- greatfet: a `samplerate` of 2^32 or more is refused, where sigrok-cli
  sends it truncated and captures.
- greatfet: oxrok warns on an answered rate below about 49.8 kHz or over
  204 MHz; sigrok-cli says nothing.
- `--continuous` with stdin at EOF: sigrok-cli stops at once; oxrok runs
  until interrupted.
- korad-kaxxxxp: `--get voltage`, `voltage_target`, `current` or
  `current_limit` with no reply fails, where sigrok-cli prints 0.0 with
  rc=0. In a capture such a reading is no sample and doesn't count;
  sigrok-cli sends 0 and counts it. A capture fails after 5 such readings
  in a row.
- korad-kaxxxxp: oxrok refuses `voltage_target=nan` and
  `current_limit=nan`; sigrok-cli sends `VSET1:  nan` to the supply.
- korad-kaxxxxp: `-0` goes out as `VSET1:00.00` and `ISET1:0.000`;
  sigrok-cli sends `VSET1:-0.00` and `ISET1:-0.000`.
- korad-kaxxxxp: sigrok-cli sends `VSET1:00.00` for `voltage_target=abc`
  and `VSET1:12.00` for `12V`; oxrok refuses both.
- korad-kaxxxxp: a device that leaves fails a korad capture (exit 1);
  libsigrok repeats the last values until the limit.
- korad-kaxxxxp: each query first drops what is in the input queue,
  which C does not do; it puts nothing on the wire.
- rdtech-tc honours `-C` on every output, where libsigrok sends all six
  channels (protocol.c:266-274).
- rdtech-tc: with only a frame limit, a capture fails after 5 s with a
  reply owed (exit 1), so a later reply loses frames sigrok-cli would get.
  libsigrok waits for ever. Under `--time` or `--continuous` it waits as
  libsigrok does.
- rdtech-tc: 5 failed poll writes in a row end a capture, where
  libsigrok retries for ever.
- rdtech-tc: a device name that is not UTF-8 shows U+FFFD, where
  sigrok-cli passes the bytes.
- rdtech-tc: `bt/` ports are not available.
- rdtech-um: `-C` selects the channels sent; sigrok-cli's driver sends
  all six, and its analog output prints them.
- rdtech-um: a reply that stays incomplete is dropped after 10 s, and
  bytes with no id at once, and polling goes on, where sigrok-cli stops
  polling for good.
- rdtech-um: bytes ahead of an id are dropped at any read; sigrok-cli
  looks only at the read that brings a reply's second byte, so it can
  end the capture on a failed check.
- rdtech-um: an unplug ends the capture, where sigrok-cli logs a failed
  poll without end.
- rdtech-um: a silent meter fails a capture that only `--frames` could
  end, after 30 s (exit 1); with `--time` or `--continuous` it is polled on, as
  in sigrok-cli.
- rdtech-um: a meter that stopped reading is no error, as in sigrok-cli:
  a poll waits 1 ms for room.
- All formats: SI-prefixed analog values match sigrok's float rounding
  exactly (1500 V at 4 digits prints 1.5000001 kV).
- rdtech-dps, rdtech-rd: values are read and set in the scale of
  `api.c`'s table on all models, where sigrok-cli gives inf or -nan and
  writes 0 on all but the RD6012P; that table is unproven on some models
  (docs/DEVICES.md). `voltage_target` and `current_limit` round, and a
  value over the model's list or the register, or a negative one, is
  refused; sigrok-cli truncates and wraps. `modbusaddr` over 255 is
  refused. A DPS's panel is unlocked on every way out that reaches the
  driver, where sigrok-cli unlocks only when it exits 0. A capture whose
  only limit is `--samples` fails after 5 s with no good read (exit 1);
  under `--time` and `--continuous` it waits and recovers, and
  sigrok-cli hangs in the first case and recovers in the others. An
  RD6012P scaled write first reads register 20, one more read than
  sigrok-cli.
- All drivers: `-c` sends `range` after `enabled=off` and before the
  other settings.
- `atten-pps3203`: `--continuous` with stdin at EOF differs. sigrok-cli
  stops before its first poll, so it sends no set frame and leaves the
  supply untouched; oxrok does not read stdin, sends the poll and zeroes
  the supply. Run with stdin held open, sigrok-cli polls as well.
- `atten-pps3203`: `--get` and `--show` read the scan's answer;
  sigrok-cli says 0 and off until a capture's first answer.
- `atten-pps3203`: setpoints go to the nearest 0.01 V or 1 mA;
  sigrok-cli truncates, so 3.3 V is 3.29. NaN is refused; sigrok-cli
  sends it as 0.
- `atten-pps3203`: a capture fails after 2 s of silence (exit 1), and a
  stop ends one after 300 ms; sigrok-cli never ends, even when stopped. An extra byte does
  not shift later frames, and an answer no supply could give is no
  reading.
- `atten-pps3203`: oxrok warns on stderr of what a set frame changes,
  and when a setting sent nothing though the device reports otherwise;
  sigrok-cli says nothing. The wire is the same.
- manson-hcs-3xxx: a silent device is no device, and a failed setting,
  after 2 s; sigrok-cli waits for ever. A timed-out `enabled=on` says
  the output may be on. A capture with only a sample limit fails after 5
  s with no reading (exit 1), where sigrok-cli asks for ever; under `--time` or
  `--continuous` both keep asking and go on when it answers. A reply
  that is not eight digits and a mode is no sample; sigrok-cli takes
  what strtod makes of it, 0 V for garbage. A fragment of a reply is
  dropped after 500 ms; sigrok-cli joins it to the next.
  `voltage_target=nan` is refused and `current_limit=-0` sends
  `CURR000`; sigrok-cli sends `VOLTnan` and `CURR-00`. A `GMAX` of `inf`
  is a limit of 0; sigrok-cli passes `voltage_target=inf` on as
  `VOLTinf`.
- With libserialport 0.1.2 or later, sigrok-cli fails `--show`, `--get`,
  `--set` and captures on `gwinstek-gpd` with "Failed to open device",
  as the driver's scan leaves the port locked; on 0.1.1 it runs them.
  oxrok runs them on any version.
- `gwinstek-gpd` accepts `current_limit=3.2` on the GPD-3303S, the
  maximum it lists; libsigrok refuses it, as `strtof` gives a value
  above the table's double.
- `gwinstek-gpd` honours `-C`; libsigrok sends every channel.
- `gwinstek-gpd` fails a capture on an invalid reading (exit 1). With
  only a sample limit it also fails one after 2 s with no reply. libsigrok hangs
  under `--samples`, or parses old bytes. Under `--time` or
  `--continuous` both wait for a silent device.
- `gwinstek-gpd`'s `-O csv` warns: four rows a round, with made-up zeros
  (known limit, shared fix pending). libsigrok's csv reads past its
  buffer here.
- `-c` holds back `enabled=on` until the rest was accepted, and sends
  nothing on a parse error. A range error is found at send time, so a
  set point ahead of it has gone out.
- `0x10` and `3.3V` as a value are refused by the shared CLI, where
  sigrok-cli's `strtof` takes them.
- maynuo-m97: a capture asks for its readings, where sigrok-cli at the
  pinned commit sends no request and has no samples: its `--samples`
  never ends, and its `--time` ends with nothing. A capture with only a
  sample limit fails after 5 s with no good read (exit 1); one under `--time`
  or `--continuous` waits and goes on when the load comes back. Five
  requests in a row that cannot go out fail any capture. A
  `voltage_target`, `current_limit` or threshold that is NaN or infinite
  is refused; any other value goes out, as in C, also one outside the
  list. `modbusaddr` over 255 is refused. `PC1` is cleared on every way
  out that reaches a close or a drop, where sigrok-cli's errors leave it
  set.
- `motech-lps-301`: a device that does not answer is no device (a scan)
  or a failed setting after 250 ms, where sigrok-cli waits for as long
  as it stays silent. A capture with only a sample limit fails after 2 s
  with no sample (exit 1).
- `motech-lps-301`: a reading that is no number sends no sample for that
  round; sigrok-cli sends 0. A reading later than 250 ms is dropped with
  its round, where sigrok-cli waits and takes it.
- `motech-lps-301`: `voltage_target=nan` and `current_limit=nan` are
  refused; `-0`, and what single precision makes -0 of, goes out as 0.
- `motech-lps-301`: `enabled` is a channel group option here (`-g CG1`),
  and `-c` sends `enabled=off` first and `enabled=on` last, as on all
  drivers.
- juntek-jds6600: a silent device ends `--get`, `--set` or the scan
  after 1.2 s; sigrok-cli waits for ever. A frequency reply of fewer
  than two words is no device, where sigrok-cli crashes. A NaN and an
  infinite phase are refused and nothing is sent. -0 goes out as 0, as a
  precaution. An enable the device refused is not remembered.
  `serialcomm=` is refused as on all drivers (the C core drops it and
  finds nothing). The scan's first reply is waited for 100 ms, not 10
  ms; it accepts more devices and refuses none, and that a busy host
  needs it is an inference. A `-nan` reply prints `nan` where sigrok-cli
  prints `-nan`. A serial number that is not UTF-8 goes through lossy
  conversion, where sigrok-cli keeps the raw bytes.
- juntek-jds6600, library clients: every setting is narrowed to single
  precision to match sigrok-cli's `strtof` (session.c:570), though C's
  driver keeps a double (api.c:296, protocol.c:731-734). 12345678.91 Hz
  goes out as `1234567900,0` here and `1234567891,0` through libsigrok,
  and a phase of 1e300 is refused here.
- `zketech-ebd-usb`: `--set` of `current_limit` or `uvc_threshold` sends
  nothing, as in sigrok-cli, and oxrok warns at the close. A capture
  warns when it ends with the load possibly on, including the second
  toggle of a one-frame capture. A NaN is refused, where sigrok-cli
  stores it. `-C` is honoured, where C sends all four channels. An
  unplug ends a capture or scan at once, where sigrok-cli takes some 200
  s. A read error sends what a stop sends and fails the capture (exit 1), and
  silence, which ends a capture in sigrok-cli too, fails it here. `-C V.D-` is refused
  by both tools, in different words, as the dash reads as a range.
- agilent-dmm: `-O csv` with a display disabled writes every row, where
  libsigrok's csv loses rows because its channel count includes disabled
  channels (`output/csv.c:191`, `713`).
- agilent-dmm: an identity that is empty as a string is no device;
  sigrok-cli segfaults (`api.c:145-146`). A line that fills the buffer
  is dropped and the next read, where C stops reading
  (`protocol.c:188`). A port gone ends the capture; C retries for ever.
- agilent-dmm: a capture that only a sample limit can end stops after 10
  s with nothing new from the meter, with an error. sigrok-cli goes on
  asking.
- agilent-dmm: `-O analog:digits=spec` shows the same digits as `all`,
  as oxrok's analog data has one digit count; libsigrok has a separate
  spec figure for this driver. Read from the code, not run.
- agilent-dmm: a refused log start says `not supported: ...` where
  sigrok-cli logs the same text and `Failed to start session.`
- agilent-dmm: lines with VT, FF, NEL, LS, PS, a CR hidden by a NUL, or
  non-ASCII digits match differently from GLib's regular expressions. No
  device is known to send them.
- `gwinstek-psp` refuses NaN and sends 0 for -0; libsigrok sends both.
- `gwinstek-psp` honours `-C`; libsigrok sends both readings.
- `gwinstek-psp` has no sample from a status that failed, and ends a
  capture when the port fails. With only a sample limit it gives up
  after 5 s of hearing nothing or only part of a status; a whole status
  that does not read, as while the panel sets a limit, does not end it,
  and no samples come until one reads. libsigrok repeats the last
  reading and counts it. Under `--time` both wait.
- `gwinstek-psp` gives up after 3 s on a device that keeps talking;
  libsigrok's scan never ends.
- `gwinstek-psp`: a `--get` after a set answers what was set until the
  next `L`; with the output on, a target set stays as set, as no `L`
  tells it. libsigrok answers the last `L`.
- `icstation-usbrelay`: **a board can be identified once per power
  cycle.** A run after any `--show`, `--get`, `--set` or capture, failed
  ones too, sends a request the board takes as a relay byte, then exits
  1. oxrok warns of it on stderr; sigrok-cli doesn't. See
  `docs/DEVICES.md` for what it switches.
- `icstation-usbrelay`: `--get conn` answers, and `--show` lists its
  value. libsigrok advertises the key and then returns "not applicable"
  (api.c:138-140, 153-154). The scan line stays as sigrok-cli's, with no
  conn: `show.c:314` adds it only when that get succeeds, and here the
  choice is to keep the line, since the user named the only board.
- `icstation-usbrelay`: a library client's second open of one device
  object sends no `51`, where `dev_open` does (api.c:225-226).
- `icstation-usbrelay`: `-c channel_group=R1:enabled=on -c enabled=off`
  sends one byte (`0f`) where sigrok-cli sends two (`0e 0f`), from the
  shared CLI's plan, so R1 doesn't pulse.
- `itech-it8500`: an error leaves the load in local mode; sigrok-cli
  exits with it in remote mode and its panel locked.
- `itech-it8500`: a status of success is no reading (an inference from
  the manuals); sigrok-cli reads 0.128 V from it, and lists a device for
  it in a scan.
- `itech-it8500`: an extra byte shifts nothing, and a scan with a
  27-byte first answer finds the load. In sigrok-cli such a scan finds
  nothing, and in a capture every later answer fails with no sample
  while it polls without waiting.
- `itech-it8500`: a capture of a silent load ends at its time limit, or
  after 5 s with only a sample limit; sigrok-cli waits for ever. Under
  `--continuous` both wait.
- `itech-it8500`: a setpoint that fits no int (`nan`, `inf`, `1e10`) is
  refused and nothing is sent; sigrok-cli sends 0x80000000. A negative
  one goes out in both.
- `itech-it8500`: after a timed-out command oxrok waits for a quiet line
  before the next one; sigrok-cli does not. The wire is the same.
- `itech-it8500`: a `--get` after a change of state logs nothing;
  sigrok-cli logs "session was NULL".
- `itech-it8500`: the barcode at `-l 4` is the 22 bytes; sigrok-cli
  reads on into the heap.
- `itech-it8500`: a library's `value as f32` sends 3299 for 3.3 where
  libsigrok sends 3300, as with Manson. sigrok-cli sends 3299 too.
- arachnid-labs-re-load-pro: a setting with no answer fails outside a
  capture, where sigrok-cli reports success. The firmware answers each
  one every time, so silence means a lost line or a link down, and
  `enabled=off` may have left the current flowing. In a capture a
  setting only writes, as in sigrok-cli.
- arachnid-labs-re-load-pro: an `err` line fails a `-c` or `--get`,
  where sigrok-cli reports success or reads 0, and a value with no
  answer, or an answer cut short with no line end, fails `--get`.
- arachnid-labs-re-load-pro: `--get otp_active` and `--get uvc_active`
  read what has arrived, so they report an `overtemp` or `undervolt`
  already sent; sigrok-cli looks for those lines only in a capture.
- arachnid-labs-re-load-pro: a request reads through other lines for its
  1 s wait, so a reading left by monitoring is not taken for the answer.
- arachnid-labs-re-load-pro: `current_limit=nan` and `uvc_threshold=nan`
  are refused and nothing is sent; sigrok-cli sends `set -2147483648`.
- arachnid-labs-re-load-pro: `--time` ends at the limit with nothing
  arriving, where sigrok-cli waits for the next line, so a capture may
  hold one sample fewer. A `--samples` capture ends after 5 s with no
  reading, and a capture ends on a port gone; sigrok-cli waits for ever
  on both.
- arachnid-labs-re-load-pro: a scan drops the input first, so a late
  monitoring line does not lose the device.
- arachnid-labs-re-load-pro: `-O analog:digits=spec` prints 3 digits,
  not the C's 4: `AnalogData` holds one digit count. No case pins this.
- rohde-schwarz-sme-0x: a read that fails, or a value out of range,
  fails with a message; sigrok-cli prints a value nobody set, or
  nothing, and exits 0. A NaN is refused. An empty reply and a reply
  that is not finite or in hexadecimal are errors, and so is a `POW?`
  reply beyond 1000. After a query with no good answer on a serial port,
  the next waits up to 2 s for the line to fall silent.
  `output_frequency=3000000000` is accepted on an SME06.
- rohde-schwarz-sme-0x: settings stay double precision: 123456789 goes
  out as 123456789.0 and 2999999999 as 2999999999.0, where sigrok-cli's
  `strtof` sends 123456792.0 and 3000000000.0. 3000000001 is refused on
  an SME03, where `strtof` rounds it into range.
- rohde-schwarz-sme-0x: with no `conn=` only USBTMC devices are probed;
  sigrok-cli also opens USB serial ports from `scpi_serial.c`'s table of
  ids, and sets their line, which oxrok does not with `conn=` either.
- `appa-55ii`: a capture with a time limit on a silent device ends at
  the limit, one whose port goes away ends with an error, and a Live
  capture under `--samples` alone ends with an error after 10 s with no
  byte; sigrok-cli waits for ever on all three. Warnings, on stderr
  only, say when a log's records were dropped, when it ended short and
  when it had no metadata. `--samples` in `data_source=Memory` can give
  more than asked, as in sigrok-cli: a read's records all go out.
- `mastech-ms6514`: a scan finds the device, where stock sigrok-cli
  never does (`api.c:85`, `serial.c:833`). It listens for 1 s.
  Comparisons are against C with that argument patched.
- `mastech-ms6514`: `-C` picks by the channel a reading names, where C
  goes by display, so its `-C T1` with T2 on main gives T2's reading.
- `mastech-ms6514`: a time limit ends at its time, also on a silent
  unit, where C waits for bytes. A hung-up port ends the capture, where
  C hangs.
- `mastech-ms6514`: a second capture on an open port drops what is
  queued.
- `mastech-ms6514`: a warning with `-O csv` (a known limit: rows by
  count can mix frames), and one when a dump ends before any stored
  value.
- `mastech-ms6514`: `-C T1-T2` is refused by both tools, as a range, in
  their own words.
- `pce-322a`: a get after a `-c` on `spl_weight_freq`, `spl_weight_time`
  or `spl_meas_range` answers what was set; a second `-c` counts from
  it, so fewer toggles may go out. This is a choice, not a C bug. A
  first live reading that contradicts a setting warns.
- `pce-322a`: `--samples` cuts a memory capture's output, with the same
  requests on the wire. A status ending in 0x10 is read, with a warning.
  A silent meter ends a `--samples` or memory capture after 5 s, and a
  port that is gone ends a capture at once.
- `devantech-eth008` works on a tty, where sigrok-cli opens read only
  (`api.c:105`) and finds nothing. oxrok sets 9600/8n1 there and takes
  no `serialcomm`, so a user can't change the line; sigrok-cli leaves it
  as it finds it.
- `devantech-eth008` ends a request after 5 s on TCP and 1 s on a tty.
  Over TCP sigrok-cli's `recv` never gives up, so a slow board works
  there at any latency and a silent one hangs it.
- `devantech-eth008`: `-g AIn --show` prints the value; sigrok-cli exits
  on a GLib critical. `--get voltage` is the same on both.
- `devantech-eth008` drops a byte too many before the next request;
  sigrok-cli reads every later answer one byte along.
- `devantech-eth008` refuses `enabled=perhaps`, and `serialcomm=` by
  name with exit 1; sigrok-cli turns all relays off, and logs the option
  and finds nothing with exit 0.
- `conn=tcp-raw/HOST/PORT` works for any serial driver, numeric port
  only. A read keeps to its timeout, so `korad-kaxxxxp`'s scan finishes
  where sigrok-cli was still running at 40 s; a peer that closes or
  resets reports "device disconnected"; a write has a 5 s bound on room;
  a drain succeeds, where C's `SR_ERR_NA` fails openbench-logic-sniffer
  and raspberrypi-pico; a connect has 5 s per address, and name lookup
  has no bound.
- `uni-t-ut32x`: `-C` limits what is output, where sigrok-cli prints
  every channel the meter sends. A sample limit still counts all
  records, so with the meter on another channel there is no output, no
  message and exit 0. With 1 of 3 records on the channel it says `Device
  only sent 1 samples`, though the device sent 3.
- `uni-t-ut32x`: `--time` and `--samples` end on a silent device, where
  sigrok-cli waits for ever. `conn=hid/ch9325` and `conn=hid` open the
  cable, where sigrok-cli cannot. `conn=1a86.e008` is an oxrok
  extension, meaning the chip and taking the first cable the search
  finds.
- uni-t-ut181a: `range=auto` sends a range of 0, where sigrok-cli sends
  a mode of 0, which the meter is not known to take.
  `measured_quantity=` works, where sigrok-cli crashes. A range or mode
  set that gets `ER` or no answer fails, and `--get range` after a set
  says what the meter took, auto after a mode.
- uni-t-ut181a: a chunk after a recording's first comes from that
  recording, not recording 1. A download ends on `ER`, an empty chunk or
  5 s of silence, where sigrok-cli waits or asks for ever; it fails
  (exit 1).
- uni-t-ut181a: a time limit ends a silent meter, and a live `--time`
  does not wait for one more reading. A first reading may take 2 s,
  where sigrok-cli finds no device after 100 ms. A live capture with
  only a sample or frame limit ends after 10 s with nothing read. An
  unplug ends a capture.
- uni-t-ut181a: a recording's name that is not UTF-8 shows U+FFFD, where
  sigrok-cli exits. A recording's sample interval comes as a META line
  after the header, which sigrok-cli drops. A start's failure says
  "timeout" or "the meter refused the request", where sigrok-cli says it
  could not start.
- uni-t-ut181a: `-O csv` warns: channels with no data print 0,
  indistinguishable from a reading (docs/ROADMAP.md), and with `-C
  P1,P2` the frame separator falls between rows, where sigrok-cli has it
  ahead of the header and reads past the packet for channels with no
  data.
- All serial drivers: `conn=bt/...` is refused, naming `/dev/rfcommN`,
  where sigrok-cli opens the link itself.
- atorch: `-C` selects the channels sent; sigrok-cli's driver sends all
  of them, and the analog output prints them.
- atorch: all the messages of a read are taken at once. sigrok-cli's
  driver looks only after a read that brought bytes, so a second report
  in a read waits for the next byte. `--frames 2` with two reports in
  one read and nothing after hangs there, and `--time 1500` with two
  reports per read gives 2 frames against 3 here.
- atorch: each capture starts empty. sigrok-cli can give a report left
  from the scan as the first frame. A second capture on an open device
  (library only) drops what the port gathered.
- atorch: a time limit with no report ends 3 s past the limit with a
  warning, and `--frames` alone ends after 30 s of silence with an
  error; sigrok-cli waits with no end (runs passed 120 s). While reports
  come, the first past a time limit is the last, as in sigrok-cli.
- atorch: an unplug ends the capture; sigrok-cli never ends. A real read
  error ends it too, where C dies of a SIGSEGV (EIO injected on a pty).
  The limit is the end: C's callback goes on after its stop, with frames
  and a repeated End on a pty, which sigrok-cli hides and a library
  client would see.
- atorch: "Unrecognized device type" names the report's type; sigrok-cli
  names the fourth byte of its buffer, another byte with noise ahead.
- `-P` maps a channel name to the logic channel's bit, whatever the
  device's list order. An analog channel's name is refused ("Channel
  'DSO' is analog: decoder 'uart' needs a logic channel for 'rx'."),
  where sigrok-cli reads the logic channel of the same index.
- `link-mso19`: a setting during a capture is refused as busy, where C
  takes it. `-t DSO=1` fails with exit 1, where sigrok-cli logs the
  refusal and exits 0 having captured nothing; this holds for a level on
  any analog channel. `-c triggerlevel=x` and a NaN position are
  refused, where sigrok-cli takes them. `-c probe_factor=` above 65535
  and `samplerate=4294967396` are refused. Mixed csv has the right
  channel in each column.
- `link-mso19`: floats stay double: `offset=0.6` sends DAC word 333
  where sigrok-cli's single precision sends 332, 60 mV off at a 10x
  probe, and `--get offset` after 3.3 reads 3.2999999999999998 where
  sigrok-cli reads 3.2999999523162842. It costs a step at 52 of 399
  tenths from 0.1 to 39.9 V.
- norma-dmm, siemens-b102x: hex letters and flag pairs read as their
  values, so other models, units and flags than sigrok-cli on such
  lines. A line with a 21st hex digit and a line of 255 bytes with no LF
  are errors. Part of a line is dropped when its request expires. After
  an expiry requests go less often than in sigrok-cli: 2, 4, then 8 s
  while nothing is heard, and a late reply asks nothing until the others
  are answered. A silent `--samples` warns once after 30 s, and replies
  ended by CR alone warn once.
- Under `flow=1`, `rts=` is not applied by any driver, as in libsigrok's
  use of libserialport.
- serial-lcr: a port that hangs up fails a capture (exit 1), where sigrok-cli
  keeps running at a frame limit (`protocol.c:193-196`).
- serial-lcr: an ES51919 sending no bytes for 10 s fails a capture that
  only a frame limit could end (exit 1).
  sigrok-cli waits for ever (`protocol.c:193-200`). A time limit or
  `--continuous` is left alone.
- serial-lcr: a VC4080 silent for 10 s gets one warning naming setup
  mode, which sigrok-cli does not have, and the capture goes on, as
  there.
- serial-lcr: the receive buffer lasts one capture, so a capture cannot
  join an old head to a new tail.
- serial-lcr: for a library client, `options()` has
  `equiv_circuit_model`'s `get` off until a packet told the model, where
  C's list is static and its get says `SR_ERR_NA`. sigrok-cli and oxrok
  say the same "not applicable".
- `conrad-digi-35-cpu`: `voltage_target=nan` and `current_limit=nan` are
  refused. libsigrok sends `V-21` or `C-21` on x86-64 to a live output.
  A typo such as `voltage_target=abc` or an empty value is refused by
  the shared CLI, where sigrok-cli's `strtof` makes it 0 and sends
  `V000`.
- `conrad-digi-35-cpu`: a set fails if its frame stays in the tty's
  queue for about a second (exit 1), where sigrok-cli exits 0 and fails
  only once the queue is full, on the 17th write on `cdc_acm`. After a
  frame cut short, stuck or met by a port failure, later sets are
  refused until a reopen, and a warning says the state is unknown;
  libsigrok carries on. Each failure has its own words, where libsigrok
  says `Write error` and a generic error for all.
- `conrad-digi-35-cpu`: `-c a:b` goes out in the order given. sigrok-cli
  uses its hash's order, current first here.
- `conrad-digi-35-cpu`, library clients: values are narrowed to single
  precision to match sigrok-cli's `strtof`, though C's driver keeps a
  double. 1.15 V goes out as `V011` here and `V012` through libsigrok,
  1.2499999999 V as `V013` and `V012`. Up to about 35.0000019 V and
  2.55000007 A are accepted, and -1e-50 as `V000`, where libsigrok
  refuses them. No listed step moves.
- cem-dt-885x: `--get` and `-c` of the meter's state work, where stock
  sigrok-cli nearly always fails them, and `--show` shows `(current)`.
- cem-dt-885x: a set of the meter's state takes two announcements, about
  140 ms or 1.1 s, and fails with "its state is unknown" if they don't
  come. C resends by the clock and can say success with the meter
  elsewhere.
- cem-dt-885x: a get gives up after 1 s with no byte or 2 s without its
  token (recording 1.2 s), a toggle after 5 s (time and recording 15 s),
  a power off after 5 s. C waits for ever.
- cem-dt-885x: a capture with a sample limit or a log fails with exit 1
  after 3 s with no byte or 5 s with no level. C waits for ever.
- cem-dt-885x: `--samples` is held exactly on a log, where C prints the
  whole packet of up to 50. A get after a range set answers the new
  range. A display token before a capture's first level sends nothing,
  where C sends 0. A scan looks for 500 ms, not 25. A refused value says
  what is taken: `must be A or C`.
- kern-ew-6200-2nm: a stream of 14-byte packets gives every packet where
  sigrok-cli gives every second one, and a last 14-byte packet needs no
  byte after it. A number behind spaces reads as that number, where
  sigrok-cli prints 0 for `+  127.20`. A digit field that is not digits,
  one point and spaces is no reading and no sample, with a warning the
  first time, where sigrok-cli prints 0, or what `strtod` makes of it
  (hex, inf, nan, exponents); a stray sign ahead of a good packet costs
  only the sign.
- kern-ew-6200-2nm: a port that hangs up fails the capture, and 10 s
  with no usable packet fails one that only `--samples` could end,
  saying so if the scale answered `E01`; sigrok-cli waits for ever on
  both. An O1 that finds no room in 5 s is no device with a warning at a
  scan, and at a capture a refused start, "could not send O1: ..."; C
  waits. A second capture on an open port (library clients) drops what
  came since the first.
- `bkprecision-1856d`: a surplus frame on the line is dropped ahead of
  the next request, where sigrok-cli takes it as the next reading.
- `bkprecision-1856d`: a capture with only a sample limit fails after 5
  s, or three gates if longer, with no usable answer (a counter that
  says it has nothing to show is not silent), and any capture fails
  after 4 failed writes, with exit 1; sigrok-cli goes on for ever.
- `bkprecision-1856d`: `gate_time=1000ms` and `0.1s` are the table's 1 s
  and 100 ms, as the core reduces a period; sigrok-cli refuses both.
- `bkprecision-1856d`: after an expiry the answer has its full 100 ms
  from the request, so G and D do not go a third time ahead of it.
- An unlisted scan option (`serialcomm` on `bkprecision-1856d`) is
  refused with a message, where sigrok-cli finds nothing and exits 0.
- colead-slm: `--time` ends a second past its limit on a silent meter or
  a flood with no level, with exit 0 and a warning that says whether
  bytes came, where sigrok-cli looks at its limits behind a level alone
  and waits for ever (`protocol.c:177-180`). While levels come it ends
  behind one, as there.
- colead-slm: 15 s with no bytes or no usable record fails a capture
  that only a sample limit could end (exit 1), and says which.
  sigrok-cli waits for ever. Well-formed records whose status says not
  valid get one warning at 15 s and the capture goes on, as there. A
  time limit or `--continuous` is left alone.
- colead-slm: a port that hangs up fails a capture (exit 1), where
  sigrok-cli takes it for a timeout (`protocol.c:199-201`).
- colead-slm: a digit or a sum with its top bit is read as a byte. Where
  `char` is signed, sigrok-cli takes `0xff` for -1 and never matches a
  sum of `0x80` or more (`protocol.c:63`, `:70-73`). No meter's record
  has either.
- colead-slm: a record with no digits reads 0.0 dB in both, and oxrok
  warns once per capture, as the meter's range starts at 30 dB. A
  capture starts with no record owed, where C goes on filling the one a
  stop cut.
- With libserialport 0.1.2 or later, sigrok-cli fails everything but
  `--scan` on `gmc-mh-1x-2x-rs232` and `gmc-mh-2x-bd232` with "Failed to
  open device", as their scans leave the port locked. oxrok runs them on
  any version.
- `gmc-mh-*` negative readings are negative. Since a 2016 regression
  (`f4bd8a17`) libsigrok shows them positive, and on a 2x takes the sign
  to the exponent, so a positive capacitance, power, continuity voltage
  or command 8 current differs from oxrok's by 10^2 to 10^12.
- `gmc-mh-2x-bd232` reads a broken fuse as `nan`, and
  `gmc-mh-1x-2x-rs232` reads 1010 in an 18S's 10-byte block as `nan`;
  libsigrok adds them in as digits.
- `gmc-mh-2x-bd232 --scan` lists each meter that answers; libsigrok
  lists the first.
- `gmc-mh-2x-bd232` lets an answer go unused when another is owed behind
  it, so samples differ from libsigrok's once a request expires. After a
  lost answer it asks again after 1 s and once more 2 s later. It
  refuses a digit above 0x0f, which libsigrok masks.
- `gmc-mh-2x-bd232` recovers from lost bytes, and a `--samples` capture
  fails with exit 1 after 10 s with no usable answer; libsigrok never
  ends it.
- `gmc-mh-1x-2x-rs232` warns after 30 s with no data and goes on. On an
  unplug it fails with exit 1; libsigrok does not notice.
- `power_off=off` on `gmc-mh-2x-bd232` is refused in both, in oxrok with
  its own message.
- `center-309`, `voltcraft-k204`: `-C` is honoured. A warning at 10 s
  with no sample, and a line when the meter is back, where sigrok-cli
  says nothing. A `--samples` capture with no sample at all for 10 s, a
  port gone, or 10 minutes with no sample after one, exits 1, where
  sigrok-cli never ends. `--continuous` runs until a signal, where
  sigrok-cli stops at stdin's end.
- sigrok-cli also stops a capture on a key press, on every driver, and
  oxrok ignores a key on a pipe stdin.
- `-C A=B,B=A` swaps the two names; sigrok-cli renames as it reads
  (`parsers.c:139-149`), so both tokens hit one channel.
- The refusal of an unknown `-C` channel reads `Failed to set channels:
  invalid argument: unknown channel 'X'.`, where sigrok-cli says
  `unknown channel 'X'.`, on every driver.
- teleinfo: `--samples N` gives N whole frames, and a value that isn't
  all digits at its width is dropped with a warning, where sigrok-cli
  reports what `atoi` makes of it. See `docs/DEVICES.md`.
- mic-98581, mic-98583: a field's third digit counts, `v 235` is 23.5,
  where sigrok-cli says 23.0 (`protocol.c:83`, `:87`).
- mic-98581, mic-98583: `-C` is honoured, so `-C Humidity` prints
  humidity alone. sigrok-cli's default output prints both, as
  `handle_packet` sends both (`protocol.c:122-142`); its csv output
  honours `-C`, as here.
- mic-98581, mic-98583: a port that hangs up fails a capture (exit 1),
  where sigrok-cli keeps running at a sample limit
  (`protocol.c:202-211`).
- mic-98581, mic-98583: with only a sample limit to end a capture, bytes
  enough for two frames that make no reading fail it after 30 s (exit
  1), and silence fails it after 6 h 10 min, past the manual's longest
  sample interval of 6 h. sigrok-cli waits for ever. A time limit or
  `--continuous` is not failed.
- mic-98581, mic-98583: warnings sigrok-cli does not have: no reading
  for 30 s, once per capture, in any mode; a capture that ends with no
  readings, which at a time limit still exits 0; and a real-time command
  that found no room.
- mic-98581, mic-98583: for a library client, each capture sends the
  real-time command at its first silence, where C sends it once per
  process (`protocol.c:189`); the receive buffer lasts one capture, and
  a second capture on an open port drops what queued in between.
- `tondaj-sl-814`: where sigrok-cli waits for ever on a silent meter, a
  capture asks again. It fails on a sample limit alone (5 s with no
  sample yet, 10 minutes after one), ends with a warning at a time
  limit, and warns once with no limit. A stray byte costs one reading,
  where sigrok-cli reads nothing more.
- `hp-59306a`: a setting fails if the connection has closed within 100 ms of the command ("It may
  not have reached the device, and where its relays lie is not known"), even if the device took
  it first. A later close passes.
- `ipdbg-la`: a capture has a header, so sigrok-cli's output path sees it; stock
  libsigrok sends none and sigrok-cli prints nothing. A port in `conn=` must be a
  number, where `getaddrinfo` also takes a service's name.
- `beaglelogic`: an answer that is no number fails the open; a silent server fails
  after 3 s on an answer, and a silent stream fails a limited capture (`--samples`,
  or `--time`, which is a sample limit here) at twice the buffer's time plus 30 s
  with no sample yet, and at 10 minutes or more after one, with a warning first.
  A refused `sampleunit` or `triggerflags` is asked back, and the capture goes on
  when the module holds what was wanted. A closed connection fails the capture.
  A limit counts samples sent, in whole samples, and a trigger uses the stream's
  width. `samplerate` reads back what the module keeps, with a warning, and a rate
  past 32 bits is refused. `limit_samples` reads back what was set after a
  continuous capture. A port in `conn=` must be a number.
- `hp-3457a`: where sigrok-cli waits for ever on a silent meter over TCP, a capture
  fails on a sample limit (60 s with no sample yet, 10 minutes after one) and warns once
  with no limit. An answer in pieces is one answer; bytes nobody asked for are dropped
  with a warning. `--get nplc` fails when the meter did not say its time. A stop ends a
  capture, where sigrok-cli segfaults. Every capture after an open selects its
  terminals.
- `rigol-dg`: a value the generator would clamp is refused and nothing is sent:
  frequency and phase out of the table, a pulse duty outside 0.001 to 99.999 %, and
  amplitude, offset or duty outside what the instrument says for `X? MIN` and `X? MAX`,
  asked just before. `pattern=` sends `SOURn:FUNC x`, which keeps frequency, amplitude
  and offset; sigrok-cli sends `SOURn:APPL:x`, which puts the output at 1 kHz and
  5 Vpp. A reading that isn't a number, or a short answer, is no value. A capture asks
  the counter again past a timeout, for 30 s before its first reading and 10 minutes
  after, where sigrok-cli ends at the first timeout with exit 0.
- `siglent-sdl10x0`: a setpoint outside the load's range, or with more than three
  decimals, is refused before any `-c` goes out, so `-c current_limit=50:enabled=on`
  sends nothing. `--get ocp_threshold` gives the number, where sigrok-cli fails.
  `regulation` takes CURRENT, VOLTAGE, POWER and RESISTANCE as well as CC, CV, CP and
  CR, and refuses `Unknown`. A capture waits for a late answer, where sigrok-cli ends
  with exit 0 at 100 ms, and an answer that isn't whole resyncs the line.
- `yokogawa-dlm`: a capture reads what the scope holds, one frame; `--frames N` with N
  > 1 warns. `-C` changes the scope's own displays and logic pod at once, as
  sigrok-cli does. A timebase or volts-per-division answer is matched within 1% or
  refused, where sigrok-cli truncates it. The waits add ten divisions of the timebase.
- `siglent-sds` reads a waveform to its end, where sigrok-cli aborts, segfaults or
  hangs on any with samples; an E series takes a single shot and `DAT2`. A slope after
  a source goes to `C2:TRSL`. The first `vdiv` is 500 uV. `Kpts` means 1000.
  `:INR?` 0 is a wait, not a refused start. A frame limit over logic channels is
  honoured.
- `-w` (`--wait-trigger`) writes nothing before the trigger: the output starts at the
  trigger, as sigrok-cli's manual says ("Don't output any sample data ... before the
  trigger", `sigrok-cli.1:267-272`) and as its code did until the 2014 output rework
  (`2be182e^:sigrok-cli.c:879-881`, then `6709a69`/`b4d72c2`). sigrok-cli 0.7.2 now
  holds back only what goes to decoders and its sample count (`session.c:403`), so its
  output modules get every sample and it warns "Device only sent N samples.". So
  `--samples 100 -t D0=r -w` writes 50 samples with no warning, and `csv:trigger=true`
  writes the trigger row on. `-w` with no `-t` is refused, as it would write nothing.
- `fluke-45`: oxrok waits for each command's prompt before the next, where sigrok-cli
  sends on the answer's line end, so a slow meter's answers stay with their questions.
  Overload is +inf or -inf, where sigrok-cli prints 1 GV; dB Power is in watts, and
  MIN, MAX, HOLD, REL and dB go on the primary display only. A refused or lost `VAL1?`
  is no sample, where sigrok-cli crashes. A silent meter fails a sample-limited capture
  at 30 s, or 10 minutes after a sample, where sigrok-cli waits for ever.
- `lecroy-xstream`: a block with `ALL,` ahead of it, the manual's trigger sources and
  a late line end are taken, where sigrok-cli refuses or hangs. Volts are volts, and
  the offset is subtracted, as the manual says. `--time`, `--samples` and
  `--continuous` are refused, as in sigrok-cli.
- `gwinstek-gds-800`: a failed capture exits 1 where sigrok-cli exits 0. A scale or
  size that is no number is refused, not read as 0 V; a scale off the manual's steps
  warns; a silent scope waits with a warning until a first block, and fails after 10
  minutes once one has come. A start with every channel off is refused.
- `scpi-pps`: a set point more than 10% outside its output's range is refused before
  any `-c` goes out, and `enabled=on` goes last. An answer cut short on TCP or serial
  is no reading, and the line is found again with `*IDN?`.
- `hameg-hmo`: a capture's analog samples are printed, where sigrok-cli prints none
  (`sr_analog_init` clears them). `--frames N` gives N frames. A block that pauses
  partway is waited for, where sigrok-cli on a serial line cuts it at 1 s.
- `scpi-dmm`: a slow reading is waited for, where sigrok-cli ends at the first timeout
  or, over TCP, waits for ever; an empty answer is no reading, where sigrok-cli reads 0;
  the close after `--show`, `--get` and `--set` sends `SYST:LOC`; a range that is not a
  number or AUTO/MIN/MAX/DEF is refused, where sigrok-cli sends it as typed.
- fluke-dmm: a 199B's readings carry AC, DC and diode (`1.5 V DC`),
  where sigrok-cli prints `1.5 V`: `fluke-190.c:171` sends no flags.
- fluke-dmm: a line of 255 bytes or more with no CR is dropped and the
  capture goes on, where sigrok-cli stops reading for good.
- fluke-dmm: a port that is gone fails a capture (exit 1), where
  sigrok-cli retries each second for ever.
- fluke-dmm: a 28x line of two fields gives no sample, where sigrok-cli
  reads past its array and crashes depending on the heap
  (`fluke-28x.c:196`).
- fluke-dmm: a write that finds no room logs a warning, where sigrok-cli
  says nothing.

## What sigrok-cli does not have

Flags and subcommands of oxrok's own. `oxrok --help` and
`oxrok SUBCOMMAND --help` have every flag; a subcommand comes first, and
no sigrok-cli flag goes with one.

- `--strict`: a warning fails the run, at any `-l` (above).
- `--udev-rules`: prints the udev rules for the USB devices the drivers
  open, the text of `contrib/60-oxrok.rules`, and exits.
  [USB.md](USB.md#troubleshooting) has where it goes and the access
  policy file beside it.
- `oxrok firmware`: the vendor firmware the drivers load, which oxrok
  does not ship.
  - `oxrok firmware list`: every file, installed or missing, and the
    package it comes from.
  - `oxrok firmware fetch WHAT...`: downloads the vendor's software and
    extracts the files from it on this machine. `WHAT` is a package id,
    a firmware file name or a driver id; `--all` takes every package
    that can be downloaded. A package that cannot is not fetched: its
    instructions are printed and the command exits 1.
  - `oxrok firmware import WHAT PATH...`: the same from installers,
    archives, folders or firmware files you have, for what is behind a
    vendor login or on a CD. One package at a time.
  - `oxrok firmware info WHAT`: a package's files, its source and how to
    get it.
  - `--dir DIR` installs there instead of the user's firmware directory
    (`OXROK_FIRMWARE_INSTALL_DIR`, or `oxrok-firmware` under
    `XDG_DATA_HOME`, which is `~/.local/share` when it is not set), and
    `-l LEVEL` is the log level; both go with any of the four.

  A capture that misses a firmware file names the command that gets it,
  and on a terminal asks whether to download it.
- `oxrok mcp`: a Model Context Protocol server over stdio, for LLM
  agents. [MCP.md](MCP.md) has its flags (`--read-only`,
  `--no-hardware`, `--no-cli`, `--tools`, `--drivers`, `--allow-path`,
  `--max-memory`, `--timeout`, `--list-tools` with `--json` or
  `--markdown`, `--instructions`, `-l`) and its tools.

## Exit status

(Where a driver's failure has more to it, its line above says.)

0 when the run did what was asked; 1 otherwise, with the reason on stderr
at any `-l`. A capture that started has failed when it ended for any reason
other than

- a limit being met (`--samples`, `--time`, `--frames`), also when all that
  fails afterwards is the way back to idle (ikalogic-scanalogic2,
  sysclk-lwla);
- a stop asked for: Ctrl-C, a device's own cancel button (pickit2), and for
  a library client a stop through the session;
- the natural end of the device's data: a stored download that came whole
  (ols: silence once the board has sent what it holds, or anything under RLE,
  where what it sends says nothing of the samples; a board that goes quiet
  with less fails).

So these fail: a device that leaves, a read or write error that ends the
capture, a poll or retry limit giving up, a bound on silence that ends a
capture whose limit was not met, a stream with no limit that runs out
(saleae-logic-pro), and an output that can no longer be written (a full disk).
Errors a driver retries past or only warns about do not. A reader that goes,
`oxrok ... | head`, stops the capture as Ctrl-C does: exit 0, where sigrok-cli
dies of the signal. oxrok does not read stdin, where sigrok-cli takes any key or its end as a stop:
`--continuous` ends on a signal, a failure or a reader that goes. With `-i` there is
no capture, but an output that can no longer be written exits 1 with
`output: WHY` all the same.

A failed capture says so on one line, the last one it writes:

    capture failed: device disconnected

with the driver's own error after the colon. All the rest is as after any
capture: what came before the failure is written and flushed, the output is
closed, whatever the output module writes at the end goes out (an srzip has
its file, a partial one), `Device only sent N samples.` is said, `--strict`
says its count of warnings, and with an output switched on by `-c` the line that says it was left on comes too. A
capture that failed before any data leaves the output as a capture of no
samples leaves it, and exits 1 all the same. A capture a device refuses to
start, or options it refuses, are not this: they print their error as they
always did, with no `capture failed:`, and exit 1. A stop wins over a failure
that comes after it: such a run exits 0.

A library client gets the same from `Session::run`, after the consumer
has had every packet, `Packet::End` included: `Err(Error::CaptureFailed(why))`,
with `why` the first device's failure. The consumer has also seen
`Packet::Failed(why)` at the place in the feed where it happened, as has
anyone reading a `PacketSink` without a session. A device whose thread dies
with no end (a panic) counts as failed, and the consumer gets an end for it.

## Not available yet

- `--protocol-decoder-jsontrace`. Python decoders need the `rustpython`
  or the `python` build feature; `docs/DECODERS.md`.
- `-T` (transform modules), `--list-supported-wiki`, the `gnuplot` and
  `scale` options of the `csv` output.
- The `csv` input and the other long tail input modules (ChronoVu LA8,
  STF, Trace32, ISF, WAV, LogicPort .lpf).
- Drivers libsigrok does not have either: every `src/hardware` driver
  of libsigrok is ported, and the ones proposed upstream that never
  landed are under "Upstream pull requests" in `docs/ROADMAP.md`.
