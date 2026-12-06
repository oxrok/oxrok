# AGENTS.md

## How main changes

`main` changes only through a pull request whose required checks passed:
the branch rules allow no direct push, by anyone. Work on a branch, open
the PR, let CI run, and the owner merges it (an org admin may merge their
own PR without a review; a PR by the bot needs the owner's review). A
batch of ports merged locally is pushed as `batch/<name>` and opened as a
PR the same way, with `merge` so the per-port commits stay. The rules and
their reasons are in oxrok/management, `docs/HARDENING.md`.

## Roadmap

Before opening a pull request with new work, update `docs/ROADMAP.md`:

- Remove anything the work completes or makes effectively done.
- Add any newly discovered open work, with the same level of detail as
  the existing entries.
- Keep the roadmap forward-looking. It is not a completion log.

Put the roadmap update in the pull request with the work it describes,
or in one before it.

## Testing

The default check of a driver change is oxrok against the committed
goldens on the emulator: `sh tools/diffcli.sh --emu-model MODEL` (no
sigrok needed; the first line it prints names the mode). Run it with
`--oracle` (sigrok-cli and libsigrok alongside, after
`sh tools/oracle-build.sh && . ~/work/sigrok/env.sh`) only for a new port
or to verify an upstream sigrok change. The oracle's libsigrok is
`oxrok/libsigrok` at the commit `tools/oracle-build.sh` pins: a C driver
upstream never merged goes to that fork first, then the pin moves. When a change alters goldens on purpose, re-record them
with `EMU_BLESS=1 sh tools/diffcli.sh --emu-model MODEL`, read each
diff, and say in the commit message why they changed.

## Driver scans

A driver's scan must not keep a device claimed, opened or otherwise held
once it returns. It opens what it needs, reads it (strings, serial
number, identity), drops or closes all of it, and returns devices that
hold nothing; `Device::open` opens and claims again. Frontends rescan
while a device is listed and not open (oxrok-ui every 2 s, the MCP
server's `scan`), with the last scan's devices still alive. A claimed
interface or an open serial port (serialport opens a tty exclusive)
kept from one scan makes the next fail busy, as can another handle on
some systems: it finds nothing, the device drops out of the list, and the scan after finds it
again. The WeAct Studio Logic Analyzer V2 (`wch-ch32h417-libusb`)
flapped in oxrok-ui that way. Only `from_transport`, for a replay or a
test, keeps the transport it is given. Test the scan path: the scanned
device holds no handle, and a second scan with the first's devices
alive finds the same devices (`wch_ch32h417_libusb/tests.rs`). A C
driver that keeps its handle from the scan is a difference to note in
the module documentation, not a sequence to port.

## Vendor firmware

Never commit vendor firmware to this repo or any other: FX2 firmware,
FPGA bitstreams, `.ccf`/`.rbf`/`.fw`/`.bitstream` files, vendor
installers, or anything extracted from them, whole or in part. That
includes test fixtures, emulator models and release assets; the emulator
uses stand-in images.

The one place vendor firmware is stored is
[oxrok/oxrok-firmware](https://github.com/oxrok/oxrok-firmware),
inherited from sigrok-firmware, and only firmware whose vendor has
allowed its distribution in writing, with that permission recorded next
to it. Everything else is fetched by an extractor (oxrok-util) on the
user's machine. Check `git diff --cached --stat` before committing after
running an extractor.

## Upstream sigrok work

Upstream pull requests worth porting are tracked on the
[Upstream intake](https://github.com/orgs/oxrok/projects/1) board
(issues labelled `upstream`), managed from
[oxrok/management](https://github.com/oxrok/management), whose
AGENTS.md has the triage rules.

## The UI, in ui/

The oxrok-ui crate (a Rust/egui app) is a workspace member in `ui/`,
with its own notes in `ui/AGENTS.md` (bench hardware, test targets) and
its own CI (`ui.yml`) and packaging (`package.yml`). Its version and its
oxrok dependency follow the workspace version: a release commit bumps the
root, and `ui/Cargo.toml` never needs a release edit. The oxrok tier's
workspace commands exclude `ui`; the UI's own tier runs when `ui/`, the
root `Cargo.toml` or the toolchain pin change (macOS jobs on a pull
request, the full matrix on push to main, on demand otherwise).

## The website, in website/

oxrok.dev is the Hugo site in `website/`, with its own rules in
`website/AGENTS.md` (generated, not written; the release checklist;
internationalization). `make -C website` builds it from this tree.
Its workflow (`website.yml`) builds the site's sources from main
against the newest `v*` tag's data, so the site describes the latest
release; it runs on changes to `website/`, on a published release,
daily, and on demand, and deploys from main once the repository
variable `WEBSITE_DEPLOY` is `true`. CI's other jobs ignore `website/`
(`tools/ci/changes.py`), the crate does not ship it (`include` in
`Cargo.toml`) and the source tarballs leave it out (`export-ignore` in
`.gitattributes`).
