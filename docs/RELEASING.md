# Releasing

A release is a version in `Cargo.toml`, a dated section of
`CHANGELOG.md`, a `v<version>` tag, a GitHub release with the archives
of [README.md](../README.md#release-artefacts) and the UI's packages,
and the `oxrok` and `oxrok-ui` crates on crates.io. The tag starts the
`Release binaries` workflow (`.github/workflows/release.yml`), which
builds everything and leaves a draft release. Publishing the draft is
the one step done by hand after the tag: it starts the workflows that
attach the UI's packages and publish the crates.

## In short

1. A `Release <version>` pull request ([1](#1-the-release-commit)),
   merged once its checks pass.
2. An annotated `v<version>` tag on the merge commit, pushed
   ([2](#2-the-tag)). `Release binaries` runs, about 25 minutes.
3. The draft read and published ([4](#4-publish-the-draft)). `Package`
   attaches the UI's packages (about 25 minutes) and `crates.io`
   publishes both crates (a few minutes).
4. The rest ([6](#6-after-the-release)): the website's UI notes, the
   issues the release closes.

No release is public before it has every archive: the draft is filled in
one step, after the source tarball has built with no network and every
target has passed its smoke test.

## 1. The release commit

One pull request, named `Release <version>`, as every other change to
`main`:

- `CHANGELOG.md`: the `[Unreleased]` entries become
  `## [<version>] - YYYY-MM-DD`, with a summary on top and the known
  issues. An empty `[Unreleased]` stays above it. The section is the
  text of the GitHub release, as it is.
- The version, everywhere it is written: `Cargo.toml` (the workspace
  package and the `oxrok` workspace dependency), `Cargo.lock`
  (`cargo check`), the `cargo install` lines of `README.md` and of the
  crate documentation in `src/lib.rs` and of `ui/README.md` (the UI's
  version and the oxrok it is built on), the status line of
  `docs/ROADMAP.md`, `%global upstream_version` and `Version:` in
  `packaging/fedora/oxrok.spec` (RPM writes a pre-release with a tilde:
  `0.3.0~alpha.1`), and the fixtures that print it (`grep -rl "^oxrok
  <old version>" tests/fixtures`).
- `cargo publish --dry-run --locked -p oxrok` packages and builds the
  crate. It refuses a tree with files git does not know; do not pass
  `--allow-dirty`, which would publish them. `oxrok-ui` cannot be
  dry-run before that `oxrok` version is on crates.io.

`ui/Cargo.toml` takes the workspace version and needs no edit. The UI's
notes are its entries in the same `CHANGELOG.md`.

`python3 -I tools/ci/release.py --tag v<version>` says whether the tag
would pass the workflow's first job: the tag is `v` and the version of
`Cargo.toml`, and the changelog has that version's dated section.

## 2. The tag

On the merged release commit, an annotated tag, pushed:

```sh
git switch main && git pull --ff-only
git tag -a v<version> -m "oxrok <version>"
git push origin v<version>
```

A version with a hyphen (`0.3.0-alpha.1`) is a pre-release, and the
draft is marked as one.

## 3. The workflow

The push starts `Release binaries`. Its jobs, with read access only:

- `tag, version and changelog` stops the run when they disagree, before
  anything is built.
- The vendored source tarball, then that tarball built with the network
  off.
- One archive per target, each unpacked and run.

Then `draft release`, the one job that can write. It builds nothing: it
checks each archive against the `.sha256` its build wrote, writes
`SHA256SUMS` over all of them, attests their build provenance, and
creates the release as a draft with every file, in one step. It refuses
a tag that has a release already, draft or published: a release is never
written twice.

A run takes 25 to 55 minutes, most of it the macOS x86_64 build and
waiting for runners.

## 4. Publish the draft

Read the draft on the releases page: the notes, six archives, six
`.sha256` files and `SHA256SUMS`. Download one archive and check it
([Checking a download](#checking-a-download)), and run it:
`oxrok --version` names the version. Then publish it there, or:

```sh
gh release edit v<version> --draft=false
```

Publishing starts two workflows, on the `release: published` event:

- `Package` (`.github/workflows/package.yml`) builds the UI's packages,
  each running its self-test, and attaches them with their `.sha256`:
  `Oxrok-UI-<version>-macos-arm64.dmg` (signed and notarized),
  `Oxrok-UI-<version>-linux-x86_64.AppImage` and
  `Oxrok-UI-<version>-windows-x86_64-setup.exe`. About 25 minutes.
- `crates.io` ([5](#5-cratesio)).

A pre-release is never marked "Latest" on GitHub; only a release is.

## 5. crates.io

Publishing the release starts the `crates.io` workflow
(`.github/workflows/crates.yml`), which publishes `oxrok` and then
`oxrok-ui` from the tag, through crates.io's trusted publishing: no token
is stored. A published crate version cannot be replaced, only yanked, so
the crates follow the release a person has read, not the tag.
`tests/package.rs` pins what the `oxrok` crate may contain.

A version already on crates.io is skipped, so after a failure the
workflow can be run again by hand (Actions, `crates.io`, `Run workflow`,
with the tag) and publishes what is missing. Without the workflow, from a
clean checkout of the tag:

```sh
git switch --detach v<version>
git status --short        # nothing
cargo publish --locked -p oxrok
cargo publish --locked -p oxrok-ui
```

Trusted publishing is set up once per crate, in its crates.io settings
(Trusted Publishing): GitHub, repository `oxrok/oxrok`, workflow
`crates.yml`, environment `crates-io`.

## 6. After the release

- **The website.** oxrok.dev (`website/`) describes the newest `v*`
  tag: publishing the release starts the `Website` workflow on main,
  which builds the site with the tag's data (drivers, decoders,
  screenshots, changelog, the version on every page) and deploys it.
  Its checks fail until the site has the release's UI notes, so the
  previous site stays up until then. As soon as the release is
  published, a pull request named `website: oxrok <version>`, as
  `website/AGENTS.md` says ("On an oxrok release"): the release's UI
  notes at the top of `website/assets/changelog/ui.md`, `make -C
  website ui` for the committed screenshots, and any prose the release
  makes false. Its merge deploys the site.
- **COPR.** Nothing to do: Packit builds every commit on `main` into
  `mangelajo/oxrok`, the release commit included.
- **Issues.** Comment on the issues the release fixes or ships, with the
  version, and close them; drop `hw:needs-test` where the release
  records the hardware run.

## When something fails

- **The first job refuses the tag.** Nothing was built or published. If
  the tag is wrong, delete it (`git push origin :v<version>`, and
  locally), fix what is wrong in a pull request, and tag again. Only
  before the release is published: a tag that has been public stays.
- **A build fails for a reason outside the tree** (a runner, a
  download). Re-run the failed jobs from the run's page; `draft release`
  runs once all of them have passed.
- **A build fails because of the tree.** Fix it on `main` and release
  the next version, or, when nothing was published, move the tag as
  above.
- **The draft is wrong, or the run is wanted again.** Delete the draft
  (`gh release delete v<version> --yes`, which keeps the tag) and start
  the workflow on the tag: Actions, `Release binaries`, `Run workflow`,
  and the tag in place of the branch.
- **A release was published by hand before the workflow finished.** The
  `draft release` job fails and attaches nothing. Delete that release,
  keeping the tag, and re-run the failed job. `crates.io` refuses it
  too, as it has no `SHA256SUMS`.
- **A package is missing from the release.** Re-run the failed jobs of
  that `Package` run; `attach` puts what was built on the release. The
  unsigned macOS app is kept for a day only: past that, a failed
  `macos-sign` cannot download it, so re-run all the jobs of the run
  instead, which builds it again.
- **`crates.io` fails.** Read the step: a trusted publishing setup that
  does not match fails at the token; a crate that does not build fails
  at its publish. Run the workflow again by hand with the tag once it is
  fixed: a version already published is skipped.
- **An emulator job of the release pull request fails with "could not
  put the tty back".** This is usually the harness losing the emulated
  serial device (#89): re-run the failed jobs. If it fails again in the
  same place, look at the change before going on, as a tool that breaks
  the device fails the same way.

## A test build

`Run workflow` on a branch builds every archive and the source tarball
and leaves them as artifacts of the run. Nothing is checked against a
tag, attested or released.

## Checking a download

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify oxrok-<version>-<target>.tar.gz --repo oxrok/oxrok  # .zip on Windows \
  --signer-workflow oxrok/oxrok/.github/workflows/release.yml \
  --source-ref refs/tags/v<version>
```

The second says that the file was built by this repository's release
workflow from that tag. `SHA256SUMS` and the attestation cover the
archives and the source tarball; the UI's packages have their
`.sha256` files. Releases up to 0.3.0-alpha.1 have the
`.sha256` files only.
