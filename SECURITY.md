# Security

## What `heat` can touch

- **Reads** your process list, kernel thermal level, `pmset -g therm`, temperature sensors and the
  SMC fan keys. It runs as you and never asks for root.
- **Writes** only when you run `heat throttle` or `heat unthrottle`: it changes the scheduling class of
  processes **you own**, and records what it changed in `~/.local/state/heat/throttled.json` so it can undo it.
- **Never** sends data anywhere. There is no network code, no telemetry and no update check.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's
[private vulnerability reporting](https://github.com/Vaporjawn/heat/security/advisories/new)
or email victor.williams.dev@gmail.com. You will get a reply within a few days.

## Supported versions

Only the latest release receives fixes.
