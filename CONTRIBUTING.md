# Contributing to heat

Thanks for helping make hot Macs less mysterious. Small fixes and big ideas are both welcome.

## Quick start

```sh
git clone https://github.com/Vaporjawn/heat
cd heat
cargo build
cargo test
cargo run -- --help
```

You need a Mac (Apple Silicon or Intel) and a recent stable Rust (`rustup update stable`).
`heat` is macOS-only on purpose: it talks to the kernel's thermal notifications, the SMC and
Darwin scheduling classes.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same three commands on macOS.

## Where things live

| File | Job |
|---|---|
| `src/group.rs` | Turns a flat process list into "who started what" groups. Start here for grouping bugs. |
| `src/verdict.rs` | The one-sentence answer. Pure functions, easy to extend. |
| `src/render.rs` | All terminal output. Pure: returns a `String`, tested with colour off. |
| `src/thermal.rs`, `src/fans.rs` | Sensors: kernel thermal pressure, `pmset`, SMC fans. |
| `src/throttle.rs` | The reversible background-priority switch and its undo state. |

## Good first contributions

- **A daemon that runs hot and deserves a plain-English name.** Add a row to `known_daemon` in
  `src/group.rs` with the reason it burns CPU. Add a test in the same file.
- **A terminal or shell that should end a job's process tree.** Add it to `BOUNDARIES` in `src/group.rs`.
- **A sensor or Mac model that shows no fans or odd temperatures.** Open an issue with the output of
  `heat --json` and `sysctl hw.model`; that is exactly the data needed to fix it.

## Ground rules

- Behaviour changes come with a test. Rendering tests run with colour off and assert on exact words.
- `heat` never needs root. Do not add a feature that does without discussing it first.
- `heat throttle` must stay reversible. Anything that cannot be undone is opt-in and says so.
- Keep dependencies small. Every crate is compile time and supply-chain surface.

## Reporting a bug

Run `heat --json` and paste the output (remove anything private: process names can reveal project
names). Include `sw_vers` and `sysctl -n machdep.cpu.brand_string`.
