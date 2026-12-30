# Changelog

All notable changes to oxrok are listed here. The format follows Keep a
Changelog and the project uses semantic versioning. Until 1.0 a minor
release may change the library API.

## [Unreleased]

### Added

- `logic-boole-16`: the Near Field Supply Logic Boole 16 (#195), a
  16-channel logic analyzer of 200 MS/s on a Cypress FX3 and a Spartan-6,
  with a trigger of up to four stages in its FPGA and a threshold for each
  pod of eight inputs. It is a port of the C driver the board's maker
  wrote, which oxrok's oracle carries. The board keeps nothing without
  power: a scan that names the driver (`-d logic-boole-16`) loads the
  FX3's firmware, and the open loads the FPGA's design. A scan of every
  driver leaves an FX3's boot loader alone, as `04b4:00f3` is every
  FX3's, so the board is listed there only once its firmware runs.
  oxrok ships neither file (`docs/DEVICES.md`).
- `Driver::scan_unnamed`, what a scan of every driver asks of a driver
  in place of `scan` with no options: for a driver whose scan changes a
  device that may not be its own.

## [0.3.0-alpha.10] - 2026-12-18

The tenth pre-release of 0.3.0, four days after the ninth. It carries one
fix: `wch-ch32h417-libusb` reported no threshold until a capture set one,
and a frontend that clamps what a device reports onto its range read that
as the bottom of it, so a fresh WeAct Studio Logic Analyzer V2 was probed
at 0.6 V — below the 3.3 V its logic runs at. The driver now reports
1.5 V until one is set.

### Fixed

- `wch-ch32h417-libusb` reports 1.5 V as `voltage_threshold` until a
  capture sets one, not 0 (#191). The C driver leaves it at 0, which is no
  voltage on either board and means only that nothing has been written
  yet; oxrok-ui clamps what a device reports onto its listed range, so the
  0 became 0.6 V, the bottom of the V2's 0.6-1.5 V, and a capture ran at
  it. A new user's first capture therefore probed at the one level least
  likely to work. 1.5 V is the top of that range and right for 3.3 V
  logic, and lies inside the original board's 0.8-2.3 V. Nothing is sent
  for it: `get` stays pure, so the board keeps whatever the firmware left
  until a capture sets one, as before. The firmware never answers for its
  own DAC (`a5` is unused by both drivers), so what it holds after
  power-on is unknown and 1.5 V is a choice, not a reading; the roadmap
  records what would settle it.

## [0.3.0-alpha.9] - 2026-12-14

The ninth pre-release of 0.3.0, nine days after the eighth. Its
headline is a new driver, `px-logic`, for the PX Logic 32 and the
Logic 16 Pro, Plus and Base; it has run only on the emulator, never on
an analyzer. Its firmware comes from the vendor's PXView software, which
oxrok does not ship: `oxrok firmware fetch px-logic` downloads it, from
the package that oxrok-firmware-fetch 0.2.2 adds. The drivers now log
under their driver id, a change for a library user who filters log
records by module path, and the release fixes `rigol-ds` on a serial
port (#135) and five protocol decoders that panicked or hung on unusual
input.

### Added

- The `px-logic` driver: the PX Logic 32, Logic 16 Pro, Logic 16 Plus and
  Logic 16 Base logic analyzers (`16c0:05dc` with the manufacturer string
  `PX`, `1a86:5237` with older firmware), asked for in #37. Up to 1 GHz,
  the analyzer's trigger with its external input, the input threshold,
  the one sample filter, the clock edge and two PWM outputs. It is a port
  of the driver dogtopus wrote and proposed to sigrok in pull request 284,
  from the vendor's PXView and their own protocol notes, which the
  oracle's fork now carries, and has met only the emulator: 145 cases
  (`tools/emu/px-logic.sh`), 133 of them the same under sigrok-cli in
  output and USB transactions. It needs three firmware files from the
  vendor's PXView software, which oxrok does not ship and
  `oxrok firmware fetch px-logic` downloads (`docs/DEVICES.md`), and looks at the MCU firmware before it writes it:
  a vendor image of another version than the driver speaks to is
  refused, and an unknown file is written once for an analyzer, not at
  every scan.
- The `oxla` emulator cases run (#137): 138 goldens in `tests/emu/oxla`,
  written from oxrok on Linux and each read, as there is no C driver to
  compare with.

### Changed

- The drivers log under their driver id instead of their Rust module
  path: `oxrok: err: bkprecision-1856d: ...`, which was
  `oxrok: err: oxrok::drivers::bkprecision_1856d: ...`. A module that
  serves several ids logs under its own name (`serial-dmm`,
  `scpi-pps`, `uni-t-dmm`), and baylibre-acme's GPIO helpers under
  `gpio`, as libsigrok's `LOG_PREFIX` has them. Moving code between a
  driver's modules no longer changes what it prints. This breaks a
  logger that a library user filters by module path
  (`oxrok::drivers::...`): `Record::target` is now the driver id, and
  `Record::module_path` still gives the module. The rest of oxrok
  keeps its module paths as targets.
- `Cargo.lock`, which `cargo install --locked` builds with, takes
  serde_json 1.0.157, clearing RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
  RUSTSEC-2026-0659, and moves off the yanked serde 1.0.229 and
  owned_ttf_parser 0.25.1.

### Fixed

- `oxrok firmware fetch oxla-tn20k` downloads the `oxla-tn20k`
  bitstreams, as 0.3.0-alpha.2 said it would: oxrok depends on
  `oxrok-firmware-fetch` 0.2.2, whose registry has the package (with
  0.2.0 the fetch knew no such id), so `--list-firmware` lists the
  driver's files and a missing one names the package.
- `-P DECODER --show` prints "None." under each empty list (input and
  output IDs, tags, annotation classes and rows, binary classes,
  options), as sigrok-cli does; only the channel lists did. `-P
  eeprom24xx --show`, which has no outputs, differed from sigrok-cli.
- `-P uart` clears the data bits of a frame that a break ended part way
  through at the next start bit, as libsigrokdecode does. They were kept,
  so the next word had more bits than `data_bits`: a value over 0xff, and
  over 32 bits a panic on the shift.
- `-P uart,midi` reports an error for a word over 0xff taken as the
  status byte (a UART of 9 data bits), where libsigrokdecode raises
  RecursionError; the decoder thread recursed without end, a hang. As
  for any error of a stacked decoder, it is logged and decoding goes on.
- `-P arm_etmv3` takes a branch address of ten and more bytes as
  libsigrokdecode does, keeping the low bits; the shifts overflowed, a
  panic with overflow checks.
- `-P usb_signalling,usb_packet` takes a DATA packet whose data is not a
  multiple of 8 bits with a short last byte, as libsigrokdecode does; it
  panicked on the slice.
- `-P ir_rc6` ends with an error on a package of a single bit of 1,
  where libsigrokdecode raises IndexError; it panicked on the index.
- SCPI on a serial port keeps the bytes of an IEEE 488.2 block whole: a
  read that ended on the samples 0x0a 0x0d took them for a line end and
  dropped the 0x0d, so `rigol-ds` on a serial port lost a sample, and
  one that ended on a 0x0a ended the block early. Only a line end after
  the block's length counts, where libsigrok drops the byte too (#135).

### Known issues

- `px-logic` has met only the emulator, built from the C driver and the
  vendor's protocol notes; no PX Logic analyzer has run it yet. 12 of
  its 145 emulator cases differ from sigrok-cli, each marked with what
  the C driver does there in `tools/emu/px-logic.sh`.
- The open issues of the 0.3.0 milestone still stand: a stop or a close
  can hang in 39 drivers when nobody reads the queue (#134), and the
  breaking API changes are still to be decided, before 0.3.0 or in 0.4
  (#138).

## [0.3.0-alpha.8] - 2026-12-05

The eighth pre-release of 0.3.0, on the same day as the seventh. It
changes nothing in the crates or in oxrok-ui: it is the first release
published to crates.io by the release workflow instead of by hand.

### Changed

- Publishing a GitHub release now publishes `oxrok` and `oxrok-ui` to
  crates.io from the `crates.io` workflow, through crates.io trusted
  publishing; no token is kept in the repository. A version already on
  crates.io is skipped, so the workflow can be run again by hand.
- `docs/RELEASING.md` covers the whole release, from the release pull
  request to the website update.

## [0.3.0-alpha.7] - 2026-12-05

The seventh pre-release of 0.3.0, a day after the sixth. The WeAct
Studio Logic Analyzer V2 (`wch-ch32h417-libusb`) has now run on the
board, and two fixes for it are in: it no longer drops out of
oxrok-ui's device list, and oxrok-ui can start a capture on it. The
Fedora package now includes oxrok-ui.

### Added

- The Fedora package (COPR) ships `oxrok-ui` as a sub-package: the
  Rust/egui logic analyzer, built on oxrok, runs the protocol decoders
  on the built-in RustPython, so no Python installation is needed.

### Fixed

- The UI (oxrok-ui) no longer fails to begin a capture on a device
  whose current logic threshold lies outside the range it lists. The
  WeAct Studio Logic Analyzer V2 reports its unset threshold as 0 V
  while listing 0.6-1.5 V; the UI showed and sent that 0 V, which the
  board refuses ("voltage_threshold Input Level value out of range").
  The current is now kept on the range the device lists, and a
  remembered threshold is kept only while it lies on that range.
- `wch-ch32h417-libusb` and `sipeed-slogic-analyzer`: a scan no longer
  keeps the device claimed. oxrok-ui scans again every 2 s while it
  keeps the last scan's devices, so the next scan found the board busy
  and the WeAct Studio Logic Analyzer V2 flapped in and out of the
  device list. A scan now only reads the serial number; the open claims
  the board.

### Changed

- `wch-ch32h417-libusb` has run on a WeAct Studio Logic Analyzer V2
  (issue 116). Before, it had only run on an emulator model built from
  the vendor's C driver. The original CH32H417 board's ADC mode has
  still run only on that model.

### Known issues

- The open issues of the 0.3.0 milestone still stand: a stop or a close
  can hang in 39 drivers when nobody reads the queue (#134), and
  `rigol-ds` on a serial port can lose a byte of a binary block (#135).

## [0.3.0-alpha.6] - 2026-12-04

The sixth pre-release of 0.3.0, a day after the fifth. No changes to
the oxrok crate. The UI (oxrok-ui) moves into this repository, and the
release carries its packages (macOS .dmg, Linux AppImage, Windows
installer) alongside the oxrok archives, where before they were in the
separate oxrok-ui repository.

### Changed

- The UI (oxrok-ui) is now a workspace member in `ui/`, released
  together with oxrok. The GitHub release carries its packages (macOS
  .dmg, Linux AppImage, Windows installer) alongside the oxrok
  archives; before, they were in the separate oxrok-ui repository.

## [0.3.0-alpha.5] - 2026-12-03

The fifth pre-release of 0.3.0, three days after the third. It lets
`sipeed-slogic-analyzer` set `continuous`, and fixes the wrap of a very
large sample limit in that driver, in `intronix-logicport` and in
`sysclk-lwla`.

### Added

- `sipeed-slogic-analyzer`: `continuous` can be set. Set, a capture runs
  until it is stopped whatever the sample limit; a sample limit set after
  it ends that. A client that offers a continuous mode through the key
  (oxrok-ui) now uses it on a SLogic.

### Fixed

- `sipeed-slogic-analyzer`: a sample limit large enough for the count of
  its bytes to pass 64 bits (2^62 samples with 4 channels, which oxrok-ui
  sets for a continuous capture) no longer ends the capture after one
  transfer with "the capture ended with 65528 of 4611686018427387904
  samples". The pre-trigger share of such a limit no longer wraps either.
- `intronix-logicport`, `sysclk-lwla`: the pre-trigger share and the
  duration of a very large sample limit no longer wrap.
- `wch-ch32h417-libusb`: the WeAct Studio Logic Analyzer V2 no longer
  drops out of oxrok-ui's device list every other scan while it is
  plugged in. The scan kept interface 0 claimed in the device it
  returned, so a rescan with that device still listed could not claim
  it and found nothing. The scan now reads the serial number and closes
  the board again, and the open claims it. The C driver keeps the claim
  from its scan.
- `sipeed-slogic-analyzer`: the scan no longer keeps the analyzer open
  in the device it returns; the open opens it again.

## [0.3.0-alpha.3] - 2026-11-30

The third pre-release of 0.3.0, four days after the second. It brings one
driver, `sipeed-slogic-analyzer`, for the Sipeed SLogic16 U3 and SLogic32
U3, USB 3 logic analyzers that stream up to 400 MB/s. It is not in
sigrok, and it has run on one SLogic16 U3, on macOS only (see Known
issues). Nothing else changes for a user of the command line.

For library users, `usb::Speed`, `Transport::link_speed`,
`Transport::clear_halt` and `BulkStream::set_depth` are new, each with a
default, so a `Transport` or a `BulkStream` written outside the crate
builds as before. `usb::record::Fixture` has a new field (see Changed).
The two breaking changes still open for the stable 0.3.0 are not in this
release (see Known issues).

### Added

- The `sipeed-slogic-analyzer` driver, for the Sipeed SLogic16 U3
  (`359f:3031`; 16 channels at 200 MHz, 8 at 400, 4 at 800) and SLogic32
  U3 (`359f:3032`; 32 channels at 200 MHz, down to 4 at 1400), with their
  adjustable threshold and a single stage trigger on the host. It is not
  in sigrok: it follows the vendor's driver, proposed in sigrok pull
  request 275. An emulator model and 93 cases check it against that
  driver, on a USB 2 link only. It ran on one SLogic16 U3 on macOS,
  beside that driver: every sample right up to 320 MB/s, some lost at
  the full 400 MB/s under either driver, which the driver's own option
  `transfer_size=64m` all but ends; a firmware of 2025-12 needed an
  update, and the driver warns of one that old with the address of the
  vendor's update tool (`docs/DEVICES.md`). The SLogic8 U2 and Combo 8 are not
  supported.
- What a user of that driver meets: the rates offered follow the USB
  link, which the device's name shows (`(5G) SLogic16 U3`; on a USB 2
  port 16 channels stop at 20 MHz); the channel mode is the narrowest
  of 4, 8, 16 or 32 channels that has the highest channel enabled, and
  `logic_channels` sets it too; a firmware older than the driver is
  known to work with gets a warning as the device is opened; and a
  capture whose output is slower than the analyzer fails and says so
  once 512 MiB of samples wait in memory, where it would have holes
  (see Known issues).
- The udev rules (`--udev-rules`, `contrib/60-oxrok.rules`) have the two
  analyzers.
- `Transport::link_speed`, the speed the host says a device's link came up
  at, as a `usb::Speed`, kept in a fixture's `device` line as
  `speed=NAME`; `Transport::clear_halt`, which clears an endpoint's halt
  as `libusb_clear_halt()` does; and `BulkStream::set_depth`, for a
  driver that queues as many transfers as its capture needs and no more.

### Changed

- For library users: `usb::record::Fixture` has a new field, `speed`, the
  link's speed a recording holds. Code that builds one as a struct
  literal needs it.
- A build from a checkout of the repository uses Rust 1.100.1. The
  minimum supported version is 1.95 as before.

### Known issues

- `sipeed-slogic-analyzer` has run on one SLogic16 U3, on macOS, on the
  analyzer's own test pattern: not on Linux or Windows, not on a
  SLogic32 U3, and with no signal on the inputs, so the threshold is
  unchecked. At the full 400 MB/s (200 MHz with 16 channels, 400 with 8,
  800 with 4) samples are lost in places, about 30 gaps in a second,
  under the vendor's driver too, unless `transfer_size` is tens of MiB.
  On Linux at most 8 MiB of transfers are queued, and whether that holds
  400 MB/s is not known; the emulator attaches at USB 2 speed, so the
  rates of a USB 3 link have unit tests only there.
- A `.sr` file is written at 55 to 187 MB/s, slower than a SLogic16 U3
  sends (#146): at its higher rates a capture into one fails once
  512 MiB wait in memory. A lower `samplerate`, fewer channels or
  `-O binary` keeps up.
- A close can still wait for ever on a packet queue nobody reads with 39
  drivers, `fx2lafw`, `raspberrypi-pico`, `kingst-la2016` and
  `dreamsourcelab-dslogic` among them (#134; the roadmap's Shutdown
  section names them all). The command line and `Session` always read
  their queue: it is a client of the library that drives a `Device`
  itself that can see it. The command line still closes its device only
  when a run ends well.
- With `demo` and `serial-dmm`, a reader that stops reading for more than
  half a second after a stop (an output into a blocked pipe, a slow
  Python decoder) loses the end of the capture without a message.
- `rigol-ds` on a serial port loses a byte of a waveform when a read
  of it ends in a line feed and a carriage return (#135). USBTMC and TCP
  are not touched.
- `wch-ch32h417-libusb` has never run on a board (#116), and `oxla` and
  `oxla-tn20k` have run on one Tang Nano 20K, on macOS only. The `oxla`
  emulator cases have never been run (#137).
- The checks of the `demo` driver, the formats and the decoders on the
  command line against sigrok-cli run only by hand, with `--oracle`
  (#136), and the `emulator` CI job still fails now and then for a race
  in the emulated USB host and is not required for a merge.
- Two changes that break library users are still open for the stable
  0.3.0 (#138) and are not in this release: defaults for
  `Device::enable_channel` and `Device::rename_channel`, and a typed kind
  of failure for a capture that fails.
- `-P uart` keeps the data bits of a frame that a break cuts short, as
  libsigrokdecode's decoder does, and they go into the value of the next
  frame, which is then wider than its data bits. `-P uart,midi` can
  run for ever on such a value, and with more than 32 bits the value is
  not libsigrokdecode's and a build with overflow checks panics in the
  decoder. The nightly fuzzing found both, on captures sampled slower
  than the bit rate, and still fails on them every night. Both are in
  0.2.0 and 0.3.0-alpha.2 too.
- The trigger hold-off is tested on the `demo` driver and in the
  software trigger's unit tests, not yet on an fx2lafw or a Pico board.

## [0.3.0-alpha.2] - 2026-11-26

The second pre-release of 0.3.0. It brings three drivers that are not in
sigrok: `oxla` and `oxla-tn20k`, for oxrok's own logic analyzer gateware
on a Sipeed Tang Nano 20K, and `wch-ch32h417-libusb`, for the WeAct
Studio Logic Analyzer V2, which has met only the emulator so far. A stop
or a close of a device whose packet queue nobody reads no longer waits
for ever in the core and in the first drivers. Fuzzing of the input
formats, the decoders and the meters' frame parsers found five bugs,
fixed here. It is the first release built by the rewritten release
workflow, with `SHA256SUMS` and a build provenance attestation of every
archive.

For library users, this release breaks more than a pre-release usually
does, on purpose, before 0.3.0 is stable: the core's enums are
`#[non_exhaustive]`, the drivers' `protocol` modules are private, and
`serial::UsbPort` has a new field (see Changed). `PacketSink::stopped_by`,
`Transport::usb_version`, `SoftTriggerLogic::arm_when_full` and
`ftdi::mpsse` are new. More breaking changes may come before the stable
release (see Known issues).

### Added

- The `wch-ch32h417-libusb` driver, for the WeAct Studio Logic Analyzer V2
  and the CH32H417 board it comes from (`1a86:5537`; 16 channels, 200 MHz
  over USB 3, 20 or 40 MHz over USB 2, an adjustable threshold, frames, the
  board's key and LED; the original board's ADC mode). It is not in
  sigrok: it follows the driver of the vendor's sigrok fork. It has never
  run on a board: an emulator model and 101 cases check it against that
  driver (`docs/DEVICES.md`).
- `SoftTriggerLogic::arm_when_full` and `SoftTriggerLogic::reset`, the
  vendor fork's soft trigger: no match until the pre-trigger samples are
  in, and a new start for each frame.
- `Transport::usb_version`, `bcdUSB` of the device descriptor without a
  transfer, kept in a fixture's `device` line as `usb=XXXX`.
- `PacketSink::stopped_by` and `PacketSink::stopped_by_within`, which
  tell a driver's sink of its device's stop flag, and `SEND_AFTER_STOP`,
  the half second a packet then waits for room (see Fixed).
- The `oxla` driver, for the oxla logic analyzer gateware on a Sipeed Tang
  Nano 20K (8, 14 or 16 channels, up to 270 MS/s, a two term trigger, run
  length encoding), on its serial port. It has no libsigrok counterpart.
  The channels, the memory and the capture clocks come from the device;
  `samplerate` sets the nearest rate one of its clocks gives. Checked on
  a board against the gateware's own tool (`docs/DEVICES.md`), with an
  emulator model whose cases are not run yet. A bitstream that describes
  itself (release 0.2.0 of the gateware on) is asked for its clocks and
  its lowest divider; an older one is driven as the protocol document
  has it.
- The `oxla-tn20k` driver, which finds a Sipeed Tang Nano 20K on USB and
  makes it an `oxla` device with no port to name: when the board does not
  run the gateware, or runs another variant than `bitstream=` asks for,
  the bitstream is loaded into its FPGA over JTAG as the device is
  opened. The load is gone at power off and the board's flash is not
  written. The bitstreams are those of a release of oxrok's
  fpga-bitstreams, which `oxrok firmware fetch oxla-tn20k` downloads;
  what each is, and what board it is for, is read from the description
  beside it (`NAME.fs.json`), so the driver has no list of variants.
  With it come JTAG on an FTDI port in MPSSE mode (`ftdi::mpsse`) and the
  load of a Gowin GW2A (`drivers::oxla::gowin`). Run on macOS only.

### Changed

- `serde_json` is a dependency of the library with or without the `mcp`
  feature: the `oxla-tn20k` driver reads the descriptions of its
  bitstreams with it.
- A GitHub release appears with all of its archives or not at all: the
  release workflow runs on the pushed tag, refuses a tag that is not the
  version in `Cargo.toml` or has no changelog section, and fills a draft
  that is then published (`docs/RELEASING.md`). A release gains one
  `SHA256SUMS` beside the `.sha256` files, and a build provenance
  attestation of every archive, which `gh attestation verify` checks.
- The crate on crates.io holds the sources, the tests with their
  fixtures, the udev rules and the licences, and no longer the packaging,
  agent and planning files of the repository.
- For library users: `Error`, `Packet`, `Value`, `ValueKind`, `ValueList`,
  `DeviceClass`, `ChannelKind`, `FirmwareKind`, `TriggerMatch` and
  `core::session::Flow` are `#[non_exhaustive]`, so a variant can be added in a
  minor release. A `match` on one of them outside the crate needs a `_`
  arm.
- For library users: a driver's `protocol` module (its registers, its
  packets and their helpers) is private to the crate. A driver's `Driver`,
  its device, their constructors and its other modules are public as
  before.
- For library users: `serial::UsbPort` has a new field, `interface`, the
  number of the USB interface a port is of, where the system says. Code
  that builds one as a struct literal needs it.
- A build from a checkout of the repository uses Rust 1.100.0, which
  `rust-toolchain.toml` now names where it said `stable`. The minimum
  supported version is 1.95 as before, and the crate from crates.io
  builds with whatever toolchain is installed.

### Fixed

- A stop or a close of the `demo` device or of a `serial-dmm` meter no
  longer waits for ever when nobody reads the packet queue, which a
  client of the library that drives a `Device` with no `Session` could
  see. `PacketSink::stopped_by` gives a sink its device's stop flag: once
  it is set a packet waits half a second for room, and a reader that goes
  on reading gets every packet as before. The other drivers get it one by
  one.
- A serial port opens at a speed macOS has no constant for (3,000,000
  baud): the open failed with `Invalid argument`, as `tcsetattr` there
  refuses the termios it reads back after such a speed was set.
- `-I vcd` reads a file whose header has bytes that are not UTF-8 (a
  Latin-1 comment, say): the header's length was counted with each such
  byte as three, so the first value changes were dropped with the
  header, or the reader panicked on a short file.
- `-I vcd` reads a file whose `$timescale` is 0 as one that names no
  sample rate; it panicked on the division.
- `-I vcd` with `numchannels` skips a `$var` whose width does not fit a
  count; the sum it is compared with overflowed.
- `-P rgb_led_ws281x` on a line slower than the 50 us of a RESET gives
  the bit before each RESET as 0, as libsigrokdecode does; it gave 1.
- The UNI-T UT372's parser takes a byte over 0xf8 as no digit in a build
  with overflow checks too, where it panicked.

### Known issues

- A close can still wait for ever on a packet queue nobody reads with 39
  drivers, `fx2lafw`, `raspberrypi-pico`, `kingst-la2016` and
  `dreamsourcelab-dslogic` among them (#134; the roadmap's Shutdown
  section names them all). The command line and `Session` always read
  their queue: it is a client of the library that drives a `Device`
  itself that can see it. The command line still closes its device only
  when a run ends well.
- With `demo` and `serial-dmm`, a reader that stops reading for more than
  half a second after a stop (an output into a blocked pipe, a slow
  Python decoder) loses the end of the capture without a message.
- `rigol-ds` on a serial port loses a byte of a waveform when a read
  of it ends in a line feed and a carriage return (#135). USBTMC and TCP
  are not touched.
- `wch-ch32h417-libusb` has never run on a board (#116), and `oxla` and
  `oxla-tn20k` have run on one Tang Nano 20K, on macOS only. The `oxla`
  emulator cases have never been run (#137).
- The checks of the `demo` driver, the formats and the decoders on the
  command line against sigrok-cli run only by hand, with `--oracle`
  (#136), and the `emulator` CI job still fails now and then for a race
  in the emulated USB host and is not required for a merge.
- This is the first run of the rewritten release workflow (#139). Should
  an archive be missing or wrong, the release stays a draft.
- Two changes that break library users are still open for the stable
  0.3.0 (#138) and are not in this release: defaults for
  `Device::enable_channel` and `Device::rename_channel`, and a typed kind
  of failure for a capture that fails.
- `-P uart` keeps the data bits of a frame that a break cuts short, as
  libsigrokdecode's decoder does, and they go into the value of the next
  frame, which is then wider than its data bits. `-P uart,midi` can
  run for ever on such a value, and with more than 32 bits the value is
  not libsigrokdecode's and a build with overflow checks panics in the
  decoder. The nightly fuzzing found both, on captures sampled slower
  than the bit rate. Both are in 0.2.0 too.
- The trigger hold-off is tested on the `demo` driver and in the
  software trigger's unit tests, not yet on an fx2lafw or a Pico board.

## [0.3.0-alpha.1] - 2026-11-14

The first pre-release of 0.3.0. Every one of libsigrok's 87 hardware
drivers is now ported, 19 of them since 0.2.0. Triggers grew the most:
pulse widths, value ranges, or/and between two stages and a hold-off, on
host software triggers that are five to ten times faster, and more on
data that rarely matches. `oxrok firmware` downloads or imports the
firmware a device needs, `oxrok mcp` serves devices, captures and
decoders to LLM agents, and Linux gets udev rules and a Fedora package.

For library users, `oxrok::setup`, `oxrok::decode::{Radix, FrameStore,
Analyzer}`, `oxrok::core::firmware` and `oxrok::mcp` are new. `Trigger`,
`TriggerFeatures` and `TriggerDuration` gained fields and variants, so
code that builds them as struct literals or matches them exhaustively
needs an update (see Changed).

### Added

- A trigger hold-off: `Trigger::holdoff` is a number of samples the
  device takes before the trigger is armed, for a front end that wants a
  time before the trigger. A trigger fires on its first match, which is
  often in the first samples of an acquisition, with nothing before it;
  with the pre-trigger share as the hold-off, that share is there. The
  software trigger (`SoftTrigger`) keeps it, so `demo`, `fx2lafw` and
  `raspberrypi-pico` take it (`TriggerFeatures::holdoff`); other devices
  refuse a trigger that has one. Matching starts on the sample after the
  hold-off, and an edge from its last sample counts.
- `--udev-rules` prints the udev rules for the USB and HID devices the
  drivers open, from the drivers' own ids (`Driver::usb_claims`); USBTMC
  instruments are one rule by interface class. `contrib/60-oxrok.rules`
  is that output (`make udev-rules`), with `61-oxrok-uaccess.rules` and
  `61-oxrok-plugdev.rules` for the access policy.
- `packaging/fedora/oxrok.spec` and `.packit.yaml`: a Fedora package built
  from the vendored source tarball (`make vendor-src`), with the udev rules
  and the decoders on the system's CPython (`-f python`), and COPR builds
  through Packit: `main` into `mangelajo/oxrok` (Fedora, CentOS Stream 10
  and EPEL 10, x86_64 and aarch64), every pull request for Rawhide and
  CentOS Stream 10 on x86_64 (`packaging/README.md`).
- `oxrok firmware`: `list` shows the firmware drivers load and whether it
  is installed, `fetch` downloads the vendor's software and extracts the
  firmware on the user's machine, `import` does it from installers,
  archives or folders the user has, and `info` says where firmware comes
  from. A run that misses firmware names the command that gets it, and
  on a terminal asks to download it. The new `oxrok-firmware-fetch` crate
  holds the registry (every firmware file a driver loads, with pinned
  download hashes) and Rust ports of sigrok-util's extractors (Kingst,
  Saleae, Intronix, Hantek, LeCroy, Sysclk); `oxrok::core::firmware`
  re-exports it as `fetch` and adds what a front end's missing-firmware
  dialog needs: `take_missing_grouped` (the files drivers missed, grouped
  into `Missing` entries by package), `package_status`, `install_dir`
  (overridden by `OXROK_FIRMWARE_INSTALL_DIR`, which is searched too; a
  bundle's `OXROK_FIRMWARE_DIR` is never installed into), `source_of`,
  `note_missing` and `take_missing`. A fetch can be cancelled through
  `fetch::Progress::cancelled`. `--list-firmware` and the MCP
  `firmware_status` tool name each file's package and whether it can be
  downloaded. The crate lives in oxrok-util (`firmware/`), where it
  replaces the `sigrok-fwextract-*` scripts.

- `oxrok mcp`: a Model Context Protocol server over stdio, for LLM agents.
  Reference tools (`version`, `list_drivers`, `driver_info`, `list_decoders`,
  `decoder_info`, `list_formats`, `firmware_status`) and a `cli` tool that
  runs the command line; `--read-only`, `--no-cli`, `--tools` and
  `--list-tools`. The `oxrok::mcp` module behind the `mcp` feature.
  Device tools (`scan`, `open`, `close`, `describe_device`, `get_option`,
  `set_option`, `enable_channels`), captures into a store (`capture`,
  `capture_summary`, `list_captures`, `drop_capture`, `load_capture`,
  `export_capture`) and the data tools over them (`capture_logic`,
  `capture_analog`, `measure`, `find`, and `capture_view`, a window of a
  capture as a PNG or as its edges); `--no-hardware`, `--drivers`,
  `--allow-path` and `--max-memory`. Analyzers: a decoder stack over a
  capture whose frames are kept, paged, searched and counted, with raw
  values and a radix per request (`add_analyzer`, `analyzer_frames`,
  `analyzer_summary`, `analyzer_find`, `analyzer_binary`, `export_binary`,
  `analyzer_meta`, `capture_decode`, ...). Captures run on their own thread and grow in
  the store: `capture_start`, `capture_status` (with `wait` and progress)
  and `capture_stop`, open-ended without a limit; the data tools and
  analyzers work on a running capture; the memory budget covers captures
  and frames, stops a run that outgrows it and evicts finished captures
  first.
- `oxrok::decode::{Radix, FrameStore, Analyzer}`: the radix rules and the
  frame store from oxrok-ui, and a runner that keeps a stack's output per
  instance, over a complete capture or a live one (`Source::Live`), under
  a byte budget for its frames.
- `oxrok::setup`: the command line's setup code as a library module (driver
  specs, `-c` plans, `-C`, `-t`, limits, decoder stacks, `-I`/`-O` specs),
  shared with the MCP server. `oxrok::decoder_registry()` is every decoder
  of a build.
- Drivers: `hp-59306a`, `ipdbg-la`, `beaglelogic` (over its TCP server),
  `hp-3457a`, `rigol-dg`, `siglent-sdl10x0`, `siglent-sds`, `yokogawa-dlm`, `fluke-45`,
  `lecroy-xstream`, `gwinstek-gds-800`, `scpi-pps`, `hameg-hmo`, `scpi-dmm`,
  `baylibre-acme` (on an emulated sysfs tree in a user namespace),
  `asix-omega-rtm-cli` (through the vendor's program, emulated by a stand-in),
  `hp-3478a` (over a new GPIB transport, `conn=gpib/MINOR/PAD`),
  `hung-chang-dso-2100` (on a parallel port through ppdev),
  `mooshimeter-dmm` (over Bluetooth LE). Every libsigrok driver is now ported.
- SCPI over TCP: an answer ends at its line end, not at a short read, and the
  sockets keep alive.
- An emulator model of the Intronix LogicPort, against libsigrok pull request
  315, now part of the oracle.
- `tools/oracle-build.sh` builds the sigrok oracle of `--oracle` runs, whose
  libsigrok is now `oxrok/libsigrok` at a pinned commit: upstream with the
  drivers it never merged. It replaces the patch files of
  `tools/oracle-patches/`.
- The software trigger (`SoftTrigger`) takes value ranges and the two
  stage or/and combines. A device still takes only what it advertises:
  `demo` and `fx2lafw` take every `-t` extra, `raspberrypi-pico` one
  stage. `fx2lafw` uses it for triggers beyond level and edge stages,
  which still run libsigrok's soft trigger sample for sample, and now
  takes counts, durations, ranges and or/and. A range on its analog
  channel, or on a disabled channel, is refused.
- Pulse width triggers: `-t 'D0=f<50us'` fires on the falling edge that
  ends a high pulse shorter than 50 us, `D0=r<50us` on the rising edge
  that ends a low one, `D0=f>10us<50us` on a pulse between two widths and
  `D0=f>10us` at the end of a long one, in samples or as a time. The
  stage's levels and value range are those of the edge (`D0=f<50us,D1=1`),
  and a pulse whose start was not seen does not count. In the library
  `TriggerDuration` gains `Shorter` and `Between`, a duration on a stage
  with one rising or falling edge is the width of the pulse the edge
  ends, and `TriggerFeatures::pulse` says a device takes them. The
  software trigger does (`demo`, `fx2lafw`, `raspberrypi-pico`); the
  LogicPort keeps durations on levels only.
- `-w` with no `-t` is refused.
- A `-c enabled=...` dropped by a later `-c` of the same scope now warns,
  which fails a `--strict` run.

### Changed

- `TriggerFeatures` has two new fields, `pulse` and `holdoff`, `Trigger`
  one, `holdoff`, and `TriggerDuration` two new variants: struct literals
  without `..` and matches on the enum need them. A device with
  durations and no pulse widths now answers a duration on an edge
  (`D0=r>10`) with "Pulse width triggers not supported by device."
- The host software triggers are much faster with samples of up to 8
  bytes: each stage is matched as bit masks over the whole sample, with
  no allocation per sample, and with samples of 1, 2 or 4 bytes a word
  of them is tested at once and skipped when none can match, as are
  runs of equal samples. On an M1 Max libsigrok's matcher went from
  19-30 MS/s to 160-330 on data that matches all the time and to 1.8-4
  GS/s on data that mostly doesn't, and the general one from 27-53 to
  190-260 and 0.7-2.1 GS/s; on its efficiency cores, which are about a
  Raspberry Pi's, from 4-11 MS/s, below fx2lafw's 24, to 36-100 and
  150-1000 (`examples/trigger_bench.rs`).

### Fixed

- Host software triggers with 2 or 4 byte samples (fx2lafw with 16
  channels, Saleae Logic16, BeagleLogic): a multi stage trigger whose
  later stage failed on the first sample of a transfer read the rest of
  that transfer half a sample off, so it could fire on a pattern that
  never came. libsigrok's `soft-trigger.c` has the same step.
- SCPI over TCP: a stop and continue of the process (Ctrl-Z, `fg`) during
  a read no longer fails an open or a capture, and no longer cuts an
  answer that arrived during the stop.

### Known issues

- The `emulator` CI job failed on the two commits before this release,
  in a different shard each time: the emulated USB serial port goes away
  on the runner (`no tty for 1-1`, `could not put the tty back`) and the
  cases after it fail. It has not been rerun, so it is not yet known to
  be the runner alone.
- The trigger hold-off is tested on the `demo` driver and in the
  software trigger's unit tests, not yet on an fx2lafw or a Pico board.

## [0.2.0] - 2026-11-08

The first stable release. All 111 decoders of libsigrokdecode 0.5.3 now
have native Rust implementations; the Python host stays available, but a
native decoder wins on an id collision. Since `0.2.0-alpha.1`, the last
17 decoders are the SPI device set, the UART trace decoders, the USB
packet and request decoders, the 1-Wire network devices, `cfp`,
`eeprom93xx` and the OOK Oregon/VIS decoders. There are no library API
changes beyond the additions already described in `0.2.0-alpha.1`.

### Added

- Native protocol decoders: the last 17 decoders are ported, so all 111
  decoders of libsigrokdecode 0.5.3 now run as native Rust. The additions
  include the SPI device set, the UART trace decoders, the USB packet and
  request decoders, the 1-Wire network devices, `cfp`, `eeprom93xx` and
  the OOK Oregon/VIS decoders.

### Known issues

- A few timing-sensitive CI tests can fail on loaded runners and pass on
  rerun: `appa_55ii::tests::the_end_comes_after_the_port_is_back`
  (macOS/Windows), `formats_cli::csv_matches_sigrok_cli` (macOS) and
  `tcp_raw_cli::nothing_listening_is_no_device`. They are not in the
  decoder or release paths.

## [0.2.0-alpha.1] - 2026-11-07

This release is the decoder milestone. 94 of libsigrokdecode 0.5.3's
111 decoders now have native Rust implementations, each with an
in-process native-vs-Python parity test, and `-L` prefers the native
one. The remaining 17 still run unchanged through the Python host
(CPython or the built-in RustPython), so every `-P` id works; they land
in a later release. The checklist is `docs/NATIVE_DECODERS.md`; the one
documented divergence is `swd` with `strict_start=yes` and a line reset
before the first request.

The parity work also fixed shared runtime details: `Item::BigUint`
equality, `bytearray` and mutable-list item conversion, long wait
condition names, sample-rate delivery before `start()`, and SPI bitrate
rounding.


### Added

- Native protocol decoders: 105 of libsigrokdecode 0.5.3's 111 now have
  Rust implementations, each with an in-process native-vs-Python parity
  test and checklist entry in `docs/NATIVE_DECODERS.md`. The native set
  includes `can`, `jtag`, `swd`, `usb_signalling`, `usb_power_delivery`,
  `onewire_link`, `ir_nec`, `mdio`, `lpc`, `z80`, `parallel`, `ps2`,
  `lin`, `modbus`, `midi`, `avr_isp`, `spiflash`, the i2c stack
  (`i2cfilter`, `i2cdemux`, `eeprom24xx`), `gpib`, `ieee488`, and the
  timing/encoding set.
- Firmware dependencies: drivers declare the firmware and bitstream files
  they need, and `--list-firmware` prints them as JSON.
- Drivers: `center-3xx`, `colead-slm`, `gmc-mh-1x-2x`, `mic-985xx`, `teleinfo`,
  `tondaj-sl-814`.
- Emulated: `rigol-ds` on USBTMC, TCP and a serial port.

### Changed

- `*OPC?` is waited on for up to 30 s of silence, where it was asked 10
  times. A SCPI resource that fails to open is no device, with a warning
  that says why. After a timeout a SCPI port drains until quiet, so a
  late answer doesn't shift what follows, unless it is later than the
  drain.
- The libusb backend gives a kernel driver back only if it detached one.

### Known issues

- Two unrelated CI tests are flaky at this release: macOS
  `formats_cli::csv_matches_sigrok_cli` (an extra identical CSV row) and
  Windows `appa_55ii::tests::the_end_comes_after_the_port_is_back`
  ("there was no room for it"). They pass on reruns and are not in the
  decoder code.

## [0.1.0-alpha.2] - 2026-11-06

Still experimental, and still a pre-release: 25 of libsigrok's 87 drivers are
not ported, and most of what is here has never met its device.

**What has been checked how.** 63 driver modules, 55 of them new here. Four
have run on real hardware (`intronix-logicport`, `fx2lafw`, `rigol-ds`,
`raspberrypi-pico`), though `fx2lafw`'s upload and open order changed since
and were checked on the emulator only. Three have met a microcontroller
standing in for the device (`dcttech-usbrelay`, `microchip-pickit2`, the
`serial-dmm` family). **All the drivers listed below are emulator-verified and
have never run on hardware.** That means the same output and transactions as
libsigrok against a device model written from the C driver and public sources,
on the paths the cases reach, apart from the differences kept on purpose and
listed per device. It shows parity with libsigrok, not correct behaviour on a real
device: timing, real analog front ends and quirks the C relies on without
saying are not tested. The README has the table, with cases and C coverage per
driver.

### Upgrading

- A capture that fails exits 1 and says `capture failed: WHY` last on stderr,
  on every driver and port. sigrok-cli and earlier oxrok exit 0, so a script
  that relied on that sees a new failure (`docs/CLI.md`, "Exit status").
- Library: `Packet::Failed` is a new variant and `Packet` is not
  `#[non_exhaustive]`, so an exhaustive `match` stops compiling. A driver
  finishes an acquisition with `PacketSink::end`, and `Session::run` returns
  `Error::CaptureFailed` after the last packet. The rest of the library API
  moved too; none of it is stable before 1.0, and a dependency on
  `"0.1.0-alpha.1"` accepts this version on `cargo update`, so pin with `=`.
- Values oxrok refuses where sigrok-cli takes them: `0x10` and `3.3V` for a
  number, which `strtof` reads and oxrok does not, and a boolean in `-c` or
  `-d` that is not clearly on or off (`docs/CLI.md`).
- `-c` checks all its options before sending any, and sends `enabled=on` last.
  A range error is still found at send time, so a set point ahead of it has
  gone out.
- `conn=bt/...` is refused with a message: oxrok has no Bluetooth path, and
  RFCOMM goes through `/dev/rfcommN`.
- The UT32x thermometers are their own driver module, `uni_t_ut32x`, with the
  same id.
- `oxrok::pydecode` has a module per host, `cpython` and `rustpython`;
  `PyItem` stays the opaque item type of the CPython host, `RpItem` is the
  RustPython one.

### Drivers added

<!-- One line per driver id or family, in alphabetical order, as ports merge. -->

- `agilent-dmm`: Agilent and Keysight U12xx meters
- `appa-55ii`: APPA 55II thermometer
- `arachnid-labs-re-load-pro`: Re:load Pro load
- `asix-sigma`: ASIX SIGMA and SIGMA2
- `atorch`: Atorch meters and loads
- `atten-pps3203`: Atten PPS3203T-3S supply
- `bkprecision-1856d`: BK Precision 1856D frequency counter
- `cem-dt-885x`: CEM DT-885x sound level meters
- `chronovu-la`: ChronoVu LA8 and LA16
- `conrad-digi-35-cpu`: Conrad DIGI 35 CPU supply
- `devantech-eth008`: Devantech relay boards
- `dreamsourcelab-dslogic`: DSLogic family
- `fluke-dmm`: Fluke 8x, 18x, 199B and 28x meters
- `ftdi-la`: FTDI chips as logic analyzers
- `greatfet`: GreatFET One
- `gwinstek-gpd`: GW Instek GPD-2303S and 3303S supplies
- `gwinstek-psp`: GW Instek PSP supplies
- `hantek-4032l`: Hantek 4032L
- `hantek-6xxx`: Hantek 6022BE family
- `hantek-dso`: Hantek DSO-2090 family
- `icstation-usbrelay`: ICStation ICSE relay boards
- `ikalogic-scanalogic2`: IKALOGIC Scanalogic-2
- `ikalogic-scanaplus`: IKALOGIC ScanaPLUS
- `itech-it8500`: ITECH IT8500 and BK 8500 loads
- `juntek-jds6600`: Juntek JDS6600 signal generator
- `kecheng-kc-330b`: Kecheng KC-330B sound level meter
- `kern-ew-6200-2nm`: KERN EW and EG-N scales
- `kingst-la2016`: Kingst LA2016 family
- `korad-kaxxxxp`: Korad KA series supplies
- `lascar-el-usb`: Lascar EasyLog EL-USB loggers
- `lecroy-logicstudio`: LeCroy LogicStudio 16
- `link-mso19`: Link Instruments MSO-19
- `manson-hcs-3xxx`: Manson HCS-3xxx supplies
- `mastech-ms6514`: Mastech MS6514 thermometer
- `maynuo-m97`: Maynuo M97 and M98 loads
- `motech-lps-301`: Motech LPS-301 supply
- `norma-dmm`, `siemens-b102x`: Norma DM9x0 and Siemens B102x meters
- `ols`: Open Bench Logic Sniffer
- `p-ols`: Pipistrello OLS
- `pce-322a`: PCE-322A sound level meter
- `rdtech-dps`, `rdtech-rd`: RDTech DPS, DPH and RD supplies
- `rdtech-tc`: RDTech TC66C
- `rdtech-um`: RDTech UMxx meters
- `rohde-schwarz-sme-0x`: Rohde & Schwarz SME generators
- `saleae-logic16`: Saleae Logic16
- `saleae-logic-pro`: Saleae Logic Pro 16
- `deree-de5000`, `mastech-ms5308`, `peaktech-2170`, `uni-t-ut612`,
  `voltcraft-4080` and others (module `serial_lcr`): ES51919 and VC4080 LCR meters
- `sysclk-lwla`: Sysclk LWLA1034 and LWLA1016
- `sysclk-sla5032`: Sysclk SLA5032
- `testo`: Testo 435
- `uni-t-dmm`: the UT-D04 cable's raw USB route, 27 meters
- `uni-t-ut181a`: UNI-T UT181A meter
- `uni-t-ut32x`: UNI-T UT32x thermometers, on a serial line and on the CH9325
  cable, as a module of their own
- `zeroplus-logic-cube`: ZEROPLUS Logic Cube, 13 boards
- `zketech-ebd-usb`: ZKETECH EBD-USB load

### Known issues

- The emulator job in CI can lose a session: at this release `cem-dt-885x`'s
  model lost its emulator after an interrupt's close, and that model's later
  cases failed with it. It looks like the unlink race tracked in
  `docs/ROADMAP.md`, though its kernel line was not seen. It is in the test
  tooling, which is not in this crate. A few unit tests still fail under long
  stalls of the host (`docs/ROADMAP.md`), and `csv_matches_sigrok_cli` fails
  now and then.
- A demo capture with a trigger on an analog channel hangs.
- `-O csv` holds rows in memory when it falls behind, with all 13 of `demo`'s
  channels at 200 kHz, and makes up 0 for a channel absent from a packet.
- BLE units have no path (`conn=bt/` above).
- The libusb backend has only occasional emulator runs; the regular ones use
  nusb.
- `docs/CLI.md` lists the other differences from sigrok-cli, and
  `docs/ROADMAP.md` the open items.

### Added

- `-O null`, an output that discards.
- `conn=tcp-raw/HOST/PORT` for any serial driver.
- `oxrok::modbus` (Modbus RTU) and `oxrok::lcr`, the LCR meter parsers.
- The `emu` crate (`oxrok-emu`), not published: a USB/IP device server with a
  `DeviceModel` trait, attach and detach through Linux's `vhci-hcd`
  without the usbip tools, a transaction log in the fixture dialect
  and pedantic checks on what the host sends. The dcttech relay board
  is the first model; `tools/diffcli.sh --emu` runs sigrok-cli and
  oxrok against it and compares output and transactions
  (`docs/USB.md`). Its core is now the `vusb` crate, and
  `tools/diffcli.sh` needs `vusb-ctl`
  (`cargo install vusb-cli --version 0.2.1 --locked`).
- The `rustpython` feature: libsigrokdecode's Python decoders on a
  RustPython 0.6.0 interpreter built into the binary, with its
  standard library frozen in, so no Python installation is needed.
  Same output as the CPython host over 271 sigrok-test runs. With both
  features `OXROK_PYTHON=rustpython` selects it.
- `make dist` and the `Release binaries` workflow (run by hand, and on
  each published release, which gets the archives attached): static
  Linux binaries (musl, x86_64 and aarch64), macOS (x86_64, arm64) and
  Windows (x86_64), built with `rustpython`, with the libsigrokdecode
  0.5.3 decoders in `decoders/` next to the binary, and a vendored source
  tarball that builds offline; each has its third-party notices
  (`docs/LICENSING.md`).
- Python decoders are also looked for in `decoders` next to the
  executable.
- Installation notes for the `python` feature in the README and the
  crate documentation.
- `tests/libsigrok_parity.rs`: the value tables of libsigrok's own unit
  tests (sample rate, period and voltage strings, SI prefixes, unit
  strings, the binary input, module listings, the demo sample rate,
  triggers, version) run against oxrok.

### Changed

- Decoder threads have an 8 MiB stack.

### Fixed

- HID on Linux: the product string is the USB device's own, as hidapi
  reports it, not the kernel's joined "manufacturer product" name, so
  `dcttech-usbrelay` finds its board on Linux; `conn` is the hidraw
  node there, as under libsigrok, and `conn=/dev/hidrawN` is accepted.
- Periods take `ps` and `fs` like libsigrok, and a unit without digits
  (`-c timebase=ms`) is rejected instead of read as zero.
- A decoder channel mapped to a name that matches no channel no longer
  cancels the default mapping: as in sigrok-cli, the name is skipped
  with a warning and, when no name matched, every channel keeps its
  default.
- The native `spi` decoder takes word sizes above 64 bits; a 152 bit
  word came out as two 64 bit words with the rest lost. Integers wider
  than 64 bits pass between decoders and to Python intact instead of
  becoming floats.

## [0.1.0-alpha.1] - 2026-10-23

First publication, to claim the name on crates.io. Experimental; see
the README for what has been verified on hardware.

### Changed

- The LogicPort register map moved from `docs/LOGICPORT.md` into the
  driver's `protocol.rs`; the `hid_list`, `usb_interfaces` and
  `ftdi_probe` examples are gone, `OXROK_USB_RECORD` covers their use.
- One crate: the 21 workspace crates are modules of `oxrok` (`core`,
  the transports, `drivers::*`, `formats`, `decode`); the binary sits
  behind the default `cli` feature. The bench tool stays a separate
  unpublished crate in `hil/`.
- License: the whole workspace is GPL-3.0-or-later, as the sigrok code
  it ports; the MIT OR Apache-2.0 dual license is gone.
- The bits and hex outputs drop a trigger marker that falls in the last,
  partial line, as sigrok's do; serial devices and `rigol-ds` show no
  `conn` in `--show`, rational lists print one value per line and
  signed integer keys print their name alone, as sigrok-cli does.
- The reference for byte compatibility is now sigrok-cli 0.8.0-git with
  libsigrok 0.6.0-git: the CSV time column starts at 0 and the VCD body
  has a blank line after the definitions and two spaces after each
  timestamp. `-I` and `-O --show` print options as 0.8 does.

### Added

- `serial`: serial port transport with the sigrok `serialcomm`
  syntax and record and replay fixtures (`OXROK_SERIAL_RECORD`).
- `dmm`: multimeter packet parsers (FS9721, FS9922, DTM0660, Metex
  14 byte, VC-96, ASYC-II, M2110, UT71x, ES519xx, VC-870, RadioShack
  22-812, BM25x, BM52x, BM82x, BM85x, BM86x, QM1578, EEVblog 121GW,
  MS2115B, MS8250D, Meterman 38XR) and the `serial-dmm` driver with
  all 69 meter ids of libsigrok, one driver per meter as in sigrok.
- `scpi`: SCPI over USBTMC (`usb`), raw and Rigol TCP and
  serial ports, with the IEEE 488.2 helpers and a text fixture of
  commands and responses (`OXROK_SCPI_RECORD`). `usb` reports
  interface classes and endpoints.
- the `raspberrypi-pico` driver: the `raspberrypi-pico` driver for the
  sigrok-pico firmware, verified against sigrok-cli on a Pico.
- The 27 `uni-t-dmm` meter ids on the UT-D04 cable (over `hid/ch9325`),
  the UT372 parser, and the `uni-t-ut32x` thermometer driver.
- the `dcttech-usbrelay` driver and the `microchip-pickit2` driver,
  both over the HID transport; the PICkit2 thereby works on macOS too.
- the `rigol-ds` driver: the `rigol-ds` scope driver with all 61
  Rigol and Agilent models of libsigrok, verified on a DS1102E; frames as analog packets
  between `FrameBegin` and `FrameEnd`, which the analog output prints
  as `FRAME-BEGIN` and `FRAME-END` like sigrok-cli.
- `hid`: USB HID transport over `async-hid`, and serial over HID
  cables in `serial` (Brymen BU-86X, WCH CH9325, SiLabs CP2110,
  Victor), named `hid[/CHIP][/sn=SERIAL]` as in sigrok. Meters that
  come with such a cable scan without `conn=`. Verified against
  sigrok-cli with a Pico emulating the three cables.
- Trigger extras in the shared model and the `-t` grammar: occurrence
  counts (`D0=r*5`, consecutive `D0=r*5c`), durations (`D0=1>100`,
  `D0=1>50us`), value ranges on a channel group (`D0-D2=3..5`,
  `D0-D2=!7`) and two stage or/and combines (`D0=r|D1=r`, `D0=r&D1=r`).
  Devices advertise what they support with `trigger_features`; the
  software trigger takes counts and durations.
- LogicPort: all of the above in hardware, plus the options
  `clock_qualifier`, `sample_point` (FPGA images 0 to 5), `invert`,
  `frequency_channel` and the read only `frequency` counter. Bench
  sections for each; 60 checks.
- Workspace with `core`, `formats`, the `demo` driver and
  the `oxrok` command line tool; CI for Linux, macOS and Windows.
- Configuration model: the sigrok keys with their ids, names and value
  types, plus driver defined keys.
- Data feed packets, the `Driver` and `Device` traits with a per device
  acquisition thread, and a `Session` that fans packets out.
- Demo driver with the logic patterns `oxrok`, `random`, `incremental`,
  `walking-one`, `walking-zero`, `all-low`, `all-high`, `graycode` and the
  analog patterns `square`, `sine`, `triangle`, `sawtooth`, `random`,
  with amplitude, offset, averaging and frame limits.
- Outputs `bits`, `hex`, `ascii` and `analog`, byte compatible with
  sigrok-cli after the header line.
- Command line: `--scan`, `--show`, `-d`, `-c`, `-C`, `-g`, `-t` with
  several stages, `--samples`, `--time`, `--frames`, `--continuous`,
  `-O`, `-o`, `--get`, `--set`, `-L`, `-V`, `-l`.
- Session files (`.sr`): the `srzip` output writes them in one pass, and
  `-i file.sr` reads them, including analog channels. Files round trip
  with sigrok-cli in both directions.
- Outputs `vcd`, `csv` and `binary`, byte compatible with sigrok-cli.
- Inputs `vcd` (scalars, vectors, reals, scopes, `downsample`, `skip`,
  `compress`, `numchannels`, `samplerate_overwrite`) and `binary`;
  `-i FILE [-I module:options]` with format detection, `-C` on files,
  and `-i FILE --show` for a file's properties. `-I module --show` and
  `-O module --show` describe a module.
- `--strict`: warnings fail the run. File inputs stop at the first
  chunk that warned.
- `usb`: the `Transport` trait with a nusb backend (default) and
  a libusb backend (`libusb` feature, `OXROK_USB_BACKEND` to choose at
  run time), device enumeration with `bus.address` matching, and a
  text fixture format with `Recorder` and `Replay` transports.
- `ftdi`: FT232/FT245 vendor requests, baud rate encoding per
  AN_120, bit modes, pin and EEPROM reads, status byte stripping.
  Verified on a LogicPort with
  both backends on macOS; the recording is a replay test.
- the `logicport` driver: the Intronix LogicPort LA1034 with all its
  sample rates, state mode, compression, two trigger levels, frames and
  the threshold DAC. FPGA images load from the vendor's `.ccf` or from
  `.rbf` files found in the sigrok and oxrok firmware directories.
  Output matches the libsigrok driver byte for byte; two recorded
  sessions replay in CI.
- `OXROK_USB_RECORD=FILE` records any driver session; fixtures store
  large payloads as digests and tolerate repeated polls.
- `oxrok-hil`: the hardware bench, driven by the ESP32 signal generator.
- `docs/DRIVER_PORTING.md` and `docs/DEVICES.md`.
- `Transport::bulk_in_stream`: queued bulk reads on both backends,
  recorded and replayed like single reads.
- `ezusb`: FX2 firmware upload (raw or Intel HEX) and the wait
  for renumeration. `core::firmware` holds the shared lookup of
  firmware files.
- `core::SoftTrigger` and `PreTriggerBuffer`: host side triggers
  for streaming devices.
- Every Rust source names its sigrok counterpart and that file's
  copyright holders in a header comment; see `docs/LICENSING.md`.
- `docs/DRIVER_PORTING.md` grew with the fx2lafw and parity lessons.
- `tools/diffcli.sh`: runs the documented flows through sigrok-cli and
  oxrok and diffs them, with `--hw` for the LogicPort and fx2lafw cases.
- The demo device honours triggers through the software trigger.
- `fx2lafw`: `probe_names` scan option and `limit_frames`.
- `decode`: the protocol decoder runtime (decoder API with
  libsigrokdecode's `wait` semantics, instance threads, output
  routing) and `decoders` with native `uart`, `i2c` and `spi`
  decoders. The CLI
  gains `-P`, `-A`, `-B`, `-M`, `--protocol-decoder-samplenum` and
  `--protocol-decoder-ann-class`, `-P dec --show` and the decoder
  section of `-L`. Their output is identical to sigrok-cli's in every
  mode on synthetic captures.
- fx2lafw on macOS: the open after a firmware upload no longer fails
  with "interface not found"; the USB backend reconfigures and reopens
  the device when its interface is missing.
- Conformance fixtures from the bench: UART, I2C and SPI captures taken
  with the LogicPort from the ESP32, decoded identically to sigrok-cli.
- Stacked decoders (`-P i2c,eeprom24xx`), synchronous as in
  libsigrokdecode, and `pydecode` behind the `python` feature of
  the CLI: libsigrokdecode's Python decoders run unchanged on the same
  runtime through PyO3. All 112 upstream decoders load; the checked
  ones print what sigrok-cli prints.
- the `fx2lafw` driver: Saleae Logic clones, USBee, Cypress FX2 and
  sigrok FX2 LA boards, 8 or 16 channels, with the firmware upload and
  the software trigger. Verified on a Saleae Logic clone: firmware
  upload, 60 s at 24 MS/s without drops, `--show` identical to
  sigrok-cli. A written session and a recorded one replay as tests.
