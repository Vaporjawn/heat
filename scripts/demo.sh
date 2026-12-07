#!/usr/bin/env bash
# Reproduce the README demo: twelve CPU burners under one `make`, then throttle and restore it.
# Prints the real `heat --json` numbers before, during and after. Needs `make` and `perl`.
set -euo pipefail

HEAT="${HEAT:-heat}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/heat-demo.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

cat > "$WORK/Makefile" <<'MK'
JOBS := 1 2 3 4 5 6 7 8 9 10 11 12
.PHONY: burn $(JOBS)
burn: $(JOBS)
$(JOBS):
	@perl -e 'alarm 45; 1 while 1'
MK

( cd "$WORK" && nohup make -j12 burn >/dev/null 2>&1 & echo $! > "$WORK/make.pid" )
sleep 1
MAKE_PID="$(cat "$WORK/make.pid")"
trap 'pkill -P "$MAKE_PID" 2>/dev/null || true; kill "$MAKE_PID" 2>/dev/null || true; rm -rf "$WORK"' EXIT
sleep 4

cat > "$WORK/summary.py" <<'PY'
import json, sys

d = json.load(sys.stdin)
busy = d["total_cpu_percent"] / (d["host"]["logical_cores"] * 100) * 100
# The burners are the only thing that can reach several hundred percent here.
top = max(d["groups"], key=lambda g: g["cpu"])
print(f"  machine {busy:3.0f}% busy   top group {top['label']!r} {top['cpu']:6.0f}% CPU")
PY

summary() {
  "$HEAT" --json --sample 1500 | python3 -I "$WORK/summary.py"
}

echo "before"; summary
"$HEAT" throttle --pid "$MAKE_PID"
sleep 3
echo "throttled"; summary
"$HEAT" unthrottle
sleep 3
echo "restored"; summary
