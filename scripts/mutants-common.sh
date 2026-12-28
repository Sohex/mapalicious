# shellcheck shell=bash
# Shared by mutants.sh and mutants-diff.sh, which set ROOT first.

# Sets SCRATCH to a fresh directory, removed when the script exits.
make_scratch() {
  local parent="${MUTANTS_TMP:-${TMPDIR:-/tmp}}"
  # Resolved, so that neither a relative path nor a symlink slips back inside.
  parent="$(realpath -m -- "$parent")"
  case "$parent" in
    "$ROOT" | "$ROOT"/*)
      echo "mutants: scratch dir must be outside the repo ($ROOT);" \
        "set MUTANTS_TMP to a path outside it." >&2
      exit 1
      ;;
  esac
  mkdir -p "$parent"
  SCRATCH="$(mktemp -d "$parent/mutants.XXXXXX")"
  # Only our own directory: the parent may be shared.
  trap 'rm -rf "$SCRATCH"' EXIT
  trap 'exit 130' INT TERM
}

# run_mutants NAME ARGS...: cargo-mutants with the usual options, reporting to
# mutants-out/NAME.
run_mutants() {
  local out="$ROOT/mutants-out/$1"
  shift
  local args=(--jobs 1 "$@")
  if [ "${MUTANTS_LIST:-0}" = 1 ]; then
    args+=(--list)
  else
    # cargo-mutants makes the leaf of --output but not its parents.
    mkdir -p "$out"
    args+=(--output "$out")
    [ "${MUTANTS_CANARY:-0}" = 1 ] && args+=(--check)
    [ -n "${MUTANTS_SHARD:-}" ] && args+=(--shard "$MUTANTS_SHARD")
  fi
  # One set of random cases for every build. A failing case is saved in the build
  # copy and tried again on every later mutant, so a test that failed by bad luck
  # would make all of those look caught.
  PROPTEST_RNG_SEED="${PROPTEST_RNG_SEED:-1}" TMPDIR="$SCRATCH" cargo mutants "${args[@]}"
}
