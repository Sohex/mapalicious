#!/usr/bin/env bash
# Mutation-test the lines changed since BASE, committed or not, untracked files
# included. Fails if any mutant survives. The index is left alone.
#
# Usage: scripts/mutants-diff.sh [--allow-no-mutants] [BASE]
#   BASE  compare with where HEAD forked from this commit. Default: main on a
#         branch; on main, origin/main if there is one, else only what is
#         uncommitted.
#   --allow-no-mutants  succeed when the changed Rust has nothing to mutate,
#         such as comments or tests only.
# Env:   MUTANTS_TMP, MUTANTS_LIST, MUTANTS_CANARY, MUTANTS_SHARD, as in
#        scripts/mutants.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "$ROOT"
# shellcheck source=scripts/mutants-common.sh
. scripts/mutants-common.sh

die() {
  echo "mutants-diff: $*" >&2
  exit 1
}

allow_none=0
base_arg=""
for arg in "$@"; do
  case "$arg" in
    --allow-no-mutants) allow_none=1 ;;
    -*) die "unknown option: $arg" ;;
    *)
      [ -z "$base_arg" ] || die "more than one BASE"
      base_arg="$arg"
      ;;
  esac
done

exists() {
  git rev-parse -q --verify "$1^{commit}" >/dev/null
}

# What HEAD is compared with; the diff starts where HEAD forked from it.
if [ -n "$base_arg" ]; then
  exists "$base_arg" || die "no such commit: $base_arg"
  against="$base_arg"
elif [ "$(git symbolic-ref -q --short HEAD || true)" != main ] && exists main; then
  against=main
elif exists origin/main; then
  against=origin/main
elif [ "$(git symbolic-ref -q --short HEAD || true)" = main ]; then
  against=HEAD
else
  die "no main or origin/main to compare with; give a BASE"
fi
base="$(git merge-base "$against" HEAD)" || die "no common history with $against; give a BASE"
if [ "$against" = HEAD ]; then
  echo "mutants-diff: base is HEAD: uncommitted changes only" >&2
else
  echo "mutants-diff: base is ${base:0:12} (where HEAD forked from $against)" >&2
fi

make_scratch

# A copy of the index, in which untracked files are marked as intended to be
# added, so that the diff shows them.
index="$(git rev-parse --git-path index)"
[ -f "$index" ] && cp -p "$index" "$SCRATCH/index"
GIT_INDEX_FILE="$SCRATCH/index" git add --intent-to-add --all

# Spelt out, since a user's git config can change the prefixes and format.
diff_since_base() {
  GIT_INDEX_FILE="$SCRATCH/index" git diff --no-ext-diff --no-textconv --no-color \
    --src-prefix=a/ --dst-prefix=b/ "$base" -- "$@"
}
diff_since_base . >"$SCRATCH/all.diff"
[ -s "$SCRATCH/all.diff" ] || die "nothing has changed since the base: empty diff"
diff_since_base '*.rs' >"$SCRATCH/rust.diff"
[ -s "$SCRATCH/rust.diff" ] || die "no .rs file has changed since the base: empty diff"

listed="$(cargo mutants --in-diff "$SCRATCH/rust.diff" --list)"
if [ -z "$listed" ]; then
  [ "$allow_none" = 1 ] || die "Rust changed, but there is nothing to mutate in it." \
    "If that is expected, pass --allow-no-mutants."
  echo "mutants-diff: nothing to mutate" >&2
  exit 0
fi

run_mutants in-diff --in-diff "$SCRATCH/rust.diff"
