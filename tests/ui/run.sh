#!/usr/bin/env bash
# Runs the UI scenarios in invisible sessions, up to four at a time: one for
# every three processors, or as many as UI_JOBS says.
#   tests/ui/run.sh              all scenarios
#   tests/ui/run.sh typing mouse only these
set -uo pipefail
cd "$(dirname "$0")/../.."
[[ -n "${UI_APP:-}" ]] || cargo build -q -p editor-app || exit 1
names=("$@")
if ((${#names[@]} == 0)); then
    mapfile -t names < <(sed -n 's/^ALL = \[\(.*\)\]$/\1/p' tests/ui/scenarios.py | tr -d ' ' | tr ',' '\n')
fi
jobs="${UI_JOBS:-$(($(nproc) / 3))}"
jobs=$((jobs < 1 ? 1 : jobs > 4 && ${UI_JOBS:-0} == 0 ? 4 : jobs))
printf '%s\n' "${names[@]}" | xargs -P "$jobs" -I{} python3 tests/ui/scenarios.py {}
