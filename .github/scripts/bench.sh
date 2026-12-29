#!/usr/bin/env bash
# Measures the criterion benchmarks of the checkout.
#
# The first argument is the baseline mode: "save" stores the measurements under
# the name "ci", "compare" compares the measurements against that name. The
# second argument is the log the output is appended to; the gate reads it.
#
# Each criterion benchmark is run on its own: the libtest harness of a crate
# without a criterion target rejects the baseline flag, so the workspace-wide
# form of the command cannot work.

set -euo pipefail

mode="${1:?the baseline mode is missing}"
log="${2:?the log path is missing}"

if [ "$mode" != "save" ] && [ "$mode" != "compare" ]; then
  echo "Unknown baseline mode: $mode" >&2
  exit 1
fi

if ! command -v jq >/dev/null 2>&1; then
  echo "jq is required to list the benchmark targets." >&2
  exit 1
fi

metadata="$(cargo metadata --no-deps --format-version 1 --locked)" || {
  echo "cargo metadata failed; the benchmark targets are unknown." >&2
  exit 1
}

# The result is assigned rather than piped into mapfile, so that a failing jq
# aborts the script instead of yielding an empty target list.
targets="$(jq -r '.packages[] | .name as $package | .targets[] | select(.kind | index("bench")) | "\($package)\t\(.name)"' <<< "$metadata")" || {
  echo "jq failed while listing the benchmark targets." >&2
  exit 1
}

if [ -z "$targets" ]; then
  echo "No benchmark targets exist yet; there is nothing to measure."
  exit 0
fi

mapfile -t list <<< "$targets"
for target in "${list[@]}"; do
  crate="${target%%$'\t'*}"
  name="${target##*$'\t'}"
  echo "::group::cargo bench -p $crate --bench $name ($mode)"
  out="$(mktemp)"
  status=0
  case "$mode" in
    save) cargo bench --locked -p "$crate" --bench "$name" -- --save-baseline ci > "$out" 2>&1 || status=$? ;;
    compare) cargo bench --locked -p "$crate" --bench "$name" -- --baseline ci > "$out" 2>&1 || status=$? ;;
  esac
  tee -a "$log" < "$out"
  if [ "$status" -ne 0 ]; then
    if grep -q "Unrecognized option" "$out"; then
      # The target is not a criterion benchmark: the libtest harness does not
      # know the baseline flag. It is measured, but not gated.
      echo "$crate/$name is not a criterion benchmark; it runs ungated."
      cargo bench --locked -p "$crate" --bench "$name" 2>&1 | tee -a "$log"
    else
      rm -f "$out"
      exit "$status"
    fi
  fi
  rm -f "$out"
  echo "::endgroup::"
done
