#!/usr/bin/env python3
"""Fail when gpu-allocator and wgpu-hal resolve different `windows` crates.

wgpu-hal hands gpu-allocator its ID3D12Device; with two versions of the
`windows` crate in the lock file they are different types and the Windows
build of oxrok-ui fails (error[E0308], runs 47319458715 and 47377240398).
Cargo.lock pins gpu-allocator's to wgpu-hal's by hand (docs/ROADMAP.md,
Packaging), and a `cargo update` can undo that: this catches it on any
runner, from the lock file alone.

Usage: windows-lock.py [Cargo.lock]
"""

import re
import sys


def windows_dep(lock, name):
    """The `windows` dependency of package `name`, as the lock names it."""
    for block in lock.split("\n\n"):
        if re.search(rf'^name = "{re.escape(name)}"$', block, re.M):
            m = re.search(r'^ "(windows(?: [^"]+)?)",?$', block, re.M)
            return m.group(1) if m else None
    return None


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "Cargo.lock"
    with open(path, encoding="utf-8") as f:
        lock = f.read()
    hal = windows_dep(lock, "wgpu-hal")
    alloc = windows_dep(lock, "gpu-allocator")
    if hal is None or alloc is None:
        print(f"windows-lock: wgpu-hal uses {hal}, gpu-allocator uses {alloc}: nothing to compare")
        return 0
    # A bare "windows" means the lock holds one version of it, so both agree.
    if hal != alloc and "windows" not in (hal, alloc):
        print(
            f"windows-lock: wgpu-hal uses {hal} but gpu-allocator uses {alloc};\n"
            "the Windows build of oxrok-ui fails with two `windows` crates.\n"
            "Point gpu-allocator's dependency in Cargo.lock at wgpu-hal's version\n"
            "(docs/ROADMAP.md, Packaging).",
            file=sys.stderr,
        )
        return 1
    print(f"windows-lock: wgpu-hal and gpu-allocator both use {hal}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
