# Changelog

All notable changes to `heat` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-06

First release.

### Added
- `heat`: one-screen snapshot with thermal pressure, CPU speed limit, temperatures, fans, load and
  the hottest process groups, plus a one-sentence verdict.
- Process grouping: a build is `cargo` plus every `rustc`, a browser is the app plus every helper.
- `heat watch`: live dashboard with a CPU history strip.
- `heat throttle` / `heat unthrottle`: reversible background-priority switch with `--dry-run`,
  `--pid`, `--min-cpu`, `--include-apps` and an opt-in `--nice`.
- `heat line`: one short status line for tmux or a shell prompt.
- `--json`, `--match`, `--hide`, `--fail-at <level>` for scripts, and shell completions.
- Shells that `make`, `npm` and friends start (`sh -c`) stay inside their job; only interactive
  prompts end a group.
- `scripts/demo.sh` reproduces the README measurement (twelve burners under one `make`, throttled
  and restored) on your own machine.

### Fixed
- `heat | head` no longer panics on a closed pipe.
- `heat throttle --pid 1` (and any protected process) is refused instead of walking launchd's
  whole subtree.
- Busyness is judged from real CPU use, not the macOS load average, which counts blocked threads.
