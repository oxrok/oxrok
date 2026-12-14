## [0.3.0-alpha.9] - 2026-12-14

The ninth pre-release of 0.3.0, nine days after the eighth. Its headline is a new driver, `px-logic`, for the PX Logic 32 and the Logic 16 Pro, Plus and Base; it has run only on the emulator, never on an analyzer. Its firmware comes from the vendor's PXView software, which oxrok does not ship: `oxrok firmware fetch px-logic` downloads it, from the package that oxrok-firmware-fetch 0.2.2 adds. The drivers now log under their driver id, a change for a library user who filters log records by module path, and the release fixes `rigol-ds` on a serial port (#135) and five protocol decoders that panicked or hung on unusual input.

### Changed

- `Cargo.lock`, which `cargo install --locked` builds with, takes serde_json 1.0.157, clearing RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, and moves off the yanked serde 1.0.229 and owned_ttf_parser 0.25.1.

## [0.3.0-alpha.8] - 2026-12-05

The eighth pre-release of 0.3.0, on the same day as the seventh. It changes nothing in the crates or in oxrok-ui: it is the first release published to crates.io by the release workflow instead of by hand.

### Changed

- Publishing a GitHub release now publishes `oxrok` and `oxrok-ui` to crates.io from the `crates.io` workflow, through crates.io trusted publishing; no token is kept in the repository. A version already on crates.io is skipped, so the workflow can be run again by hand.

## [0.3.0-alpha.7] - 2026-12-05

The seventh pre-release of 0.3.0, a day after the sixth. The WeAct Studio Logic Analyzer V2 (`wch-ch32h417-libusb`) has now run on the board, and two fixes for it are in: it no longer drops out of oxrok-ui's device list, and oxrok-ui can start a capture on it. The Fedora package now includes oxrok-ui.

### Added

- The Fedora package (COPR) ships `oxrok-ui` as a sub-package: the Rust/egui logic analyzer, built on oxrok, runs the protocol decoders on the built-in RustPython, so no Python installation is needed.

### Fixed

- The UI (oxrok-ui) no longer fails to begin a capture on a device whose current logic threshold lies outside the range it lists. The WeAct Studio Logic Analyzer V2 reports its unset threshold as 0 V while listing 0.6-1.5 V; the UI showed and sent that 0 V, which the board refuses ("voltage_threshold Input Level value out of range"). The current is now kept on the range the device lists, and a remembered threshold is kept only while it lies on that range.
- `wch-ch32h417-libusb` and `sipeed-slogic-analyzer`: a scan no longer keeps the device claimed. oxrok-ui scans again every 2 s while it keeps the last scan's devices, so the next scan found the board busy and the WeAct Studio Logic Analyzer V2 flapped in and out of the device list. A scan now only reads the serial number; the open claims the board.

## [0.3.0-alpha.6] - 2026-12-04

The sixth pre-release of 0.3.0, a day after the fifth. The oxrok crate does not change; the UI moves into the oxrok repository.

### Changed

- The UI (oxrok-ui) is now a workspace member in `ui/`, released together with oxrok. The GitHub release carries its packages (macOS `.dmg`, Linux AppImage, Windows installer) alongside the oxrok archives; before, they were in the separate oxrok-ui repository.

## [0.3.0-alpha.2] - 2026-11-14

The second pre-release of 0.3.0, built on oxrok `0.3.0-alpha.1`. It is the first with the packages attached: a signed and notarized macOS `.dmg`, a Linux AppImage and a Windows installer, each with a `.sha256`.

### Packages

- **macOS.** The package is signed with the Developer ID and notarized. The bundle is `Oxrok.app`, and the `.dmg` opens on the app beside a link to Applications.
- **Windows.** The installer builds again: the decoders come from the libsigrokdecode 0.5.3 release.
- Every published release builds the three packages and attaches them.

### Fixes

- Averaged analog values span the samples they stand for.
- A status message fix.

### Known issues

- The Windows installer was built and the app passed its self-test in CI; the installer itself was not run.
- The known issues of 0.3.0-alpha.1 stand: the new trigger paths were tested on the demo device and the mock, not yet on hardware.

## [0.3.0-alpha.1] - 2026-11-14

The first pre-release of 0.3.0, built on oxrok `0.3.0-alpha.1`. Triggers are set on the channel rows and can use everything the device's trigger takes, missing firmware is downloaded from the app, and boards on USB serial ports are found without typing a connection string.

### Triggers

- **Trigger icons on the channel rows.** Every digital channel has a trigger icon next to its label. A click cycles it: none, rising, falling, either edge, high, low. Setting one switches the capture to Trigger mode.
- **Stages.** A device with two trigger stages shows two columns, A and B, with the letter on each set icon.
- **A Trigger tab.** The Inspector has a Trigger tab between Device and Analyze, opened by a right click on an icon or a click on a column letter. It shows the trigger in words, who waits for it (the device or the app), the capture durations before and after it, and what an icon cannot say: A then B, A or B, A and B; a count, with consecutive matches; a hold time or a pulse width (longer, shorter, between); a value range over several channels. A control the device cannot take is greyed, with the reason. While a capture runs the tab is read-only.
- **The device's own trigger on streaming devices.** When the device can take the whole trigger (fx2lafw, the Pico, the demo device), it waits for it and the capture is sized from the times before and after the trigger. Otherwise the app searches the recording, as before.
- **A trigger that cannot be used says so.** When the device rounds the sample rate and a pulse width no longer fits a whole sample, the start fails with the reason and the rate, where the capture used to begin without its trigger.
- **The time before the trigger is kept.** The memory buffer no longer trims it away at high sample rates, the device takes that much data before it arms the trigger, and Start warns when the buffer is too small for it.
- **Capture mode in the toolbar.** Trigger, Timed and Continuous are picked from a dropdown next to Repeat.
- **A faster search.** The app's trigger search is one pass over the edges: 64 Mi samples of a 6 MHz clock take 0.13 s, where they took 6.4 s.
- Sessions and settings saved by 0.2.0 load with their trigger.

### Devices

- **Install firmware.** When a device misses its firmware the app names the package, downloads it, checks it against pinned hashes and installs it; or takes the vendor's installer, an archive or a folder dropped on the dialog. An error about a missing file has an *Install…* button.
- **Boards on USB serial ports.** A Raspberry Pi Pico is recognised by its USB id and the app asks before it opens the port. A board that was accepted connects by itself the next time, on whatever port it appears. Other serial devices are not opened.
- A connected serial device is no longer reset by every rescan, and a port that cannot be opened says why.
- **Imported files** (VCD, CSV, `.sr`) have no device, so they no longer offer to record.

### Also

- Spanish and Simplified Chinese translations of the whole interface.
- macOS: the app is signed and carries the `oxrok` command line.
- The Command line panel writes stages, counts, pulse widths and ranges in oxrok's `-t` grammar.

### Known issues

- The new trigger paths were tested on the demo device and the mock, not yet on hardware: two stages and counts on an fx2lafw analyzer, the LogicPort, and the Pico's connection prompt.
- An fx2lafw analyzer offers 48 MS/s, which most of them cannot sustain over USB; 24 MS/s works.
- When the Pico aborts a capture (an analog rate it cannot reach, for one) the error does not say why.
