---
title: Install
---

One binary, built with `cargo` alone, with static builds for Linux, macOS and
Windows. The latest release is {{% oxrokversion %}}, a pre-release, so pin the
version.

## From crates.io

With Rust 1.95 or newer:

```
cargo install oxrok --version {{% oxrokversion %}} --locked
```

Without the version, cargo installs the last stable release, 0.2.0. Or, from
a checkout, which has what was merged since:

```
cargo install --path . --locked
```

## Release downloads {#downloads}

Each release's page on GitHub has the files below; the latest is
[{{% oxrokversion %}}](https://github.com/oxrok/oxrok/releases/tag/v{{% oxrokversion %}}).
Older releases are on the [Releases page](https://github.com/oxrok/oxrok/releases).

| file | what |
|---|---|
| `oxrok-<version>-x86_64-unknown-linux-musl.tar.gz` | command line, Linux x86_64 (static) |
| `oxrok-<version>-aarch64-unknown-linux-musl.tar.gz` | command line, Linux aarch64 (static) |
| `oxrok-<version>-x86_64-apple-darwin.tar.gz` | command line, macOS on Intel |
| `oxrok-<version>-aarch64-apple-darwin.tar.gz` | command line, macOS on Apple silicon |
| `oxrok-<version>-x86_64-pc-windows-msvc.zip` | command line, Windows x86_64 |
| `oxrok-<version>-vendored.tar.xz` | source, with every crate vendored |
| `Oxrok-UI-<version>-macos-arm64.dmg` | the UI, macOS on Apple silicon, signed and notarized |
| `Oxrok-UI-<version>-linux-x86_64.AppImage` | the UI, Linux x86_64, glibc 2.35 (Ubuntu 22.04) or newer |
| `Oxrok-UI-<version>-windows-x86_64-setup.exe` | the UI, Windows x86_64 installer |

A command-line archive has `oxrok` built with `rustpython`, libsigrokdecode
0.5.3's `decoders/` to keep next to it, and the notices. The source tarball
builds with `make dist` and no network. None of them has firmware (see
[Firmware](#firmware)).

Every file has a `.sha256` next to it, and `SHA256SUMS` lists the archives
and the source tarball. Those are also attested, so GitHub can confirm they
were built by the release workflow from the tag:

```
sha256sum -c oxrok-{{% oxrokversion %}}-x86_64-unknown-linux-musl.tar.gz.sha256
gh attestation verify oxrok-{{% oxrokversion %}}-x86_64-unknown-linux-musl.tar.gz -R oxrok/oxrok \
  --signer-workflow oxrok/oxrok/.github/workflows/release.yml \
  --source-ref refs/tags/v{{% oxrokversion %}}
```

The command-line binaries are not notarized: if macOS refuses to run one
downloaded with a browser, `xattr -d com.apple.quarantine oxrok` clears the
download flag. The Windows installer is not code-signed, so SmartScreen asks
before running it (More info, then Run anyway).

## Fedora, CentOS Stream and RHEL {#copr}

The [COPR repository](https://copr.fedorainfracloud.org/coprs/mangelajo/oxrok/)
has two packages:

- `oxrok`, the command line. Every decoder is native; Python ones, such as
  your own, run on the system's CPython. It installs the [udev rules](#linux)
  for the seated user, and pulls in `libsigrokdecode` and the fx2lafw firmware.
- `oxrok-ui`, the UI, which runs Python decoders on its built-in RustPython.

```
sudo dnf copr enable mangelajo/oxrok
sudo dnf install oxrok oxrok-ui
```

It has Fedora 44, 45 and Rawhide, CentOS Stream 10 and RHEL 10 with EPEL, on
x86_64 and aarch64. On CentOS Stream and RHEL, enable
[EPEL](https://docs.fedoraproject.org/en-US/epel/) first; `dnf copr` comes from
`dnf-plugins-core`. EPEL 10 has no `libsigrokdecode`, which changes nothing
for the decoders oxrok ships, as they are all native; it only matters for
Python decoders of your own (see [Features](#features)).

The repository is built from every commit on `main`, not only from releases,
so it can be ahead of the latest release: `.main.<n>.g<commit>` at the end of
the package's release means `<n>` commits after the version it names.

## On Linux {#linux}

A USB device is root only without a udev rule, and oxrok ships them.
`oxrok --udev-rules` prints the rules for the USB and HID devices the drivers
open, generated from the drivers' own ids; `contrib/60-oxrok.rules` is that
output. They grant nothing by themselves — they tag the device with
`ID_OXROK=1` — so install that file and one of `contrib/61-oxrok-uaccess.rules`
(the seated user, through logind) or `contrib/61-oxrok-plugdev.rules` (group
`plugdev`) into `/etc/udev/rules.d/`. Serial ports behind a USB cable are not
in there: the tty's own group, `dialout` or `uucp`, covers them. macOS and
Windows need nothing beyond the [USB notes](/docs/usb/).

The [COPR packages](#copr) install these rules
for you.

## Firmware {#firmware}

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

## Features {#features}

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
