#!/usr/bin/env bash
# The local equivalent of the CI gate: the same checks .github/workflows/ci.yml
# runs, so a change can be proven green before it is pushed.
#
# One deliberate difference: the dependency policy needs cargo-deny, which is
# not installed everywhere (it does not build on some toolchains). The CI job
# blocks on it; here it is skipped with a message when the tool is absent or
# does not run, so a green local run does not prove the dependency policy.
#
# Usage: scripts/ci-local.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Everything runs from the repository root, so the cargo commands find the
# workspace no matter where the script was invoked from.
cd "$root"

step() {
    printf '\n=== %s\n' "$1"
}

skip() {
    printf '\n=== %s\nSkipped: %s\n' "$1" "$2"
}

# cargo fmt runs rustfmt, not cargo, so it takes no --locked.
step "cargo fmt --all -- --check"
cargo fmt --all -- --check

step "cargo clippy --workspace --all-targets --locked -- -D warnings"
cargo clippy --workspace --all-targets --locked -- -D warnings

step "cargo check --workspace --all-targets --locked"
cargo check --workspace --all-targets --locked

step "cargo test --workspace --locked"
cargo test --workspace --locked

# The dependency policy needs cargo-deny, which is not installed everywhere
# (it does not build on some toolchains). Its absence is reported and the
# check is skipped rather than failing the run.
if ! command -v cargo-deny >/dev/null 2>&1; then
    skip "cargo deny --locked check" \
        "cargo-deny is not installed (cargo install cargo-deny)"
elif ! cargo deny --version >/dev/null 2>&1; then
    skip "cargo deny --locked check" \
        "cargo-deny is installed but does not run on this toolchain"
else
    # --locked is a top-level cargo-deny flag; it goes before the subcommand.
    step "cargo deny --locked check"
    cargo deny --locked check
fi

printf '\nci-local.sh: every check passed.\n'
