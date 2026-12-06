#!/usr/bin/env python3
"""Which slow CI jobs a pull request needs, from the files it changes.

Two jobs are expensive: the emulator tier (oxrok against the goldens,
through vhci-hcd) and the Python decoder runs. A pull request that
changes one driver needs that driver's emulator models only; one that
changes no decoder code needs no Python run. Core code (src/core, usb,
serial, cli, formats) selects everything, except a submodule whose users
the text shows: core/softtrig.rs selects the drivers that use soft
triggers. Anything this script does not recognise selects everything:
it fails safe, not open.

    changes.py --base REV --head REV [--event NAME] [--labels a,b]
    changes.py --files PATH... (no git; for a dry run)

A push (to main), a manual run, or the `ci:full` label on the pull
request selects everything. With $GITHUB_OUTPUT set it writes
`emu`, `emu_shards` and `python` there, and a report to
$GITHUB_STEP_SUMMARY; otherwise it prints both.

`emu_shards` is a JSON list of {"shard": N, "models": "a,b,c"}, the
models balanced over at most --shards jobs by how long each runs:
the seconds tools/ci/emu-weights.json has for it, when that file is
there ({"MODEL": SECONDS}, from the `time MODEL: N s` lines of
tools/diffcli.sh, which the emulator job keeps as its emu-times
artifact), else its golden case count.

The tests are tools/ci/test_changes.py.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]

# Changes to these select nothing: no code the slow jobs run.
IGNORED_PREFIXES = (
    # The UI: its own workflow (ui.yml), and nothing here depends on it.
    "ui/",
    "docs/",
    "examples/",
    "hil/",
    # cargo-fuzz targets: the nightly workflow builds and runs them.
    "fuzz/",
    # oxrok.dev: its own workflow (website.yml), which builds it.
    "website/",
    # The RPM spec and its notes: Packit builds them in Copr, not in CI.
    "packaging/",
    "tools/third-party/",
    "tools/attribution.d/",
    ".github/workflows/release.yml",
    # Publishes to crates.io when a release is published: no job of ci.yml.
    ".github/workflows/crates.yml",
    # cargo deny check advisories, on a schedule: no job of ci.yml.
    ".github/workflows/advisories.yml",
    ".github/workflows/nightly.yml",
    # Builds and deploys website/: no job of ci.yml.
    ".github/workflows/website.yml",
    ".github/ISSUE_TEMPLATE/",
    # udev rules: tests/udev_rules.rs reads them, in the test job.
    "contrib/",
)
IGNORED_FILES = {
    "LICENSE",
    "NOTICE",
    "Makefile",
    "deny.toml",
    ".gitignore",
    ".gitattributes",
    ".packit.yaml",
    ".github/dependabot.yml",
    "tools/attribution.py",
    # The vendor-firmware name check, run in the fmt and clippy job.
    "tools/ci/firmware.py",
    "tools/ci/test_firmware.py",
    # The nightly workflow's coverage table.
    "tools/ci/coverage_summary.py",
    "tools/libsigrok-drivers.txt",
    # Builds the sigrok oracle, which CI does not run (no --oracle).
    "tools/oracle-build.sh",
    # Records tests/fixtures/cli with sigrok-cli: CI does not run it.
    "tools/cli-fixtures.sh",
    "tools/udev-diff.py",
    # The release workflow's gate and its tests, which the `check` job runs.
    "tools/ci/release.py",
    "tools/ci/test_release.py",
    # The website's data generator, a script (not a directory).
    "tools/site-data",
    # The UI workflow's lock file check (ui.yml), not the oxrok tier's.
    "tools/ci/windows-lock.py",
}

# The emulator tier's harness: every model runs it, the Python jobs do not.
# diffcli.sh builds the oracle helpers with cc on every run, so they are
# here, not ignored.
HARNESS_FILES = {
    "tools/diffcli.sh",
    "tools/emu-firmware.sh",
    "tools/emu-gcov.sh",
    "tools/emu-ns.sh",
    "tools/libsigrok-run.c",
    "tools/oracle-header.c",
    "tools/oracle-ppclaim-settle.c",
    "tools/oracle-usb-floor.c",
}

# nextest's configuration: the Python jobs run nextest, the emulators do not.
# flaky.sh reads what nextest's ci profile writes, in the same jobs.
NEXTEST_FILES = {".config/nextest.toml", "tools/ci/flaky.sh"}

# What a model's session took in CI, in seconds; see Repo.golden_weight.
# A change to it moves models between the shards, so every model runs.
EMU_WEIGHTS = "tools/ci/emu-weights.json"

# Lint configuration: the Python clippy job reads it, the emulators do not.
LINT_FILES = {"clippy.toml", "rustfmt.toml"}

# Top-level modules of src/ that every driver goes through.
CORE_MODULES = {"core", "usb", "serial", "cli", "formats"}
# Top-level modules of src/ only the decoders use.
DECODER_MODULES = {"decode", "decoders", "pydecode"}
# Files outside those that the Python runs exercise.
PYTHON_FILES = {"src/cli/decode.rs", "tests/decode_cli.rs"}

FULL_LABEL = "ci:full"


@dataclass
class Selection:
    """What a set of changes needs, and why."""

    all_models: bool = False
    models: set[str] = field(default_factory=set)
    python: bool = False
    reasons: list[tuple[str, str]] = field(default_factory=list)

    def everything(self, why: str, path: str = "") -> None:
        self.all_models = True
        self.python = True
        self.reasons.append((path, why))

    def note(self, path: str, why: str) -> None:
        self.reasons.append((path, why))


class Repo:
    """What the selection needs to know about the tree."""

    def __init__(self, root: Path = ROOT):
        self.root = root
        self.models = sorted(p.stem for p in (root / "tools/emu").glob("*.sh"))
        self.driver_dirs = sorted(
            p.name for p in (root / "src/drivers").iterdir() if p.is_dir()
        )
        self.module_dirs = sorted(
            p.name
            for p in (root / "src").iterdir()
            if p.is_dir() and p.name != "drivers"
        )
        self._measured: dict[str, float] | None = None
        self._sources: dict[str, str] = {}
        self._dir_models = self._models_by_driver_dir()
        self._refs = {d: self._crate_refs(f"src/drivers/{d}") for d in self.driver_dirs}
        self._module_refs = {m: self._crate_refs(f"src/{m}") for m in self.module_dirs}
        self.shells = sorted(
            p.stem for p in (root / "emu/src/shells").glob("*.rs") if p.stem != "mod"
        )
        self._tcp_models = {
            m
            for m in self.models
            if re.search(r"^EMU_TCP=", (root / f"tools/emu/{m}.sh").read_text(errors="replace"), re.M)
        }

    def text(self, rel: str) -> str:
        """Every .rs file under rel, concatenated."""
        if rel not in self._sources:
            base = self.root / rel
            files = sorted(base.rglob("*.rs")) if base.is_dir() else [base]
            self._sources[rel] = "\n".join(
                f.read_text(errors="replace") for f in files if f.is_file()
            )
        return self._sources[rel]

    def _crate_refs(self, rel: str) -> set[str]:
        """The `crate::X` and `crate::drivers::X` names a subtree uses."""
        src = self.text(rel)
        refs = set(re.findall(r"crate::([a-z0-9_]+)", src))
        for group in re.findall(r"crate::\{([^}]*)\}", src):
            refs.update(re.findall(r"\b([a-z0-9_]+)\b", group))
        drivers = set(re.findall(r"crate::drivers::([a-z0-9_]+)", src))
        return refs | {f"drivers::{d}" for d in drivers}

    def _models_by_driver_dir(self) -> dict[str, set[str]]:
        """The models whose EMU_DRIVER names a driver of each src/drivers dir.

        A driver name is the directory with - for _, or a sub-driver
        (`victor-dmm` in serial_dmm) found as a string literal there.
        """
        out: dict[str, set[str]] = {d: set() for d in self.driver_dirs}
        for model in self.models:
            script = (self.root / f"tools/emu/{model}.sh").read_text(errors="replace")
            m = re.search(r'^EMU_DRIVER="?([^"\n]*)"?', script, re.M)
            if not m:
                continue
            for token in m.group(1).split():
                d = token.replace("-", "_")
                if d in out:
                    out[d].add(model)
                    continue
                for cand in self.driver_dirs:
                    if f'"{token}"' in self.text(f"src/drivers/{cand}"):
                        out[cand].add(model)
        return out

    def models_of_drivers(self, dirs: set[str]) -> set[str]:
        """The models of those drivers and of the drivers that use them."""
        seen = set(dirs)
        while True:
            more = {
                d
                for d, refs in self._refs.items()
                if d not in seen and any(f"drivers::{s}" in refs for s in seen)
            }
            if not more:
                break
            seen |= more
        return set().union(*(self._dir_models.get(d, set()) for d in seen))

    def module_users(self, module: str) -> set[str]:
        """A shared module and the top-level modules that use it, transitively."""
        mods = {module}
        while True:
            more = {
                m
                for m, refs in self._module_refs.items()
                if m not in mods and refs & mods
            }
            if not more:
                break
            mods |= more
        return mods

    def drivers_using(self, mods: set[str]) -> set[str]:
        """The drivers that use any of the modules."""
        if mods & CORE_MODULES:
            return set(self.driver_dirs)
        return {d for d, refs in self._refs.items() if refs & mods}

    def emu_source(self, model: str) -> str:
        """The emulator model's source: emu/src/models/NAME.rs or NAME/."""
        d = f"emu/src/models/{model}"
        return self.text(d) if (self.root / d).is_dir() else self.text(f"{d}.rs")

    def model_users(self, models: set[str]) -> set[str]:
        """The models and the models whose source uses theirs."""
        seen = set(models)
        while True:
            idents = {m.replace("-", "_") for m in seen}
            more = {
                m
                for m in self.models
                if m not in seen
                and any(
                    re.search(rf"\b(?:models|super)::{i}\b", self.emu_source(m))
                    for i in idents
                )
            }
            if not more:
                return seen
            seen |= more

    def shell_users(self, shell: str) -> set[str]:
        """The models that use an emulator shell, directly or through another."""
        uses = lambda src, names: any(re.search(rf"\bshells::{n}\b", src) for n in names)
        shells = {shell}
        while True:
            more = {
                s
                for s in self.shells
                if s not in shells and uses(self.text(f"emu/src/shells/{s}.rs"), shells)
            }
            if not more:
                break
            shells |= more
        got = {m for m in self.models if uses(self.emu_source(m), shells)}
        if "tcp" in shells:
            # oxrok-emu serve --tcp: the scripts that set EMU_TCP.
            got |= self._tcp_models
        return self.model_users(got)

    def leaf_users(self, path: str) -> tuple[set[str], set[str]] | None:
        """Who uses a submodule of a core module: (modules, driver dirs).

        `src/core/softtrig.rs` is in core, which every driver goes through,
        but only the code that names it, or a name its module re-exports
        from it, can see a change to it. None when that cannot be told
        from the text, and the change then selects everything: the file is
        the module's own mod.rs, or is gone; it defines a macro or adds an
        impl to a type it does not define (its users need not name it);
        the module re-exports all of it; a glob import of the module could
        bring one of its traits into scope; or the crate root, a sibling or
        another core module names it.
        """
        parts = PurePosixPath(path).parts
        top, sub = parts[1], PurePosixPath(parts[2]).stem
        if len(parts) == 3 and (PurePosixPath(parts[2]).suffix != ".rs" or sub == "mod"):
            return None
        rel = f"src/{top}/{sub}"
        if (self.root / rel).is_dir():
            leaf = self.text(rel)
        elif (self.root / f"{rel}.rs").is_file():
            leaf = self.text(f"{rel}.rs")
        else:
            return None
        if re.search(r"macro_rules!|#\[macro_export\]", leaf):
            return None
        defined = set(
            re.findall(r"\b(?:struct|enum|union|trait|type)\s+([A-Za-z_][A-Za-z0-9_]*)", leaf)
        )
        for target in re.findall(
            r"^\s*(?:unsafe\s+)?impl\b(?:\s*<[^{]*?>)?\s+(?:[^{]*?\bfor\s+)?&?(?:mut\s+)?"
            r"(?:dyn\s+)?([A-Za-z_][A-Za-z0-9_:]*)",
            leaf,
            re.M,
        ):
            if target.rsplit("::", 1)[-1] not in defined:
                return None
        mod_path = self.root / f"src/{top}/mod.rs"
        mod_rs = mod_path.read_text(errors="replace") if mod_path.is_file() else ""
        names = {sub}
        for spec in re.findall(rf"\bpub\s+use\s+(?:self::)?{sub}::([^;]*);", mod_rs):
            if "*" in spec:
                return None
            names |= set(re.findall(r"\b([A-Za-z_][A-Za-z0-9_]*)\b", spec)) - {"as", "self"}
        mod_rs = re.sub(rf"\bpub\s+(?:mod\s+{sub}|use\s+(?:self::)?{sub}::[^;]*);", "", mod_rs)
        name_re = re.compile(r"\b(?:%s)\b" % "|".join(sorted(map(re.escape, names))))
        glob_re = re.compile(rf"(?:crate|oxrok)::{top}::\*")
        mods: set[str] = set()
        drivers: set[str] = set()
        for f in sorted((self.root / "src").rglob("*.rs")):
            r = f.relative_to(self.root).as_posix()
            if r == f"{rel}.rs" or r.startswith(f"{rel}/"):
                continue
            text = mod_rs if r == f"src/{top}/mod.rs" else f.read_text(errors="replace")
            fp = PurePosixPath(r).parts
            if glob_re.search(text) or (fp[1] == top and re.search(r"^use super::\*", text, re.M)):
                return None
            if not name_re.search(text):
                continue
            if len(fp) < 3 or fp[1] == top or fp[1] in CORE_MODULES:
                return None
            if fp[1] == "drivers":
                if len(fp) < 4:
                    return None
                drivers.add(fp[2])
            elif fp[1] in self.module_dirs:
                mods.add(fp[1])
            else:
                return None
        return mods, drivers

    def golden_cases(self, model: str) -> int:
        d = self.root / "tests/emu" / model
        if not d.is_dir():
            return 1
        return max(1, sum(1 for p in d.iterdir() if p.suffix in (".out", ".oracle")))

    def measured(self) -> dict[str, float]:
        """EMU_WEIGHTS: the seconds of each model it names; {} without the file."""
        if self._measured is None:
            path = self.root / EMU_WEIGHTS
            got = json.loads(path.read_text()) if path.is_file() else {}
            if not isinstance(got, dict) or not all(
                isinstance(v, (int, float)) and not isinstance(v, bool) and v > 0
                for v in got.values()
            ):
                raise ValueError(f"{EMU_WEIGHTS}: not an object of MODEL: seconds above 0")
            # A model that is gone does not set the scale below.
            self._measured = {m: float(v) for m, v in got.items() if m in self.models}
        return self._measured

    def golden_weight(self, model: str) -> int:
        """How long a model runs: its measured seconds, else by its golden case count.

        With no measurement at all the weight is the case count. With some,
        a model that has none (a new one) gets its case count at the seconds
        per case of the measured ones, so that both are in one unit.
        """
        measured = self.measured()
        if model in measured:
            return max(1, round(measured[model]))
        cases = self.golden_cases(model)
        if not measured:
            return cases
        per_case = sum(measured.values()) / sum(self.golden_cases(m) for m in measured)
        return max(1, round(cases * per_case))


# A line of src/lib.rs that only declares or registers one driver.
LIB_DRIVER_LINE = re.compile(
    r"^\s*(?:pub mod ([a-z0-9_]+);"
    r"|(?:registry\.register\(Box::new\()?drivers::([a-z0-9_]+)::[A-Za-z0-9_:]+(?:\(registry\)|\)\));)\s*$"
)


def lib_rs_drivers(diff: str) -> set[str] | None:
    """The drivers a src/lib.rs diff adds or removes, or None when it does more."""
    found: set[str] = set()
    for line in diff.splitlines():
        if line.startswith(("+++", "---")) or not line.startswith(("+", "-")):
            continue
        body = line[1:]
        if not body.strip():
            continue
        m = LIB_DRIVER_LINE.match(body)
        if not m:
            return None
        found.add(m.group(1) or m.group(2))
    return found


def classify(
    paths: list[str],
    repo: Repo,
    lib_diff: str | None = None,
) -> Selection:
    """What the changed paths need. lib_diff is src/lib.rs's diff, if it changed."""
    sel = Selection()
    models = set(repo.models)
    for path in paths:
        p = PurePosixPath(path)
        parts = p.parts
        if path in IGNORED_FILES or path.startswith(IGNORED_PREFIXES) or p.suffix == ".md":
            sel.note(path, "ignored")
        elif path in HARNESS_FILES:
            sel.all_models = True
            sel.note(path, "emulator harness: every model")
        elif path == EMU_WEIGHTS:
            sel.all_models = True
            sel.note(path, "emulator shard weights: every model")
        elif path in NEXTEST_FILES:
            sel.python = True
            sel.note(path, "nextest configuration: python")
        elif path in LINT_FILES:
            sel.python = True
            sel.note(path, "lint configuration: python clippy")
        elif path.startswith("tools/emu/") and len(parts) == 3 and p.stem in models:
            sel.models.add(p.stem)
            sel.note(path, f"model {p.stem}")
        elif path.startswith("emu/src/models/") and len(parts) >= 4:
            name = PurePosixPath(parts[3]).stem
            if name in models:
                got = repo.model_users({name})
                sel.models |= got
                sel.note(path, "model " + ", ".join(sorted(got)))
            else:
                sel.everything("emulator code shared by models", path)
        elif path.startswith("tests/emu/") and len(parts) >= 4 and parts[2] in models:
            sel.models.add(parts[2])
            sel.note(path, f"goldens of {parts[2]}")
        elif (
            path.startswith("emu/src/shells/")
            and len(parts) == 4
            and p.suffix == ".rs"
            and p.stem in repo.shells
        ):
            got = repo.shell_users(p.stem)
            sel.models |= got
            sel.note(path, f"shell {p.stem}: " + (", ".join(sorted(got)) or "no model"))
        elif path.startswith("emu/"):
            sel.all_models = True
            sel.note(path, "emulator code shared by models: every model")
        elif path.startswith("src/drivers/") and len(parts) >= 4:
            d = parts[2]
            got = repo.models_of_drivers({d})
            sel.models |= got
            sel.note(path, f"driver {d}: " + (", ".join(sorted(got)) or "no emulator model"))
        elif path == "src/lib.rs":
            drivers = lib_rs_drivers(lib_diff) if lib_diff is not None else None
            if drivers is None:
                sel.everything("src/lib.rs beyond a driver's declaration", path)
            else:
                got = repo.models_of_drivers(drivers)
                sel.models |= got
                sel.note(
                    path,
                    f"declares {', '.join(sorted(drivers)) or 'nothing'}: "
                    + (", ".join(sorted(got)) or "no emulator model"),
                )
        elif path in PYTHON_FILES or (
            len(parts) >= 3 and parts[0] == "src" and parts[1] in DECODER_MODULES
        ):
            sel.python = True
            sel.note(path, "decoders: python")
        elif len(parts) >= 3 and parts[0] == "src" and parts[1] in CORE_MODULES:
            users = repo.leaf_users(path)
            if users is None:
                sel.everything(f"src/{parts[1]} is used by every driver", path)
                continue
            mods = set().union(*(repo.module_users(m) for m in users[0]))
            if mods & CORE_MODULES:
                sel.everything(f"src/{parts[1]}: used by a module every driver uses", path)
                continue
            got = repo.models_of_drivers(users[1] | repo.drivers_using(mods))
            sel.models |= got
            uses = ", ".join(sorted(got)) or "no emulator model"
            if mods & DECODER_MODULES:
                sel.python = True
                uses += "; python"
            sel.note(path, f"used only by {', '.join(sorted(users[1] | users[0])) or 'nothing'}: {uses}")
        elif len(parts) >= 3 and parts[0] == "src" and parts[1] in repo.module_dirs:
            mods = repo.module_users(parts[1])
            got = repo.models_of_drivers(repo.drivers_using(mods))
            sel.models |= got
            uses = ", ".join(sorted(got)) or "no emulator model"
            if mods & (DECODER_MODULES | CORE_MODULES):
                sel.python = True
                uses += "; python"
            sel.note(path, f"shared module {parts[1]}: {uses}")
        elif path.startswith("tests/"):
            if path.startswith("tests/cli/") and len(parts) == 3:
                sel.note(path, "software case golden: the cli job")
            elif path.startswith("tests/decoder_") or path.startswith("tests/support/"):
                sel.python = True
                sel.note(path, "decoder tests: python")
            elif path.startswith("tests/fixtures/"):
                if len(parts) >= 4 and parts[2] != "decoders":
                    sel.note(path, "replay fixture: the test job")
                else:
                    sel.python = True
                    sel.note(path, "decoder fixture: python")
            elif len(parts) == 2:
                sel.note(path, "test of the test job")
            else:
                sel.everything("unrecognised test path", path)
        else:
            sel.everything("not recognised: everything", path)
    if sel.all_models:
        sel.models = set(models)
    return sel


def shards(models: set[str], repo: Repo, max_shards: int) -> list[dict]:
    """The models over the fewest jobs that keep each as short as a full run's."""
    if not models:
        return []
    weight = {m: repo.golden_weight(m) for m in models}
    full = sum(repo.golden_weight(m) for m in repo.models)
    target = full / max_shards
    n = max(1, min(max_shards, len(models), math.ceil(sum(weight.values()) / target)))
    bins: list[tuple[int, list[str]]] = [(0, []) for _ in range(n)]
    for m in sorted(models, key=lambda m: (-weight[m], m)):
        i = min(range(n), key=lambda i: bins[i][0])
        bins[i] = (bins[i][0] + weight[m], bins[i][1] + [m])
    return [
        {"shard": i, "models": ",".join(sorted(ms)), "weight": w}
        for i, (w, ms) in enumerate(bins)
    ]


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def report(sel: Selection, plan: list[dict], why: str) -> str:
    lines = ["## CI selection", "", why, ""]
    lines.append(f"- python decoder jobs: {'run' if sel.python else 'skipped'}")
    if plan:
        n = sum(len(s["models"].split(",")) for s in plan)
        lines.append(f"- emulator models: {n} over {len(plan)} job(s)")
    else:
        lines.append("- emulator models: none, tier skipped")
    if sel.reasons:
        lines += ["", "| path | selects |", "| --- | --- |"]
        for path, reason in sel.reasons[:200]:
            lines.append(f"| `{path}` | {reason} |" if path else f"| | {reason} |")
        if len(sel.reasons) > 200:
            lines.append(f"| ... | {len(sel.reasons) - 200} more |")
    if plan:
        lines += ["", "| shard | weight | models |", "| --- | --- | --- |"]
        for s in plan:
            lines.append(f"| {s['shard']} | {s['weight']} | {s['models'].replace(',', ', ')} |")
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--base", help="the revision the change is against")
    ap.add_argument("--head", help="the revision with the change")
    ap.add_argument("--files", nargs="*", help="changed paths, instead of --base/--head")
    ap.add_argument("--event", default="pull_request", help="the GitHub event name")
    ap.add_argument("--labels", default="", help="comma-separated pull request labels")
    ap.add_argument("--shards", type=int, default=6, help="the most emulator jobs")
    args = ap.parse_args(argv)

    repo = Repo()
    labels = {s.strip() for s in args.labels.split(",") if s.strip()}
    if args.event != "pull_request":
        sel = Selection()
        sel.everything(f"a {args.event} event runs everything")
        why = f"Event `{args.event}`: everything runs."
    elif FULL_LABEL in labels:
        sel = Selection()
        sel.everything(f"the {FULL_LABEL} label")
        why = f"Label `{FULL_LABEL}`: everything runs."
    else:
        if args.files is not None:
            paths, lib_diff = args.files, None
            if "src/lib.rs" in paths and args.base and args.head:
                lib_diff = git("diff", "-U0", args.base, args.head, "--", "src/lib.rs")
        elif args.base and args.head:
            paths = git("diff", "--name-only", "--no-renames", args.base, args.head).split()
            lib_diff = (
                git("diff", "-U0", args.base, args.head, "--", "src/lib.rs")
                if "src/lib.rs" in paths
                else None
            )
        else:
            ap.error("need --base and --head, or --files")
        sel = classify(paths, repo, lib_diff)
        why = f"{len(paths)} changed file(s)."
        if not paths:
            sel.note("", "no changed files")
    if sel.all_models:
        sel.models = set(repo.models)
    plan = shards(sel.models, repo, args.shards)

    outputs = {
        "emu": "true" if plan else "false",
        "emu_shards": json.dumps(plan, separators=(",", ":")),
        "python": "true" if sel.python else "false",
    }
    text = report(sel, plan, why)
    out_path = os.environ.get("GITHUB_OUTPUT")
    if out_path:
        with open(out_path, "a") as f:
            for k, v in outputs.items():
                f.write(f"{k}={v}\n")
        summary = os.environ.get("GITHUB_STEP_SUMMARY")
        if summary:
            with open(summary, "a") as f:
                f.write(text)
    sys.stdout.write(text)
    for k, v in outputs.items():
        print(f"{k}={v}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
