# oxrok for Fedora, built from the vendored source tarball of a release
# (`make vendor-src`, or the `oxrok-VERSION-vendored.tar.xz` of the GitHub
# release): every crate is in vendor/, nothing comes from the network.
# The Python decoders run on the system's CPython (-f python, through
# pyo3). This is the COPR spec: Fedora proper takes the crates from the
# rust-* packages instead of vendor/.

%bcond check 1

# The version as Cargo.toml and the tag have it. RPM writes a pre-release
# with a tilde, which sorts before the release it leads to.
%global upstream_version 0.3.0-alpha.10

# The GUI's application id: the name of its desktop entry, its icon and
# its AppStream metadata (ui/packaging/linux).
%global app_id dev.oxrok.OxrokUI

Name:           oxrok
Version:        0.3.0~alpha.10
Release:        %autorelease
Summary:        A sigrok compatible logic analyzer, multimeter and oscilloscope tool

# oxrok is GPL-3.0-or-later. The binary links the vendored crates, so the tag
# is theirs too: the output of `%%cargo_license_summary -f python`, which
# the mock build prints, one term per line, each kept as the crate states it.
# (MIT OR Apache-2.0) AND Unicode-3.0
# 0BSD OR MIT OR Apache-2.0
# Apache-2.0 AND ISC
# Apache-2.0 OR ISC OR MIT
# Apache-2.0 OR MIT
# Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT
# BSD-2-Clause OR MIT OR Apache-2.0
# BSD-3-Clause
# GPL-3.0-or-later
# GPL-3.0-or-later OR Apache-2.0
# ISC
# MIT
# MIT OR Apache-2.0
# MIT OR Apache-2.0 OR LGPL-2.1-or-later
# MIT OR GPL-3.0-only
# MIT OR Zlib OR Apache-2.0
# MPL-2.0
# Unlicense OR MIT
# Zlib OR Apache-2.0 OR MIT
License:        GPL-3.0-or-later AND ((MIT OR Apache-2.0) AND Unicode-3.0) AND (0BSD OR MIT OR Apache-2.0) AND (Apache-2.0 AND ISC) AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR MIT) AND (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) AND (BSD-2-Clause OR MIT OR Apache-2.0) AND BSD-3-Clause AND (GPL-3.0-or-later OR Apache-2.0) AND ISC AND MIT AND (MIT OR Apache-2.0) AND (MIT OR Apache-2.0 OR LGPL-2.1-or-later) AND (MIT OR GPL-3.0-only) AND (MIT OR Zlib OR Apache-2.0) AND MPL-2.0 AND (Unlicense OR MIT) AND (Zlib OR Apache-2.0 OR MIT)
URL:            https://oxrok.dev
# The first release this spec builds from is the one after 0.2.0: the
# 0.2.0 tarball predates contrib/'s udev rules, which %%install takes.
# Packit builds from the tarball `make vendor-src` makes of the tree.
Source0:        https://github.com/oxrok/oxrok/releases/download/v%{upstream_version}/oxrok-%{upstream_version}-vendored.tar.xz

ExclusiveArch:  %{rust_arches}

BuildRequires:  cargo-rpm-macros >= 24
BuildRequires:  systemd-rpm-macros
# pyo3 builds against the system Python and links its libpython, which
# the package then requires by soname.
BuildRequires:  python3-devel
# The Python protocol decoders, found under %%{_datadir}/libsigrokdecode.
# EPEL 10 has no libsigrokdecode: there oxrok runs without decoders until
# the user installs them.
%if 0%{?rhel}
Recommends:     libsigrokdecode
%else
Requires:       libsigrokdecode
%endif
# Firmware the drivers upload, where libsigrok keeps it.
Recommends:     sigrok-firmware-fx2lafw
Suggests:       sigrok-firmware-nonfree

%description
oxrok is a sigrok compatible logic analyzer, multimeter and oscilloscope
stack in Rust: one binary that drives the devices of libsigrok's drivers
(USB, serial, USBTMC, TCP) and runs libsigrokdecode's protocol decoders
on the system's Python. The command line follows sigrok-cli. The udev rules
in %{_udevrulesdir} give the seated user access to the USB devices.

%package ui
Summary:        A Rust/egui logic analyzer, built on oxrok
# The udev rules and the license texts ship in the main package, and the
# GUI needs both: it drives the same USB devices, and a file belongs to
# one package, so it requires the main package rather than repeating them.
Requires:       %{name}%{?_isa} = %{version}-%{release}
# The GUI's build libraries: the X11/Wayland input stacks and the Vulkan
# provider the wgpu backend compiles against.
BuildRequires:  libxkbcommon-devel
BuildRequires:  wayland-devel
BuildRequires:  libxcb-devel
BuildRequires:  vulkan-loader-devel
# The validators of the desktop entry and the AppStream metadata.
BuildRequires:  desktop-file-utils
BuildRequires:  appstream
# The decoders run on the built-in RustPython, so no system Python is
# needed; the decoder scripts still come from libsigrokdecode.
%if 0%{?rhel}
Recommends:     libsigrokdecode
%else
Requires:       libsigrokdecode
%endif
# The Vulkan loader the wgpu backend loads, and a software ICD to render
# with when there is no GPU.
Requires:       vulkan-loader
Recommends:     mesa

%description ui
oxrok-ui is a Rust/egui logic analyzer, built on oxrok. It drives the
same libsigrok drivers as the command line and runs the protocol decoders
on the built-in RustPython, so no Python installation is needed.

%prep
%autosetup -n oxrok-%{upstream_version}-vendored -p1
%cargo_prep -v vendor

%build
# pyo3 builds for this Python, not whichever python3 comes first on PATH.
export PYO3_PYTHON=%{python3}
# The rustc of oxrok itself with LTO and debuginfo takes gigabytes; let the
# parallelism follow the memory the builder has.
%constrain_build -m 6144
%cargo_build -f python
# The UI is a separate binary with its own feature set (the oxrok backend
# with the built-in RustPython decoders); it is not the -f python build.
# The cargo-rpm-macros %%cargo_build has no -p (workspace member), so
# build it directly with the same environment the macro uses.
%{__cargo} build %{?_smp_mflags} -Z avoid-dev-deps --profile rpm -p oxrok-ui
%cargo_vendor_manifest
%cargo_license_summary -f python
%{cargo_license -f python} > LICENSE.dependencies

%install
export PYO3_PYTHON=%{python3}
%cargo_install -f python
install -Dpm 0644 contrib/60-oxrok.rules %{buildroot}%{_udevrulesdir}/60-oxrok.rules
install -Dpm 0644 contrib/61-oxrok-uaccess.rules %{buildroot}%{_udevrulesdir}/61-oxrok-uaccess.rules
# %%cargo_install only installs the crate in the current directory, so the
# workspace member's binary is taken from the build output by hand.
install -Dpm 0755 target/rpm/oxrok-ui %{buildroot}%{_bindir}/oxrok-ui
# The entry GNOME, KDE and the other desktops list the GUI by, its icon
# and the metadata the software centers show. The files are named by the
# application id, which is also the icon's name.
desktop-file-install --dir=%{buildroot}%{_datadir}/applications ui/packaging/linux/%{app_id}.desktop
install -Dpm 0644 ui/assets/icon.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
install -Dpm 0644 ui/assets/icon.png %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/%{app_id}.png
install -Dpm 0644 ui/packaging/linux/%{app_id}.metainfo.xml %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml

%check
# The test suite needs the emulator and the bundled decoders; the binary
# answering is the check here.
%{buildroot}%{_bindir}/oxrok --version
%{buildroot}%{_bindir}/oxrok --udev-rules | cmp - contrib/60-oxrok.rules
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml

%files
%license LICENSE LICENSE.dependencies cargo-vendor.txt
%doc README.md CHANGELOG.md
%{_bindir}/oxrok
%{_udevrulesdir}/60-oxrok.rules
%{_udevrulesdir}/61-oxrok-uaccess.rules

%files ui
%{_bindir}/oxrok-ui
%{_datadir}/applications/%{app_id}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/512x512/apps/%{app_id}.png
%{_metainfodir}/%{app_id}.metainfo.xml

%changelog
%autochangelog
