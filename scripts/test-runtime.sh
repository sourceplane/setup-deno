#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

DEFAULT_VERSION="$(awk '/^  version:/ {print $2}' tinx.yaml)"
PROVIDER_HOME="$(mktemp -d "${TMPDIR:-/tmp}/setup-deno.XXXXXX")"
trap 'rm -rf "$PROVIDER_HOME"' EXIT

cargo build --locked --release

export SETUP_DENO_PROVIDER_HOME="$PROVIDER_HOME"
export SETUP_DENO_DEFAULT_VERSION="${SETUP_DENO_DEFAULT_VERSION:-$DEFAULT_VERSION}"

target/release/setup-deno --version
target/release/setup-deno eval 'console.log(Deno.version.deno)'
target/release/setup-deno --setup-deno-print-installed-path | grep -q '/deno$'
