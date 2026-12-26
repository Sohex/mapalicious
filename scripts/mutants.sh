#!/usr/bin/env bash
# Mutation-test whole crates. Fails if any mutant survives. For the lines a
# branch changed, which is the usual case, use scripts/mutants-diff.sh.
#
# Known-good cargo-mutants version: 27.1.0. Some mutants loop or allocate without
# bound, so cap memory on a full run of a large crate.
#
# Usage: scripts/mutants.sh [crate ...]   (default: every crate in scope)
# Env:   MUTANTS_TMP     scratch PARENT dir, outside this repo (default: the
#                        system temp dir). cargo-mutants copies the source tree
#                        into it, so a dir inside the repo is copied into itself.
#        MUTANTS_LIST    1 to only list the mutants (no build or tests)
#        MUTANTS_CANARY  1 to cargo-check each mutant without running tests
#        MUTANTS_SHARD   "INDEX/COUNT" (0-based) to test one shard; give a
#                        single crate with it
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "$ROOT"
# shellcheck source=scripts/mutants-common.sh
. scripts/mutants-common.sh

crates=("$@")
[ "${#crates[@]}" -eq 0 ] && crates=(mapalicious mapalicious-cli)

for crate in "${crates[@]}"; do
  if [ ! -f "crates/$crate/Cargo.toml" ]; then
    echo "mutants: unknown crate: $crate" >&2
    exit 1
  fi
done

make_scratch

status=0
for crate in "${crates[@]}"; do
  echo "== mutants: $crate ==" >&2
  # One crate at a time, and keep going after a failure so the report is whole.
  run_mutants "$crate" -p "$crate" || status=$?
done
exit "$status"
