<p align="center">
  <img src="assets/banner.svg" alt="heat: why is my Mac hot?" width="100%">
</p>

<p align="center">
  <a href="https://github.com/Vaporjawn/heat/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Vaporjawn/heat/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/Vaporjawn/heat/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Vaporjawn/heat?color=fb5607"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="Platform: macOS" src="https://img.shields.io/badge/platform-macOS%20·%20Apple%20Silicon%20%26%20Intel-lightgrey">
  <img alt="Rust" src="https://img.shields.io/badge/rust-1.95%2B-orange">
  <img alt="No sudo" src="https://img.shields.io/badge/sudo-not%20needed-2ea043">
</p>

<h3 align="center">One command that answers <em>"why is my Mac hot?"</em> and fixes it.</h3>

<p align="center">
  <img src="assets/demo-animated.svg" alt="heat finds a 13-process build eating 74% of the machine, throttles it, and the machine drops to 23% busy" width="760">
</p>

Activity Monitor shows you a thousand processes. `heat` shows you **one sentence** and the **one job** responsible, with every helper process grouped under the thing that started it. Then `heat throttle` pushes that job into the background class so your Mac cools down and your editor stays fast, without killing anything and without `sudo`.

```text
 ▸ Not hot. gnumake burn is the busiest thing at 1,177% CPU (74% of the
   machine), and the chip is comfortable. The machine is 87% busy, so it
   may warm up if this keeps going.
 → Run `heat throttle` to push gnumake burn to the background. Undo any
   time with `heat unthrottle`.
```

That output is real. The demo above is a captured run of the shipped binary, not a mock-up (see [how the README was made](docs/how-it-works.md#where-the-demo-comes-from)).

## Install

```sh
# Homebrew
brew tap Vaporjawn/tap
brew install heat

# or Cargo (needs Rust 1.95+)
cargo install --git https://github.com/Vaporjawn/heat

# or grab a prebuilt binary (Apple Silicon and Intel) from the latest release
# https://github.com/Vaporjawn/heat/releases/latest
```

No daemon, no kernel extension, no login item, no network access. It reads, it prints, it exits.

## Use

| Command | What it does |
| --- | --- |
| `heat` | Snapshot: thermal pressure, fans, temperatures, and who is making it hot |
| `heat watch` | Live dashboard with a trend sparkline. `-i 1` to refresh every second |
| `heat throttle` | Move the busiest command-line jobs into the background class |
| `heat throttle --dry-run` | Show exactly what would change, change nothing |
| `heat throttle --pid 1234` | Throttle one process and everything it started |
| `heat unthrottle` | Put everything back, exactly as it was |
| `heat line` | One short line for tmux or your shell prompt: `SERIOUS · cargo build 1,240%` |
| `heat --json` | Everything above as JSON, for scripts and dashboards |
| `heat --fail-at serious` | Exit 1 when the Mac is at least that hot, for scripts and CI |
| `heat --match chrome` / `--hide slack` | Filter the list |
| `heat completions zsh` | Shell completions (`bash`, `zsh`, `fish`, `elvish`, `powershell`) |

tmux status bar:

```sh
set -g status-right '#(heat line --no-color) '
```

Stop a long job from cooking the machine:

```sh
cargo build --release & heat throttle --pid $!
```

## What makes it different

- **It names the cause, not the symptom.** `cargo` plus 14 `rustc` plus `sccache` is one group called `cargo build`. Chrome plus 30 helpers is one group called `Google Chrome`. A `make` that spawns a hundred `sh -c` and `cc` processes stays one `make` group.
- **It judges busyness by real CPU use.** macOS load average counts blocked threads and routinely reads 300+ on a perfectly healthy machine, so `heat` ignores it for the verdict and shows it only as a footnote.
- **`throttle` is reversible and safe by construction.** It uses the Darwin *background* scheduling class (efficiency cores, low priority, throttled disk) which the kernel undoes the moment you run `heat unthrottle`. It never touches processes you do not own, macOS system services, your shell, your terminal, or itself. Undo state is saved with each process's start time so a recycled pid is never restored by mistake.
- **No root.** Everything works as your normal user.
- **Honest.** If the Mac is cool, it says "Not hot". If it is hot and nothing is using CPU, it tells you to check the room (sun, vents, charger, external display) instead of blaming a random process.

## Measured, not claimed

From the demo run above, on an M4 Max, with twelve CPU burners under one `make -j12`:

| | the `make` job | whole machine |
| --- | --- | --- |
| before `heat throttle` | 1,177% CPU | 87% busy |
| after `heat throttle` | 23% CPU | 23% busy |
| after `heat unthrottle` | back to full speed | back to 87% busy |

The numbers come from `heat --json`, captured around the real commands by [`scripts/demo.sh`](scripts/demo.sh), which you can run yourself. The machine was not thermally stressed during the run (pressure `NOMINAL` throughout), so this shows what `throttle` does to a job's CPU share, not a temperature drop.

## How it compares

| | `heat` | Activity Monitor | `powermetrics` | `top` / `htop` | Stats / iStat |
| --- | :---: | :---: | :---: | :---: | :---: |
| Plain-English verdict | yes | no | no | no | no |
| Groups helpers under their parent job | yes | partly (apps only) | no | no | no |
| Thermal pressure + fans + temps | yes | no | yes | no | yes |
| Fixes it (reversible throttle) | yes | no | no | no | no |
| Needs `sudo` | **no** | no | yes | no | no |
| Scriptable (`--json`, `--fail-at`) | yes | no | partly | partly | no |
| Single small binary | yes | built in | built in | yes | app |

## Where the data comes from

| Signal | Source |
| --- | --- |
| Thermal pressure (nominal, fair, serious, critical) | the kernel's own thermal notification (`com.apple.system.thermalpressurelevel`) |
| CPU speed limit | `pmset -g therm` |
| Temperatures | die and battery sensors via the `sysinfo` crate |
| Fan speed | the System Management Controller (`AppleSMC`) over IOKit, read-only |
| CPU and memory per process | `libproc` via `sysinfo`, sampled over a short window |
| Throttle state | `proc_pidinfo` flags, so the tool verifies what the kernel actually applied |

Details, including the grouping rules and the SMC struct layout, are in [docs/how-it-works.md](docs/how-it-works.md).

## FAQ

**Will `heat throttle` break my build?**
No. The job keeps running, only at lower priority, so it takes longer when the machine is busy and the same time when it is idle. `heat unthrottle` restores it instantly.

**Why does it say "Not hot" when my fans are loud?**
Fans respond to temperature, thermal pressure responds to what macOS decides to do about it. `heat` shows both and says which one it is looking at.

**Does it work on Intel Macs?**
The release workflow builds an Intel binary, but it is developed and tested on Apple Silicon. Fan and sensor availability varies by model; anything `heat` cannot read is omitted rather than guessed. Intel bug reports are welcome.

**Does it phone home?**
No. There is no network code in it, and it links only against system libraries (`otool -L $(which heat)` shows IOKit, CoreFoundation and libSystem).

**Does `heat` slow the machine down while it measures?**
It excludes its own process from the results and samples for one second by default (`--sample 300` for a faster, noisier reading).

## Roadmap

- [ ] Menu bar companion that shows the verdict
- [ ] `heat history`: a small local log so you can ask "what was hot at 3pm?"
- [ ] Per-app throttling profiles (`~/.config/heat.toml`)
- [ ] Linux support for the process-grouping half

Ideas and bug reports welcome: [open an issue](https://github.com/Vaporjawn/heat/issues/new/choose).

## Contributing

`cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` must pass; CI runs them on macOS. See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## Star history

<a href="https://star-history.com/#Vaporjawn/heat&Date">
  <img alt="Star history chart" src="https://api.star-history.com/svg?repos=Vaporjawn/heat&type=Date" width="600">
</a>

## License

[MIT](LICENSE) © Victor Williams
