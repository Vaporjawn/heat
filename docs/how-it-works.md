# How heat works

`heat` is one small Rust binary. This page explains each decision it makes, so you can trust (or argue with) the verdict.

## 1. Thermal pressure

macOS publishes a coarse thermal level through the notification `com.apple.system.thermalpressurelevel`. `heat` registers for it, reads the current state (0 nominal, 1 fair, 2 serious, 3 critical) and cancels. When the level is above nominal it also reads the CPU speed limit from `pmset -g therm` (`CPU_Speed_Limit`), because "macOS has already capped your CPU at 70%" is the clearest sign something is wrong.

Temperatures come from die and battery sensors exposed through `sysinfo`. Fan speed is read read-only from the System Management Controller through IOKit (`AppleSMC`, keys `FNum`, `F0Ac`, `F0Mn`, `F0Mx`, ...). The 80-byte `KeyData` struct layout and the float/fixed-point decoders have unit tests. Anything that cannot be read is omitted, never invented.

## 2. Process groups

A flat process list answers the wrong question. `heat` walks every process up its parent chain to a **group root**, then sums CPU and memory per group.

The climb stops *below* a boundary:

- **Hard boundaries**: `launchd`, `login`, `sshd`, `tmux`, `screen`, `zellij`, terminal apps, and agents that launch jobs through a shell (`claude`, `codex`).
- **Interactive shells**: a `zsh` or `bash` with no `-c` and no script is somebody's prompt, so it is a boundary. A shell that was started with `-c` or a script is part of the job and the climb passes through it, so `make -> sh -c -> cc` stays one build.

Two special cases:

- **Apps**: processes whose executable lives inside an installed `.app` (under `/Applications/`, `~/Applications/` or `/System/Library/CoreServices/`) merge into one group per bundle, so a browser and its thirty helpers are one line. Command-line tools that ship *inside* a bundle (`Xcode.app/Contents/Developer/usr/bin/make`, a Homebrew `Python.app`) are not the app and are grouped as jobs.
- **System services**: executables in Apple's daemon folders (`/System`, `/usr/libexec`, `/usr/sbin`, `/sbin`, `/Library/Apple`), or root-owned processes whose path cannot be read, are marked `mac`. A small table gives well-known daemons a plain-English note (Spotlight, `kernel_task`, Photos analysis, Time Machine, ...). Only the group root names the group, so an unrelated `trustd` inside a simulator does not rename the whole simulator.

The group label is the first real command under the root: `zsh -c`, `nice`, `env`, `sudo`, `caffeinate`, `timeout` and similar wrappers are skipped, so `claude -> zsh -c -> nice -> cargo build` is labelled `cargo build`.

## 3. The verdict

The sentence is a pure function of (thermal pressure, CPU speed limit, total CPU, core count, groups), tested branch by branch.

- A group is only blamed when it keeps at least half a core busy.
- `kernel_task` is treated as a symptom, never a cause: macOS burns CPU on it on purpose to starve a hot chip.
- "How busy is the machine" uses real CPU use (`total CPU / (cores x 100%)`). The macOS load average counts blocked and waiting threads and routinely reads 300+ on a healthy machine, so it is shown as a footnote and never used in a verdict.
- If the Mac is hot and nothing is using CPU, the verdict points at the room (sun, vents, charger, external display) instead of blaming a random process.

`heat` removes its own process from every measurement so a monitor never blames itself for the CPU it spent looking.

## 4. Throttling

`heat throttle` sets the Darwin **background** scheduling class on a process tree with `setpriority(PRIO_DARWIN_PROCESS, pid, PRIO_DARWIN_BG)`. The kernel then runs those threads at low priority, prefers efficiency cores, and throttles their disk and network I/O. Nothing is paused or killed.

Safety rules:

- Only processes owned by your user.
- Never `launchd` (pid 1), anything named in the protected list (`kernel_task`, `WindowServer`, `loginwindow`, `Finder`, `Dock`, ...), `heat` itself, or the chain of shells and terminals that launched it.
- GUI apps are skipped unless you pass `--include-apps`.
- `--pid` is validated the same way, so `heat throttle --pid 1` reports "protected macOS process" and changes nothing.

Reading state back: `getpriority` cannot see the background flag, so `heat` reads it from `proc_pidinfo` (`PROC_PIDTBSDINFO`, flags `0x8000 | 0x10000`) and reports success only after the kernel confirms the change.

Undo state lives in `$XDG_STATE_HOME/heat/throttled.json` (default `~/.local/state/heat/throttled.json`). Each entry stores the pid **and the process start time**, so if a pid has been recycled by an unrelated process, `heat unthrottle` leaves it alone.

`--nice N` additionally raises the nice value. Unlike the background class, lowering a nice value again needs `sudo`, so it is opt-in and `heat` says so.

## Where the demo comes from

Every image in the README is produced from real runs, never drawn by hand.

1. `scripts/demo.sh` starts twelve CPU burners under one `make -j12`, then runs `heat throttle`, measures with `heat --json`, and runs `heat unthrottle`.
2. `CLICOLOR_FORCE=1 heat > out.ansi` captures the coloured output.
3. `scripts/ansi2svg.py` turns the ANSI text into an SVG terminal window, positioning every text run at an explicit x coordinate so columns stay aligned in any monospace font. The animated version steps through four captures with CSS keyframes.

`--hide TEXT` exists for this: it removes unrelated groups from a screenshot (and from the verdict, so the sentence matches what you see).

## Testing

- Unit tests cover grouping, the verdict, rendering, SMC decoding, parsing of `pmset` output and the throttle planner.
- End-to-end tests run the real binary: JSON validity, `--fail-at` exit codes, a real busy process throttled and restored (verified through the kernel's own flag), refusal to touch `launchd`, and a closed-pipe regression (`heat | head` must not panic).
- Mutation and counterfactual checks were used on the safety-critical tests: each new test was run against the broken behaviour first and had to fail.
