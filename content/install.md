---
title: Install
---

One binary, built with `cargo` alone, with static builds for Linux, macOS and
Windows. The latest release is 0.3.0-alpha.6, a pre-release, so pin the
version.

## From crates.io

With Rust 1.95 or newer:

```
cargo install oxrok --version 0.3.0-alpha.6 --locked
```

Without the version, cargo installs the last stable release, 0.2.0. Or, from
a checkout, which has what was merged since:

```
cargo install --path . --locked
```

Binary archives, where a release has them, are on the repository's
[Releases page](https://github.com/oxrok/oxrok/releases). Each file has a
`.sha256`. One archive per target: Linux x86_64 and aarch64 (static, musl),
macOS x86_64 and arm64, Windows x86_64. It has `oxrok` built with
`rustpython`, libsigrokdecode 0.5.3's `decoders/` to keep next to it, and the
notices. There is also one source tarball, with every crate vendored, so that
`make dist` works in it with no network. No firmware is in either.

## On Linux

A USB device is root only without a udev rule, and oxrok ships them.
`oxrok --udev-rules` prints the rules for the USB and HID devices the drivers
open, generated from the drivers' own ids; `contrib/60-oxrok.rules` is that
output. They grant nothing by themselves — they tag the device with
`ID_OXROK=1` — so install that file and one of `contrib/61-oxrok-uaccess.rules`
(the seated user, through logind) or `contrib/61-oxrok-plugdev.rules` (group
`plugdev`) into `/etc/udev/rules.d/`. Serial ports behind a USB cable are not
in there: the tty's own group, `dialout` or `uucp`, covers them. macOS and
Windows need nothing beyond the [USB notes](/docs/usb/).

On Fedora the [COPR repository](https://copr.fedorainfracloud.org/coprs/mangelajo/oxrok/)
has `oxrok` and `oxrok-ui`, with the udev rules and the decoders on the
system's CPython:

```
sudo dnf copr enable mangelajo/oxrok
sudo dnf install oxrok
```

## Firmware

Drivers that upload firmware look for it where libsigrok does
(`SIGROK_FIRMWARE_DIR`, `sigrok-firmware` under the data directories), with
oxrok's names first at each step, and in the user's firmware directory
(`~/.local/share/oxrok-firmware` by default, or `OXROK_FIRMWARE_INSTALL_DIR`).
No firmware is shipped, but oxrok gets it:

```
oxrok firmware list     # what the drivers load, and whether it is installed
oxrok firmware fetch    # download, extract and install: packages, files or driver ids
oxrok firmware import   # from installers, archives or folders you already have
oxrok firmware info     # where one comes from
```

`fetch` needs the `firmware-download` feature, which the default `cli` feature
pulls in, so the crates.io package and the release archives have it.

## Features

| feature | what | needs |
|---|---|---|
| `cli` (default) | the `oxrok` binary | |
| `nusb` (default) | pure Rust USB backend: Linux, macOS, Windows, Android | |
| `libusb` | libusb backend, also for the BSDs, Solaris, Haiku; built from source. `OXROK_USB_BACKEND=libusb` selects it, nusb stays the default | a C compiler |
| `rustpython` | Python decoders on RustPython, built into the binary | Rust 1.96 or newer, `--locked` |
| `python` | Python decoders on the system's CPython, through pyo3 | Python 3.9 or newer with its shared library, at build and run time |

```
cargo install --path . --locked --features rustpython
cargo install --path . --locked --features python
```

Either feature needs the decoders themselves: `brew install libsigrokdecode`,
your distribution's package, or the `decoders` directory of a libsigrokdecode
checkout (0.5.3 is the version oxrok follows). To check:

```
oxrok -L                       # lists the Python decoders too
oxrok -P can --show            # a decoder with no native version
```

A native decoder takes precedence over a Python one with the same id. With
both features, CPython is used unless `OXROK_PYTHON=rustpython`.
