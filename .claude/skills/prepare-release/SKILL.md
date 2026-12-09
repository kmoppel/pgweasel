---
name: prepare-release
description: Prepare a pgweasel version release – run the full check suite (fmt, clippy pedantic, all tests), check README.md against the real CLI, write the CHANGELOG.md entry, and pick and set the next version in Cargo.toml so it is ready to tag. Use when the user asks to prepare, cut or get ready for a release or a new version.
argument-hint: "[version, e.g. 0.2.0 – optional, otherwise proposed]"
disable-model-invocation: true
---

# Prepare a pgweasel release

Get `main` ready for a `vX.Y.Z` tag. Pushing that tag makes CI (`.github/workflows/rust.yml`, job `release-tag`) build the binaries and publish the GitHub release, so everything that ships has to be right **before** the tag exists.

If the user gave a version in the arguments (`$ARGUMENTS`), use it as the target version, but still run step 5's check and say so if it disagrees with the changes.

Work through the steps in order. Stop and report if a step fails and the fix is not obvious or not small – do not paper over failures.

## 1. Preconditions

```bash
git fetch origin --tags
git status -sb
git tag --list 'v*' --sort=-v:refname | head -5
grep -m1 '^version' Cargo.toml
```

- Must be on `main`, with a clean working tree and not behind `origin/main`. If not, stop and tell the user.
- `PREV` = the newest `v*` tag. If there is none, this is the first versioned release: the change range is the whole history. Ignore the `latest` tag – CI moves it on every push to `main`.

## 2. Full checks

Run all of these. Each must pass with **zero** warnings and failures:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -W clippy::pedantic -D warnings
cargo test --all-features
cargo build --release
```

- `fmt` fails → run `cargo fmt --all`, show the diff, then re-run the check.
- clippy or a test fails → fix it if the cause is clear and local; otherwise stop and report the output. Re-run the whole step after any fix.

## 3. README.md consistency

The README must describe the binary as it is now. Compare it with the real CLI, not with memory:

```bash
cargo run -q -- --help
cargo run -q -- <command> --help    # for every subcommand listed by --help, and their subcommands
```

Check:
- Every subcommand in `--help` has a section in README.md's Usage part, and every README section still exists. Aliases in the section headings (e.g. `### errors [ error | err ]`) match the aliases in `src/cli.rs`.
- Global options and per-command flags in the README match the help output: names, short flags, defaults and meanings. No removed flags, no undocumented new ones.
- Table of Contents links match the headings.
- Installation instructions still work: the download link points at the `latest` release and the binary names match what CI builds (`pgweasel-<target>[.exe]`).
- Example commands in the README run (try them against files in `tests/files/` where it makes sense).

Fix what is out of date in README.md and list each fix in the report.

## 4. CHANGELOG.md entry

Collect the changes since `PREV`:

```bash
git log PREV..HEAD --no-merges --format='%h %s'    # whole history if there is no PREV
```

Read the diffs of anything whose subject is unclear. Then write a new section at the top of `CHANGELOG.md` (create the file if it does not exist) in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format:

```markdown
# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [X.Y.Z] - YYYY-MM-DD

### Added
### Changed
### Fixed
### Removed
```

- Use today's date. Leave out empty groups.
- Write for users of the CLI: what they can now do or what behaves differently, not how the code changed. Merge related commits into one line.
- Keep GitHub issue references from commit subjects (`#29`) as links: `[#29](https://github.com/<owner>/<repo>/issues/29)` – get the repo from `gh repo view --json nameWithOwner -q .nameWithOwner`.
- Skip changes users never see (refactors, CI, lint fixes, docs for contributors, test-only changes), unless they change behaviour.
- Mark anything that breaks existing usage (removed or renamed commands, flags or aliases, changed output format) with **BREAKING** at the start of the line.
- At the bottom of the file, keep the compare links up to date: `[X.Y.Z]: https://github.com/<owner>/<repo>/compare/vPREV...vX.Y.Z` (for the first release: `.../releases/tag/vX.Y.Z`).

## 5. Next version

Follow SemVer. While the version is `0.y.z` (the project is in BETA):
- any **BREAKING** change or new feature → bump minor (`0.1.3` → `0.2.0`)
- only fixes → bump patch (`0.1.3` → `0.1.4`)

From `1.0.0` on: breaking → major, feature → minor, fixes only → patch.

Then check `Cargo.toml` against `PREV`:
- `Cargo.toml` version equals `PREV` (or is lower) → set it to the next version.
- `Cargo.toml` is already ahead of `PREV` → keep it if it matches what the changes call for; if not, propose the right one and explain.
- No `PREV` → the current `Cargo.toml` version is usually the right first tag; confirm it fits the changes.

Set the version in `Cargo.toml`, then run `cargo build` so `Cargo.lock` picks it up. Check that `cargo run -q -- --version` prints `pgweasel X.Y.Z` (the CLI reads it from `CARGO_PKG_VERSION`), and that the new tag does not already exist (`git tag --list vX.Y.Z`).

## 6. Final check and commit

- Re-run step 2 if anything besides CHANGELOG.md and README.md changed.
- Show the user the CHANGELOG.md entry, the README fixes and the chosen version with a one-line reason.
- Commit on `main` (no branch): `Release vX.Y.Z`, including CHANGELOG.md, README.md, Cargo.toml and Cargo.lock.

**Do not create or push the tag yourself.** Pushing it publishes a release. End with the commands for the user to run when they are ready:

```bash
git push origin main
git tag vX.Y.Z
git push origin vX.Y.Z
```

## Report

Finish with a short summary: check results (pass/fail per command), README fixes made, the changelog entry, the version chosen and why, the commit hash, and anything left for the user to decide.
